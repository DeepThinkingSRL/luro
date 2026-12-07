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
use luro_input::{InputMap, InputSource, InputState};
use luro_net::{coop_color_for_peer, NetPlayerState, NetSession, NetworkRole};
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
            EditorTab::UiDesigner,
            EditorTab::Console,
            EditorTab::ProfilerQa,
            EditorTab::Export,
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
    terrain: EditableTerrain,
    terrain_dirty: bool,
    physics: PhysicsWorld,
    stdlib: StdlibRuntimeState,
    scripts: ScriptHost,
    input: InputState,
    audio: AudioEngine,
    vault: VaultIndex,

    // Skeletal Animation Engine & State Machine (GPU Hardware Skinning)
    skinned_rig: SkinnedAsset,
    skinned_rig_dirty: bool,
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
    post_process: PostProcessSettings,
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
    show_project_hub: bool,
    recent_projects: Vec<(String, String)>,
    hub_new_project_name: String,
    hub_new_project_template: usize,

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
    saved_prefabs: Vec<(String, PathBuf)>,
    saved_materials: Vec<(String, PathBuf, [f32; 4])>,
    saved_glb_models: Vec<(String, String)>,
    prefab_name_input: String,
    asset_filter: String,
    asset_thumbnails: HashMap<String, (wgpu::Texture, egui::TextureId)>,
}

fn configure_luro_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    let mut load_font = |name: &str, candidates: &[&str]| -> bool {
        for &path in candidates {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert(name.to_string(), egui::FontData::from_owned(bytes).into());
                return true;
            }
        }
        false
    };

    // Load crisp native OS UI font (Segoe UI on Windows, SF/DejaVu on macOS/Linux)
    if load_font(
        "luro_ui_sans",
        &[
            r"C:\Windows\Fonts\segoeui.ttf",
            "/System/Library/Fonts/SFNS.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ],
    ) {
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "luro_ui_sans".to_string());
    }

    // Load native symbol & emoji fallbacks so Unicode symbols / user emojis never render as tofu boxes
    if load_font(
        "luro_ui_sym",
        &[
            r"C:\Windows\Fonts\seguisym.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ],
    ) {
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .push("luro_ui_sym".to_string());
    }
    if load_font("luro_ui_emoji", &[r"C:\Windows\Fonts\seguiemj.ttf"]) {
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .push("luro_ui_emoji".to_string());
    }

    // Load crisp native monospace font (Consolas on Windows) for Luau / WGSL / Console
    if load_font(
        "luro_ui_mono",
        &[
            r"C:\Windows\Fonts\consola.ttf",
            "/System/Library/Fonts/Menlo.ttc",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        ],
    ) {
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "luro_ui_mono".to_string());
    }

    ctx.set_fonts(fonts);
}

fn apply_luro_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    // Unreal Engine 5.4 / Unity Dark Studio Slate Palette
    visuals.window_fill = egui::Color32::from_rgb(17, 20, 27);
    visuals.panel_fill = egui::Color32::from_rgb(20, 24, 32);
    visuals.faint_bg_color = egui::Color32::from_rgb(26, 31, 42);
    visuals.extreme_bg_color = egui::Color32::from_rgb(12, 15, 21);
    visuals.code_bg_color = egui::Color32::from_rgb(13, 17, 24);
    visuals.window_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(42, 50, 68));
    visuals.window_rounding = egui::Rounding::same(8.0);
    visuals.menu_rounding = egui::Rounding::same(7.0);

    visuals.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(24, 29, 39);
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(36, 43, 58));
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(214, 222, 236));
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(5.0);

    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(32, 38, 52);
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(46, 55, 74));
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(230, 236, 246));
    visuals.widgets.inactive.rounding = egui::Rounding::same(5.0);

    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(42, 51, 70);
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(56, 189, 248));
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::WHITE);
    visuals.widgets.hovered.rounding = egui::Rounding::same(5.0);

    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(14, 116, 178);
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(125, 211, 252));
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::WHITE);
    visuals.widgets.active.rounding = egui::Rounding::same(5.0);

    visuals.selection.bg_fill = egui::Color32::from_rgba_unmultiplied(14, 165, 233, 64);
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(56, 189, 248));

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(7.0, 6.0);
    style.spacing.button_padding = egui::vec2(9.0, 4.5);
    style.spacing.window_margin = egui::Margin::same(10.0);
    style.spacing.scroll.bar_width = 7.0;
    ctx.set_style(style);
}

fn luro_dock_style(ctx: &egui::Context) -> DockStyle {
    let mut style = DockStyle::from_egui(ctx.style().as_ref());
    style.main_surface_border_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(30, 36, 49));
    style.tab_bar.bg_fill = egui::Color32::from_rgb(13, 16, 23);
    style.tab_bar.height = 28.0;
    style.tab_bar.hline_color = egui::Color32::from_rgb(36, 44, 62);
    style.tab.active.bg_fill = egui::Color32::from_rgb(22, 27, 37);
    style.tab.active.outline_color = egui::Color32::from_rgb(56, 189, 248);
    style.tab.active.text_color = egui::Color32::from_rgb(241, 245, 249);
    style.tab.focused.bg_fill = egui::Color32::from_rgb(25, 31, 43);
    style.tab.focused.outline_color = egui::Color32::from_rgb(56, 189, 248);
    style.tab.focused.text_color = egui::Color32::WHITE;
    style.tab.inactive.bg_fill = egui::Color32::from_rgb(15, 19, 27);
    style.tab.inactive.text_color = egui::Color32::from_rgb(142, 154, 176);
    style.tab.hovered.bg_fill = egui::Color32::from_rgb(28, 35, 49);
    style.tab.hovered.text_color = egui::Color32::from_rgb(226, 232, 240);
    style.tab.tab_body.bg_fill = egui::Color32::from_rgb(20, 24, 32);
    style.tab.tab_body.stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(32, 39, 54));
    style.tab.tab_body.inner_margin = egui::Margin::same(8.0);
    style.separator.width = 2.0;
    style.separator.color_idle = egui::Color32::from_rgb(10, 13, 19);
    style.separator.color_hovered = egui::Color32::from_rgb(56, 189, 248);
    style.separator.color_dragged = egui::Color32::from_rgb(125, 211, 252);
    style
}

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

        let terrain = EditableTerrain::default_valley(64, 48.0);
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
        if let Some(arg_path) = std::env::args().nth(1) {
            if let Ok(doc) = SceneDocument::load_from_file(&arg_path) {
                active_camera = match doc.mode {
                    SceneMode::D2 => ViewportCamera::default_2d(),
                    SceneMode::D3 => ViewportCamera::default(),
                };
                active_world = LuroWorld::from_scene(&doc);
                scene_path = arg_path.clone();
                logs.push(format!("[Scene] Loaded '{arg_path}'"));
            }
        }

        let mode = active_world.mode;
        let shader_graph = ShaderGraph::preset_lava();
        let shader_wgsl_preview = shader_graph.compile_to_wgsl();
        let shader_validation_status = validate_wgsl_with_naga(&shader_wgsl_preview)
            .unwrap_or_else(|e| format!("Error: {e}"));

        let welcome_chat = vec![ChatEntry {
            is_user: false,
            text: "¡Hola! Estás en **Luro Pro** con docking libre estilo Unreal 5.\nPídeme editar el mundo en vivo (con Ctrl+Z atómico y 0 tokens por el Vault):\n• \"crea 3 montañas y un lago de agua\"\n• \"agrega un bosque de 8 árboles y una aldea de 3 casas\"\n• \"pon noche neon y agrega una luz dorada\"\n• También prueba las pestañas **🔮 Shader Graph**, **🦴 Animador .glb** y **🧬 Gen IA (PBR/3D)** abajo!".into(),
            badge: Some("⚡ Unreal-5 Tier · 0 Tokens Base".into()),
        }];

        let default_luau = "--!strict\n-- Script Luau sandboxed en vivo\nfunction on_update(dt: number)\n    move(math.cos(pos_x + dt) * 0.5 * dt, 0.0, 0.0)\nend\n".to_string();
        let behavior_graph = BehaviorGraph::preset_orbital_patrol();
        let behavior_luau_preview = behavior_graph.compile_to_luau();
        let behavior_status = "OK · Blueprint compilado a Luau --!strict (0 tokens)".to_string();

        Self {
            dock_state: default_dock_state(),
            world: active_world,
            session: EditorSession::default(),
            camera: active_camera,
            renderer,
            viewport_target: None,
            terrain,
            terrain_dirty: false,
            physics: PhysicsWorld::new(mode),
            stdlib: StdlibRuntimeState::default(),
            scripts: ScriptHost::new(SandboxPolicy::default()),
            input: InputState::new(InputMap::default_action_map()),
            audio: AudioEngine::new_with_hardware(),
            vault,
            skinned_rig: SkinnedAsset::procedural_rigged_hero(),
            skinned_rig_dirty: true,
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
            post_process: PostProcessSettings::default(),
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
            show_project_hub: false,
            recent_projects: load_recent_projects(),
            hub_new_project_name: "MyLuroGame".into(),
            hub_new_project_template: 0,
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
            saved_prefabs: scan_prefabs_dir(),
            saved_materials: scan_materials_dir(),
            saved_glb_models: scan_glb_models_dir(),
            prefab_name_input: String::new(),
            asset_filter: String::new(),
            asset_thumbnails: HashMap::new(),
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

    fn load_scene_doc(&mut self, doc: SceneDocument, label: &str) {
        self.session = EditorSession::default();
        self.camera = match doc.mode {
            SceneMode::D2 => ViewportCamera::default_2d(),
            SceneMode::D3 => ViewportCamera::default(),
        };
        self.world = LuroWorld::from_scene(&doc);
        self.terrain = EditableTerrain::default_valley(48, 48.0);
        if let Some(td) = &doc.terrain_data {
            let gs = td.grid_size as usize;
            if gs >= 4 && td.heights.len() == gs * gs {
                self.terrain.grid_size = gs;
                self.terrain.world_size = td.world_size;
                self.terrain.heights = td.heights.clone();
            }
        }
        self.terrain_dirty = true;
        self.physics.reset(doc.mode);
        self.stdlib.reset();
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
        ctx.input(|i| {
            // Poll all standard & rebindable keys dynamically
            for (k, lbl) in REBIND_KEYS {
                self.input.set_source(InputSource::Key((*lbl).into()), i.key_down(*k));
            }
            self.input.set_source(InputSource::Key("Shift".into()), i.modifiers.shift);
            self.input.set_source(InputSource::Key("1".into()), i.key_down(egui::Key::Num1));
            self.input.set_source(InputSource::Key("2".into()), i.key_down(egui::Key::Num2));
            self.input.set_source(InputSource::Key("3".into()), i.key_down(egui::Key::Num3));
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

        if !self.cinematic_playing {
            for (_e, (tag, t)) in self.world.ecs.query::<(&Tag, &Transform3D)>().iter() {
                if tag.0 == "Player" {
                    match self.world.mode {
                        SceneMode::D3 => {
                            let desired_target = t.position + Vec3::new(0.0, 1.0, 0.0) + shake_vec;
                            let desired_pos = t.position + Vec3::new(0.0, 5.4, 9.6) + shake_vec;
                            let smooth = 1.0 - (-dt * 8.5).exp();
                            self.camera.target = self.camera.target.lerp(desired_target, smooth);
                            self.camera.position = self.camera.position.lerp(desired_pos, smooth);
                        }
                        SceneMode::D2 => {
                            let smooth = 1.0 - (-dt * 9.0).exp();
                            self.camera.target.x += (t.position.x + shake_vec.x - self.camera.target.x) * smooth;
                            self.camera.target.y += (t.position.y + shake_vec.y - self.camera.target.y) * smooth;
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
            let boss_hp = self.stdlib.active_boss_hud.as_ref().map(|(_, hp, _, _)| *hp);
            let sync = net.poll_and_sync(
                dt,
                local_state,
                self.stdlib.score,
                self.stdlib.enemies_defeated,
                boss_hp,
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
        let prompt = prompt.trim().to_string();
        if prompt.is_empty() {
            return;
        }
        // If a previous live AI preview was waiting for accept, commit it cleanly first
        if self.live_ai.is_some() {
            self.accept_live_ai();
        }

        self.chat_history.push(ChatEntry { is_user: true, text: prompt.clone(), badge: None });

        let before_scene = self.world.to_scene_document();
        let before_terrain = self.terrain.clone();

        // Stage execution on a cloned world so we can stream every change live into the Viewport!
        let mut staged_world = LuroWorld::from_scene(&before_scene);
        let provider = self.active_provider();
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
                            label: format!("🏔 Esculpiendo montaña {} (etapa {sub}/3)...", idx + 1),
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
                        label: format!("🏞 Tallando valle {}...", idx + 1),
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
            let _ = rt.run_headless_smoke_test(60);

            let mut empty_base = SceneDocument::new(&new_scene.name, new_scene.mode);
            empty_base.ambient_color = new_scene.ambient_color;
            steps.push(LiveAiStep {
                label: format!("🌍 Preparando mundo '{}' ({:?})...", new_scene.name, new_scene.mode),
                action: LiveAiAction::ApplyFinalScene(empty_base),
            });
            for bp in new_scene.entities {
                steps.push(LiveAiStep {
                    label: format!("✨ Colocando {}...", bp.name),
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
                        label: format!("✨ Construyendo {}...", bp.name),
                        action: LiveAiAction::SpawnEntity(bp.clone()),
                    });
                }
            }

            if after_doc.ambient_color != before_scene.ambient_color {
                steps.push(LiveAiStep {
                    label: "🎨 Ajustando atmósfera e iluminación...".into(),
                    action: LiveAiAction::SetAmbient(after_doc.ambient_color),
                });
            }

            // Final sync ensures deletes/parameter/color updates are 100% exact
            if !reply.actions_taken.is_empty() {
                steps.push(LiveAiStep {
                    label: "✅ Aplicando ajustes finales de escena...".into(),
                    action: LiveAiAction::ApplyFinalScene(after_doc),
                });
            }
        }

        if steps.is_empty() {
            self.chat_history.push(ChatEntry {
                is_user: false,
                text: reply.message,
                badge: Some("⚡ 0 tokens".into()),
            });
            return;
        }

        let total = steps.len();
        self.live_ai = Some(LiveAiSession {
            prompt: prompt.clone(),
            before_scene,
            before_terrain,
            steps,
            completed_labels: Vec::new(),
            next_index: 0,
            timer: 0.0,
            step_interval: if total > 14 { 0.09 } else { 0.16 },
            finished: false,
            tokens_used: reply.tokens_used,
            tokens_saved: reply.tokens_saved,
            used_llm_tool_calling: reply.used_llm_tool_calling,
            tool_calls_executed: reply.tool_calls_executed,
            final_message: reply.message,
        });
        let src_tag = if reply.used_llm_tool_calling {
            format!("🤖 LLM Tool-Calling ({} herramientas)", reply.tool_calls_executed)
        } else {
            "⚡ Local 0-tokens".into()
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
            LiveAiAction::ApplyFinalScene(doc) => {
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
                    "🤖 LLM Tool-Calling ({} tools · {} tokens · ~{} ahorrados)",
                    session.tool_calls_executed, session.tokens_used, session.tokens_saved
                )
            } else if session.tokens_used == 0 {
                format!("⚡ 0 tokens · ~{} ahorrados · Aceptar o Revertir", session.tokens_saved)
            } else {
                format!("🤖 {} tokens · Aceptar o Revertir", session.tokens_used)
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
        if let Some(session) = self.live_ai.take() {
            let after_scene = self.world.to_scene_document();
            self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                label: session.prompt,
                before: session.before_scene,
                after: after_scene,
            });
            self.toast("✅ Cambios de la IA confirmados (Ctrl+Z disponible)");
        }
    }

    fn revert_live_ai(&mut self) {
        if let Some(session) = self.live_ai.take() {
            self.world = LuroWorld::from_scene(&session.before_scene);
            self.terrain = session.before_terrain;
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
        let path = PathBuf::from(format!("assets/prefabs/{safe_name}.lprefab"));
        match prefab.save_to_file(&path) {
            Ok(()) => {
                self.prefab_name_input.clear();
                self.saved_prefabs = scan_prefabs_dir();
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
        let path = PathBuf::from(format!("assets/materials/{safe_name}.lmat"));
        match mat.save_to_file(&path) {
            Ok(()) => {
                self.saved_materials = scan_materials_dir();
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

    fn save_current_scene(&mut self) {
        if self.world.mode == SceneMode::D3 {
            self.world.terrain_data = Some(TerrainHeightData {
                grid_size: self.terrain.grid_size as u32,
                world_size: self.terrain.world_size,
                heights: self.terrain.heights.clone(),
            });
        }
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
                self.toast("🎯 Cámara enfocada en la selección");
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

    fn draw_command_palette(&mut self, ctx: &egui::Context) {
        if !self.command_palette_open {
            return;
        }
        let mut close_now = ctx.input(|i| i.key_pressed(egui::Key::Escape));

        egui::Window::new("Paleta de Comandos")
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 66.0))
            .fixed_size(egui::vec2(520.0, 360.0))
            .frame(
                egui::Frame::window(ctx.style().as_ref())
                    .fill(egui::Color32::from_rgb(16, 20, 29))
                    .stroke(egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(56, 189, 248)))
                    .rounding(10.0)
                    .inner_margin(egui::Margin::same(12.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(egui::RichText::new(">").color(egui::Color32::from_rgb(56, 189, 248)).size(15.0));
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.command_palette_query)
                            .desired_width(f32::INFINITY)
                            .hint_text("Buscar entidad, crear objeto, cambiar template, layout o hora... (Esc cerrar)"),
                    );
                    resp.request_focus();
                });
                ui.add_space(6.0);
                ui.separator();

                let q = self.command_palette_query.trim().to_lowercase();
                let mut picked_entity: Option<uuid::Uuid> = None;
                let mut picked_template: Option<GameTemplateKind> = None;
                let mut picked_layout: Option<u8> = None;
                let mut picked_tod: Option<f32> = None;
                let mut picked_prompt: Option<String> = None;
                let mut want_save = false;

                egui::ScrollArea::vertical().max_height(285.0).show(ui, |ui| {
                    let actions: &[(&str, &str, u8)] = &[
                        ("Layout: AI Studio (Copiloto Amplio)", "layout ai copilot", 1),
                        ("Layout: Unreal 5 Default", "layout default ue5", 2),
                        ("Layout: Shader & Anim Studio", "layout shader material", 3),
                        ("Ambiente: Amanecer (6:30h)", "hora sol amanecer dawn", 10),
                        ("Ambiente: Mediodia (13:30h)", "hora sol mediodia day", 11),
                        ("Ambiente: Atardecer (18:30h)", "hora sol atardecer sunset", 12),
                        ("Ambiente: Noche Estrellada (22:00h)", "hora sol noche night", 13),
                        ("Guardar Escena Actual (Ctrl+S)", "save guardar", 20),
                        ("IA: Crear Aldea (3 Casas + Torre)", "ia crear aldea casas", 30),
                        ("IA: Vestir Bioma Volcanico", "ia bioma volcanico lava", 31),
                        ("IA: Vestir Bioma Bosque Encantado", "ia bioma bosque arboles", 32),
                    ];
                    ui.label(egui::RichText::new("ACCIONES RAPIDAS").size(10.5).color(egui::Color32::from_rgb(130, 145, 170)));
                    for &(label, kw, code) in actions {
                        if !q.is_empty() && !label.to_lowercase().contains(&q) && !kw.contains(&q) {
                            continue;
                        }
                        if ui.selectable_label(false, label).clicked() {
                            match code {
                                1 => picked_layout = Some(1),
                                2 => picked_layout = Some(2),
                                3 => picked_layout = Some(3),
                                10 => picked_tod = Some(6.5),
                                11 => picked_tod = Some(13.5),
                                12 => picked_tod = Some(18.5),
                                13 => picked_tod = Some(22.0),
                                20 => want_save = true,
                                30 => picked_prompt = Some("Agrega una aldea de 3 casas y una torre".into()),
                                31 => picked_prompt = Some("Viste el mundo con un bioma volcánico".into()),
                                32 => picked_prompt = Some("Viste el mundo con un bioma bosque".into()),
                                _ => {}
                            }
                            close_now = true;
                        }
                    }

                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("TEMPLATES JUGABLES").size(10.5).color(egui::Color32::from_rgb(130, 145, 170)));
                    for &kind in GameTemplateKind::all() {
                        let lbl = format!("Cargar Template: {}", kind.label());
                        if !q.is_empty() && !lbl.to_lowercase().contains(&q) {
                            continue;
                        }
                        if ui.selectable_label(false, lbl).clicked() {
                            picked_template = Some(kind);
                            close_now = true;
                        }
                    }

                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("ENTIDADES EN ESCENA (seleccionar y enfocar)").size(10.5).color(egui::Color32::from_rgb(130, 145, 170)));
                    for (id, name, _) in self.world.list_entities() {
                        if !q.is_empty() && !name.to_lowercase().contains(&q) {
                            continue;
                        }
                        let tag = entity_short_tag(&name);
                        if ui.selectable_label(self.session.is_selected(id), format!("[{tag}] {name}")).clicked() {
                            picked_entity = Some(id);
                            close_now = true;
                        }
                    }
                });

                if let Some(id) = picked_entity {
                    self.session.select_single(Some(id));
                    self.focus_selected_entity();
                }
                if let Some(kind) = picked_template {
                    let doc = procedural::generate_template(kind, kind.label(), 42);
                    self.load_scene_doc(doc, kind.label());
                }
                if let Some(l) = picked_layout {
                    self.dock_state = match l {
                        1 => ai_studio_dock_state(),
                        3 => shader_studio_dock_state(),
                        _ => default_dock_state(),
                    };
                }
                if let Some(h) = picked_tod {
                    self.apply_time_of_day(h);
                }
                if want_save {
                    self.save_current_scene();
                }
                if let Some(prompt) = picked_prompt {
                    self.focus_or_open_tab(EditorTab::AiCopilot);
                    self.send_ai_chat(prompt);
                }
            });

        if close_now {
            self.command_palette_open = false;
            self.command_palette_query.clear();
        }
    }

    fn draw_top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("luro_toolbar")
            .frame(
                egui::Frame::none()
                    .fill(egui::Color32::from_rgb(13, 16, 23))
                    .inner_margin(egui::Margin::symmetric(10.0, 5.0))
                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(30, 37, 52))),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // --- Left Zone: Brand + Clean UE5/Unity Menus (Zero missing glyphs) ---
                    egui::Frame::none()
                        .fill(egui::Color32::from_rgb(14, 116, 164))
                        .rounding(5.0)
                        .inner_margin(egui::Margin::symmetric(9.0, 3.0))
                        .show(ui, |ui| {
                            ui.strong(egui::RichText::new("LURO PRO").color(egui::Color32::WHITE).size(12.0));
                        });

                    ui.add_space(4.0);
                    if ui
                        .small_button(egui::RichText::new("Hub").strong().color(egui::Color32::from_rgb(125, 211, 252)))
                        .on_hover_text("Luro Project Hub (Proyectos recientes & Crear Nuevo Proyecto)")
                        .clicked()
                    {
                        self.show_project_hub = !self.show_project_hub;
                    }

                    ui.menu_button("Archivo", |ui| {
                        if ui.button("Luro Project Hub...").clicked() {
                            self.show_project_hub = true;
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button("Nueva Escena 3D (Valle)").clicked() {
                            let doc = procedural::generate_3d_adventure_scene("LuroValley3D", 42);
                            self.load_scene_doc(doc, "Stylized 3D Valley");
                            ui.close_menu();
                        }
                        if ui.button("Nueva Escena 2D (Platformer)").clicked() {
                            let doc = procedural::generate_2d_scene("LuroPlatformer2D", true);
                            self.load_scene_doc(doc, "2D Platformer");
                            ui.close_menu();
                        }
                        ui.separator();
                        ui.label(egui::RichText::new("Campaña Demo & Escenas").size(10.5).color(egui::Color32::from_rgb(56, 189, 248)));
                        for &(lbl, path) in &[
                            ("Chronicles: Nivel 1 (Valle)", "examples/luro_chronicles/scenes/level1_valley.lscene"),
                            ("Chronicles: Nivel 2 (Ciudadela Boss)", "examples/luro_chronicles/scenes/level2_citadel.lscene"),
                            ("Aventura 3D (Ejemplo)", "examples/adventure_3d/scenes/main.lscene"),
                            ("Plataformas 2D (Ejemplo)", "examples/platformer_2d/scenes/main.lscene"),
                        ] {
                            if ui.button(lbl).clicked() {
                                if let Ok(doc) = SceneDocument::load_from_file(path) {
                                    self.scene_path = path.to_string();
                                    self.load_scene_doc(doc, lbl);
                                    self.toast(format!("Abierta escena: {lbl}"));
                                } else {
                                    self.toast(format!("No se encontró {path}"));
                                }
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        ui.label(egui::RichText::new("Templates Jugables").size(10.5).color(egui::Color32::from_rgb(148, 163, 184)));
                        for &kind in GameTemplateKind::all() {
                            if ui.button(kind.label()).clicked() {
                                let doc = procedural::generate_template(kind, kind.label(), 42);
                                self.load_scene_doc(doc, kind.label());
                                self.toast(format!("Cargado template: {}", kind.label()));
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        if ui.button("Guardar Escena (Ctrl+S)").clicked() {
                            self.save_current_scene();
                            ui.close_menu();
                        }
                        if ui.button("Restaurar Autosave (.luro/autosave.lscene)").clicked() {
                            match SceneDocument::load_from_file(".luro/autosave.lscene") {
                                Ok(doc) => {
                                    self.load_scene_doc(doc, "Autosave");
                                    self.toast("Escena restaurada desde Autosave");
                                }
                                Err(_) => self.toast("No existe .luro/autosave.lscene todavía"),
                            }
                            ui.close_menu();
                        }
                        if ui.button("Exportar (Steam / Android / iOS)").clicked() {
                            self.focus_or_open_tab(EditorTab::Export);
                            ui.close_menu();
                        }
                    });

                    ui.menu_button("Layouts", |ui| {
                        if ui.button("Unreal 5 Default").clicked() {
                            self.dock_state = default_dock_state();
                            ui.close_menu();
                        }
                        if ui.button("AI Studio (Copiloto Amplio)").clicked() {
                            self.dock_state = ai_studio_dock_state();
                            ui.close_menu();
                        }
                        if ui.button("Shader & Anim Studio").clicked() {
                            self.dock_state = shader_studio_dock_state();
                            ui.close_menu();
                        }
                    });

                    ui.menu_button("Ventanas", |ui| {
                        for tab in [
                            EditorTab::Hierarchy,
                            EditorTab::Inspector,
                            EditorTab::AiCopilot,
                            EditorTab::Assets,
                            EditorTab::UiDesigner,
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
                        ] {
                            if ui.button(tab.title()).clicked() {
                                self.focus_or_open_tab(tab);
                                ui.close_menu();
                            }
                        }
                    });

                    ui.separator();

                    // --- Center Transport Controls (Unreal / Unity Play Bar) ---
                    let is_playing = self.session.play_state == EditorPlayState::Playing;
                    let play_btn = if is_playing {
                        egui::Button::new(egui::RichText::new("Pausar").strong().color(egui::Color32::WHITE))
                            .fill(egui::Color32::from_rgb(217, 119, 6))
                    } else {
                        egui::Button::new(egui::RichText::new("Play").strong().color(egui::Color32::WHITE))
                            .fill(egui::Color32::from_rgb(16, 155, 98))
                    };
                    if ui.add(play_btn).clicked() {
                        match self.session.play_state {
                            EditorPlayState::Editing => {
                                self.sculpt_mode = false;
                                self.foliage_mode = false;
                                self.session.enter_play_mode(&self.world);
                                if self.world.cinematic_track.as_ref().is_some_and(|c| c.autoplay_on_enter && !c.keyframes.is_empty()) {
                                    self.cinematic_playing = true;
                                    self.cinematic_time = 0.0;
                                    self.cinematic_subtitle = None;
                                }
                                self.physics.reset(self.world.mode);
                                if self.world.mode == SceneMode::D3 {
                                    self.physics.sync_terrain_heightfield(
                                        self.terrain.grid_size,
                                        self.terrain.world_size,
                                        &self.terrain.heights,
                                    );
                                }
                                self.stdlib.reset();
                                self.scripts.reset_runtime_state();
                                let mood = if self.world.scene_name.to_lowercase().contains("neon")
                                    || self.world.scene_name.to_lowercase().contains("arena")
                                {
                                    AmbientMusicMood::NeonArena
                                } else if self.world.mode == SceneMode::D2 {
                                    AmbientMusicMood::Dungeon
                                } else {
                                    AmbientMusicMood::Adventure
                                };
                                self.audio.start_ambient_music(mood);
                                self.audio.play_procedural(ProceduralSfxPreset::UiClick, 0.35);
                                self.toast("Modo Juego: WASD Mover | Shift Correr | Espacio Saltar | F Atacar");
                            }
                            EditorPlayState::Playing => self.session.play_state = EditorPlayState::Paused,
                            EditorPlayState::Paused => self.session.play_state = EditorPlayState::Playing,
                        }
                    }
                    if ui
                        .add_enabled(
                            self.session.play_state != EditorPlayState::Editing,
                            egui::Button::new(egui::RichText::new("Stop").color(egui::Color32::WHITE))
                                .fill(egui::Color32::from_rgb(185, 45, 55)),
                        )
                        .on_hover_text("Detener Play Mode y restaurar escena")
                        .clicked()
                    {
                        if let Some(restored) = self.session.stop_play_mode() {
                            self.world = restored;
                            self.physics.reset(self.world.mode);
                            self.stdlib.reset();
                            self.scripts.reset_runtime_state();
                            self.audio.stop_music();
                            self.anim_clip_idx = 0;
                            self.anim_crossfade.reset_to(0);
                            self.cinematic_playing = false;
                            self.cinematic_subtitle = None;
                            self.toast("Escena restaurada");
                        }
                    }

                    ui.separator();

                    // Quick Search (Ctrl+K) + Wide AI Studio toggle
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Buscar / Comandos   Ctrl+K")
                                    .size(11.5)
                                    .color(egui::Color32::from_rgb(186, 200, 224)),
                            )
                            .fill(egui::Color32::from_rgb(22, 27, 38)),
                        )
                        .clicked()
                    {
                        self.command_palette_open = true;
                        self.command_palette_query.clear();
                    }

                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("AI Studio")
                                    .strong()
                                    .size(11.5)
                                    .color(egui::Color32::from_rgb(224, 242, 254)),
                            )
                            .fill(egui::Color32::from_rgb(18, 74, 118)),
                        )
                        .on_hover_text("Abre el layout amplio de Copiloto IA (40% de pantalla)")
                        .clicked()
                    {
                        self.dock_state = ai_studio_dock_state();
                        self.focus_or_open_tab(EditorTab::AiCopilot);
                    }

                    // --- Right Zone: Live Engine Telemetry Pill ---
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let fps_col = if self.fps_smooth >= 55.0 {
                            egui::Color32::from_rgb(74, 222, 128)
                        } else if self.fps_smooth >= 30.0 {
                            egui::Color32::from_rgb(251, 191, 36)
                        } else {
                            egui::Color32::from_rgb(248, 113, 113)
                        };
                        let perf_text = format!(
                            "{:.0} FPS · {:.1}ms · {} batches · {:.1}k tris",
                            self.fps_smooth,
                            self.frame_ms_smooth,
                            self.last_stats.instanced_batches,
                            self.last_stats.triangles as f32 / 1000.0,
                        );
                        if ui
                            .add(
                                egui::Button::new(egui::RichText::new(perf_text).size(11.0).color(fps_col))
                                    .fill(egui::Color32::from_rgb(18, 23, 33)),
                            )
                            .on_hover_text("Abrir Profiler & AI QA")
                            .clicked()
                        {
                            self.focus_or_open_tab(EditorTab::ProfilerQa);
                        }
                    });
                });

                if self.sculpt_mode {
                    ui.add_space(3.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.strong(egui::RichText::new("Escultura de Terreno:").color(egui::Color32::from_rgb(251, 191, 36)));
                        ui.selectable_value(&mut self.sculpt_brush, TerrainBrush::Raise, "Elevar");
                        ui.selectable_value(&mut self.sculpt_brush, TerrainBrush::Lower, "Bajar");
                        ui.selectable_value(&mut self.sculpt_brush, TerrainBrush::Smooth, "Suavizar");
                        ui.selectable_value(&mut self.sculpt_brush, TerrainBrush::Flatten, "Aplanar");
                        ui.add(egui::Slider::new(&mut self.sculpt_radius, 1.5..=14.0).text("Radio"));
                        ui.add(egui::Slider::new(&mut self.sculpt_strength, 0.03..=0.5).text("Fuerza"));
                        if ui.small_button("Reset Valle").clicked() {
                            self.terrain = EditableTerrain::default_valley(64, 48.0);
                            self.terrain_dirty = true;
                        }
                        if ui.small_button("Salir").clicked() {
                            self.sculpt_mode = false;
                        }
                    });
                } else if self.foliage_mode {
                    ui.add_space(3.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.strong(egui::RichText::new("Brocha de Follaje:").color(egui::Color32::from_rgb(52, 211, 153)));
                        ui.selectable_value(&mut self.foliage_preset, 0, "Pinos");
                        ui.selectable_value(&mut self.foliage_preset, 1, "Rocas");
                        ui.selectable_value(&mut self.foliage_preset, 2, "Cristales");
                        ui.selectable_value(&mut self.foliage_preset, 3, "Bosque Mixto");
                        ui.add(egui::Slider::new(&mut self.foliage_radius, 1.5..=12.0).text("Radio"));
                        ui.add(egui::Slider::new(&mut self.foliage_spacing, 1.0..=5.0).text("Espaciado"));
                        if ui.small_button("Salir").clicked() {
                            self.foliage_mode = false;
                        }
                    });
                } else if self.tilemap_mode && self.world.mode == SceneMode::D2 {
                    ui.add_space(3.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.strong(egui::RichText::new("Tilemap 2D (Grid 1x1):").color(egui::Color32::from_rgb(56, 189, 248)));
                        ui.selectable_value(&mut self.tilemap_brush, 0, "Bloque Solido");
                        ui.selectable_value(&mut self.tilemap_brush, 1, "Plataforma Cesped");
                        ui.selectable_value(&mut self.tilemap_brush, 2, "Moneda");
                        ui.selectable_value(&mut self.tilemap_brush, 3, "Enemigo");
                        ui.label(egui::RichText::new("Clic Izq: Pintar | Shift+Clic: Borrar").size(11.0).color(egui::Color32::from_rgb(148, 163, 184)));
                        if ui.small_button("Salir").clicked() {
                            self.tilemap_mode = false;
                        }
                    });
                }
            });
    }

    fn paint_tile_2d_at(&mut self, world_x: f32, world_y: f32, erase: bool) {
        let gx = world_x.round();
        let gy = world_y.round();

        // Find existing tile at this grid cell (excluding Player)
        let mut existing: Option<uuid::Uuid> = None;
        for (entity, (stable, t)) in self.world.ecs.query::<(&luro_core::StableId, &Transform3D)>().iter() {
            if let Ok(tag) = self.world.ecs.get::<&Tag>(entity) {
                if tag.0 == "Player" {
                    continue;
                }
            }
            if (t.position.x - gx).abs() < 0.45 && (t.position.y - gy).abs() < 0.45 {
                existing = Some(stable.0);
                break;
            }
        }

        if erase {
            if let Some(id) = existing {
                self.world.despawn_by_uuid(id);
                self.world.propagate_transforms();
            }
            return;
        }
        if existing.is_some() {
            return;
        }

        let (name, color, scale, is_solid, tag, script) = match self.tilemap_brush {
            0 => ("TileStone", [0.42, 0.48, 0.58, 1.0], Vec3::new(1.0, 1.0, 1.0), true, None, None),
            1 => ("TileGrass", [0.24, 0.72, 0.36, 1.0], Vec3::new(1.0, 0.45, 1.0), true, None, None),
            2 => ("TileCoin", [1.0, 0.85, 0.20, 1.0], Vec3::new(0.55, 0.55, 1.0), false, Some("Collectible"), Some("luro.gameplay.collectible")),
            _ => ("TileEnemy", [0.95, 0.28, 0.35, 1.0], Vec3::new(0.85, 0.85, 1.0), false, Some("Enemy"), Some("luro.ai.patrol_enemy")),
        };

        let mut bp = EntityBlueprint::new(format!("{name}_{}_{}", gx as i32, gy as i32));
        bp.tag = tag.map(ToString::to_string);
        bp.transform.position = Vec3::new(gx, gy, 0.05);
        bp.transform.scale = scale;
        bp.sprite = Some(SpriteComponent {
            texture_path: String::new(),
            color,
            sorting_layer: 1,
            ..SpriteComponent::default()
        });
        if is_solid {
            bp.rigid_body = Some(RigidBodyKind::Static);
            bp.collider = Some(ColliderShape::Box {
                half_extents: [scale.x * 0.5, scale.y * 0.5, 0.5],
            });
        }
        if let Some(s_uri) = script {
            bp.scripts.push(ScriptAttachment {
                script_uri: s_uri.into(),
                params: BTreeMap::from([("points".into(), "25".into()), ("patrol_radius".into(), "2.0".into())]),
            });
        }
        self.world.spawn_blueprint(&bp);
        self.world.propagate_transforms();
    }

    fn ensure_asset_thumbnail(
        &mut self,
        rs: &eframe::egui_wgpu::RenderState,
        key: &str,
        mesh_uri: &str,
        color: [f32; 4],
    ) -> egui::TextureId {
        if let Some((_, id)) = self.asset_thumbnails.get(key) {
            return *id;
        }
        let (tex, view) = self
            .renderer
            .render_mesh_thumbnail(&rs.device, &rs.queue, mesh_uri, color, 96);
        let id = rs
            .renderer
            .write()
            .register_native_texture(&rs.device, &view, wgpu::FilterMode::Linear);
        self.asset_thumbnails.insert(key.to_string(), (tex, id));
        id
    }

    fn paint_foliage_at(&mut self, center: Vec3) {
        let mut seed = self.foliage_paint_seed;
        let mut next_f = || -> f32 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 33) as f32) / (u32::MAX as f32)
        };

        let min_dist_sq = self.foliage_spacing * self.foliage_spacing;
        for _ in 0..3 {
            let angle = next_f() * std::f32::consts::TAU;
            let r = next_f().sqrt() * self.foliage_radius;
            let px = (center.x + angle.cos() * r).clamp(-22.0, 22.0);
            let pz = (center.z + angle.sin() * r).clamp(-22.0, 22.0);

            // Enforce minimum Poisson-like spacing against existing non-terrain entities
            let mut too_close = false;
            for (_e, (stable, t)) in self.world.ecs.query::<(&luro_core::StableId, &Transform3D)>().iter() {
                if self.is_ground_or_terrain(stable.0) {
                    continue;
                }
                let dx = t.position.x - px;
                let dz = t.position.z - pz;
                if dx * dx + dz * dz < min_dist_sq {
                    too_close = true;
                    break;
                }
            }
            if too_close {
                continue;
            }

            let pick = match self.foliage_preset {
                0 => 0,
                1 => 1,
                2 => 2,
                _ => {
                    let v = next_f();
                    if v < 0.65 { 0 } else if v < 0.90 { 1 } else { 2 }
                }
            };
            let (base_name, uri, y_off, color, scale_min, scale_max, tag) = match pick {
                0 => ("PineTree", "builtin://pine_tree", 0.0, [0.92, 1.0, 0.92, 1.0], 0.82, 1.32, None),
                1 => ("Boulder", "builtin://rock", 0.0, [0.85, 0.86, 0.90, 1.0], 0.70, 1.35, None),
                _ => ("Crystal", "builtin://crystal", 0.35, [0.42, 0.94, 1.0, 1.0], 0.75, 1.15, Some("Collectible")),
            };

            let py = self.terrain.sample_height(px, pz) + y_off;
            let yaw = next_f() * std::f32::consts::TAU;
            let sc = scale_min + next_f() * (scale_max - scale_min);
            let mut bp = EntityBlueprint::new(format!("{base_name}_{}", self.world.entity_count() + 1));
            bp.tag = tag.map(ToString::to_string);
            bp.transform.position = Vec3::new(px, py, pz);
            bp.transform.rotation = Quat::from_rotation_y(yaw);
            bp.transform.scale = Vec3::splat(sc);
            bp.mesh = Some(MeshComponent {
                mesh_uri: uri.to_string(),
                material_uri: None,
                base_color: color,
                metallic: if pick == 2 { 0.75 } else { 0.05 },
                roughness: if pick == 2 { 0.16 } else { 0.78 },
                cast_shadows: true,
            });
            self.world.spawn_blueprint(&bp);
        }
        self.foliage_paint_seed = seed;
        self.world.propagate_transforms();
    }

    // --- Tab Content Renderers ---

    fn ui_viewport(&mut self, ui: &mut egui::Ui, render_state: Option<&eframe::egui_wgpu::RenderState>) {
        let avail = ui.available_size();
        let ppp = ui.ctx().pixels_per_point();
        let px_w = (avail.x * ppp).round().max(64.0) as u32;
        let px_h = (avail.y * ppp).round().max(64.0) as u32;
        self.camera.aspect_ratio = (px_w as f32) / (px_h.max(1) as f32);

        let Some(rs) = render_state else { return };

        // Upload any pending terrain, multimodal PBR, HDRI skybox & GPU Skeletal Skinning pose!
        if self.terrain_dirty {
            self.renderer.upload_mesh(&rs.device, "procedural://terrain", &self.terrain.build_mesh());
            self.terrain_dirty = false;
        }
        for (key, albedo, normal) in self.pending_pbr_uploads.drain(..) {
            let _ = self.renderer.load_pbr_pair(&rs.device, &rs.queue, key, albedo, normal);
        }
        let queued_shaders: Vec<(String, String)> = self.pending_custom_shaders.drain(..).collect();
        for (uri, live_wgsl) in queued_shaders {
            match self.renderer.register_custom_shader(&rs.device, &uri, &live_wgsl) {
                Ok(()) => {
                    self.shader_validation_status = format!("GPU Live activo: {uri}");
                    self.toast(format!("⚡ Shader GPU compilado en vivo: {uri}"));
                }
                Err(e) => {
                    self.shader_validation_status = format!("Error Shader GPU ({uri}): {e}");
                    self.toast(format!("❌ Error Shader GPU ({uri}): {e}"));
                }
            }
        }
        if let Some(preset) = self.pending_hdri_preset.take() {
            self.renderer.set_hdri_preset(&rs.device, &rs.queue, preset);
            self.hdri_preset = preset;
        }
        if let Some(path) = self.pending_hdri_file.take() {
            match self.renderer.load_hdri_file(&rs.device, &rs.queue, &path) {
                Ok(()) => self.toast(format!("🌌 Skybox HDRI cargado: {}", path.file_name().unwrap_or_default().to_string_lossy())),
                Err(e) => self.toast(format!("❌ Error cargando HDRI: {e}")),
            }
        }
        if self.skinned_rig_dirty {
            self.renderer.upload_skinned_asset(&rs.device, "builtin://hero", &self.skinned_rig);
            self.skinned_rig_dirty = false;
        }
        if self.anim_playing {
            let slope_ik = if self.anim_foot_ik_enabled && self.world.mode == SceneMode::D3 {
                self.world
                    .ecs
                    .query::<(&Tag, &Transform3D)>()
                    .iter()
                    .find(|(_, (tag, _))| tag.0 == "Player")
                    .map(|(_, (_, t))| {
                        let right = (t.rotation * Vec3::X).normalize_or_zero();
                        let hc = self.terrain.sample_height(t.position.x, t.position.z);
                        let hl = self.terrain.sample_height(
                            t.position.x - right.x * 0.28,
                            t.position.z - right.z * 0.28,
                        );
                        let hr = self.terrain.sample_height(
                            t.position.x + right.x * 0.28,
                            t.position.z + right.z * 0.28,
                        );
                        (hl - hc, hr - hc)
                    })
                    .unwrap_or((0.0, 0.0))
            } else {
                (0.0, 0.0)
            };
            let pose = self.anim_crossfade.evaluate(&self.skinned_rig, slope_ik);
            self.renderer.update_skin_pose(&rs.queue, "builtin://hero", &pose);
        }

        self.ensure_viewport_target(rs, px_w, px_h);
        let free_drag_ring = self.free_drag.as_ref().and_then(|fd| {
            let e = self.world.entity_by_uuid(fd.entity_uuid)?;
            let t = *self.world.ecs.get::<&Transform3D>(e).ok()?;
            let ground_y = if self.world.mode == SceneMode::D3 {
                self.terrain.sample_height(t.position.x, t.position.z)
            } else {
                t.position.y
            };
            let (yaw, _, _) = t.rotation.to_euler(EulerRot::YXZ);
            Some((
                Vec3::new(t.position.x, ground_y, t.position.z),
                fd.footprint_radius,
                yaw,
                fd.is_clear,
            ))
        });
        let brush_ring = if self.session.play_state == EditorPlayState::Editing && self.world.mode == SceneMode::D3 {
            if self.sculpt_mode {
                self.hover_terrain_hit.map(|p| (p, self.sculpt_radius, [1.0, 0.72, 0.18, 0.95]))
            } else if self.foliage_mode {
                self.hover_terrain_hit.map(|p| (p, self.foliage_radius, [0.22, 0.96, 0.54, 0.95]))
            } else {
                None
            }
        } else {
            None
        };
        if let Some(target) = &self.viewport_target {
            self.last_stats = self.renderer.render_to_view(
                &rs.device,
                &rs.queue,
                &target.view,
                target.width,
                target.height,
                &self.world,
                &self.camera,
                RenderOverlayOptions {
                    show_grid: self.show_grid || self.free_drag.is_some(),
                    show_colliders: self.show_colliders,
                    enable_shadows: self.enable_shadows,
                    enable_bloom: self.enable_bloom,
                    enable_particles: self.enable_particles,
                    debug_mode: self.debug_mode,
                    active_gizmo_axis: self.active_gizmo_axis,
                    gizmo_visual_mode: match self.session.gizmo_mode {
                        GizmoMode::Translate => GizmoVisualMode::Translate,
                        GizmoMode::Rotate => GizmoVisualMode::Rotate,
                        GizmoMode::Scale => GizmoVisualMode::Scale,
                    },
                    selected_entity: if self.session.play_state == EditorPlayState::Editing && !self.sculpt_mode && !self.foliage_mode && !self.tilemap_mode {
                        self.session.selected_entity
                    } else {
                        None
                    },
                    multi_selected: if self.session.play_state == EditorPlayState::Editing && !self.sculpt_mode && !self.foliage_mode && !self.tilemap_mode {
                        self.session.all_selected()
                    } else {
                        Vec::new()
                    },
                    free_drag_ring,
                    brush_ring,
                    msaa_4x: self.msaa_4x,
                    graphics_quality: self.graphics_quality,
                    post_process: self.post_process,
                    clear_color: [0.08, 0.10, 0.15, 1.0],
                },
            );

            let (rect, response) = ui.allocate_exact_size(avail, egui::Sense::click_and_drag());
            ui.painter().image(
                target.egui_id,
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );

            // Unreal-5-Style Floating Viewport Overlay Regions (guarded against accidental 3D picking)
            let tl_w = (rect.width() * 0.58).clamp(260.0, 515.0);
            let tl_hud_rect = egui::Rect::from_min_size(rect.min + egui::vec2(10.0, 10.0), egui::vec2(tl_w, 30.0));
            let tr_w = (rect.width() * 0.38).clamp(210.0, 315.0);
            let tr_hud_rect = egui::Rect::from_min_size(
                egui::pos2((rect.max.x - tr_w - 10.0).max(tl_hud_rect.max.x + 8.0), rect.min.y + 10.0),
                egui::vec2(tr_w, 30.0),
            );
            let compass_size = 66.0_f32;
            let compass_rect = egui::Rect::from_min_size(
                egui::pos2(rect.max.x - compass_size - 14.0, tr_hud_rect.max.y + 10.0),
                egui::vec2(compass_size, compass_size),
            );
            let pointer_in_hud = response
                .interact_pointer_pos()
                .or_else(|| ui.input(|i| i.pointer.hover_pos()))
                .map(|p| {
                    self.session.play_state == EditorPlayState::Editing
                        && (tl_hud_rect.contains(p)
                            || tr_hud_rect.contains(p)
                            || (self.world.mode == SceneMode::D3 && compass_rect.contains(p)))
                })
                .unwrap_or(false);

            if response.hovered() && !pointer_in_hud {
                let scroll = ui.input(|i| i.raw_scroll_delta.y);
                if scroll.abs() > 0.1 {
                    let factor = if scroll > 0.0 { 0.88 } else { 1.13 };
                    self.camera.zoom(factor, self.world.mode);
                }
            }

            if response.dragged_by(egui::PointerButton::Secondary) {
                let delta = response.drag_delta();
                match self.world.mode {
                    SceneMode::D3 => {
                        self.camera.orbit(delta.x * 0.008, delta.y * 0.008);
                        if !ui.ctx().wants_keyboard_input() && self.session.play_state == EditorPlayState::Editing {
                            let (mut fwd, mut rgt, mut up, mut boost) = (0.0, 0.0, 0.0, 1.0);
                            ui.ctx().input(|i| {
                                if i.key_down(egui::Key::W) { fwd += 1.0; }
                                if i.key_down(egui::Key::S) { fwd -= 1.0; }
                                if i.key_down(egui::Key::D) { rgt += 1.0; }
                                if i.key_down(egui::Key::A) { rgt -= 1.0; }
                                if i.key_down(egui::Key::E) { up += 1.0; }
                                if i.key_down(egui::Key::Q) { up -= 1.0; }
                                if i.modifiers.shift { boost = 2.2; }
                            });
                            if fwd != 0.0 || rgt != 0.0 || up != 0.0 {
                                self.camera.fly_move(fwd, rgt, up, self.fly_speed * boost, self.last_dt);
                            }
                        }
                    }
                    SceneMode::D2 => self.camera.pan(delta.x, delta.y, SceneMode::D2),
                }
            } else if response.dragged_by(egui::PointerButton::Middle) {
                let delta = response.drag_delta();
                self.camera.pan(delta.x, delta.y, self.world.mode);
            }

            if self.session.play_state == EditorPlayState::Editing {
                // Live terrain hover raycast for 3D Sculpt & Foliage brush rings
                if (self.sculpt_mode || self.foliage_mode) && self.world.mode == SceneMode::D3 && !pointer_in_hud {
                    if let Some(pos) = response.hover_pos().or_else(|| response.interact_pointer_pos()) {
                        if rect.contains(pos) {
                            let nx = (pos.x - rect.min.x) / rect.width().max(1.0);
                            let ny = (pos.y - rect.min.y) / rect.height().max(1.0);
                            let (origin, dir) = self.camera.screen_to_ray(nx, ny, SceneMode::D3);
                            self.hover_terrain_hit = self
                                .camera
                                .ray_terrain_hit(origin, dir, |x, z| self.terrain.sample_height(x, z));
                        }
                    }
                } else {
                    self.hover_terrain_hit = None;
                }

                if self.sculpt_mode && self.world.mode == SceneMode::D3 {
                    if !pointer_in_hud && (response.dragged_by(egui::PointerButton::Primary) || response.clicked_by(egui::PointerButton::Primary)) {
                        if let Some(hit) = self.hover_terrain_hit {
                            self.terrain.sculpt(hit.x, hit.z, self.sculpt_radius, self.sculpt_strength, self.sculpt_brush);
                            self.terrain_dirty = true;
                        }
                    }
                } else if self.foliage_mode && self.world.mode == SceneMode::D3 {
                    if !pointer_in_hud && (response.drag_started_by(egui::PointerButton::Primary) || response.clicked_by(egui::PointerButton::Primary)) {
                        if self.foliage_stroke_before.is_none() {
                            self.foliage_stroke_before = Some(self.world.to_scene_document());
                        }
                    }
                    if !pointer_in_hud && (response.dragged_by(egui::PointerButton::Primary) || response.clicked_by(egui::PointerButton::Primary)) {
                        if let Some(hit) = self.hover_terrain_hit {
                            self.paint_foliage_at(hit);
                        }
                    }
                    if response.drag_stopped_by(egui::PointerButton::Primary) || response.clicked_by(egui::PointerButton::Primary) {
                        if let Some(before) = self.foliage_stroke_before.take() {
                            let after = self.world.to_scene_document();
                            if after.entities.len() != before.entities.len() {
                                let added = after.entities.len().saturating_sub(before.entities.len());
                                self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                                    label: format!("Foliage Brush (+{added})"),
                                    before,
                                    after,
                                });
                                self.toast(format!("Follaje pintado (+{added} props | Ctrl+Z disponible)"));
                            }
                        }
                    }
                } else if self.tilemap_mode && self.world.mode == SceneMode::D2 {
                    if !pointer_in_hud && (response.drag_started_by(egui::PointerButton::Primary) || response.clicked_by(egui::PointerButton::Primary)) {
                        if self.tilemap_stroke_before.is_none() {
                            self.tilemap_stroke_before = Some(self.world.to_scene_document());
                        }
                    }
                    if !pointer_in_hud && (response.dragged_by(egui::PointerButton::Primary) || response.clicked_by(egui::PointerButton::Primary)) {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let nx = (pos.x - rect.min.x) / rect.width().max(1.0);
                            let ny = (pos.y - rect.min.y) / rect.height().max(1.0);
                            let (ro, _) = self.camera.screen_to_ray(nx, ny, SceneMode::D2);
                            let erase = ui.input(|i| i.modifiers.shift);
                            self.paint_tile_2d_at(ro.x, ro.y, erase);
                        }
                    }
                    if response.drag_stopped_by(egui::PointerButton::Primary) || response.clicked_by(egui::PointerButton::Primary) {
                        if let Some(before) = self.tilemap_stroke_before.take() {
                            let after = self.world.to_scene_document();
                            if after.entities.len() != before.entities.len() {
                                self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                                    label: "Tilemap 2D Paint".into(),
                                    before,
                                    after,
                                });
                            }
                        }
                    }
                } else {
                    if !pointer_in_hud && response.drag_started_by(egui::PointerButton::Primary) && self.dragging_asset.is_none() {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let nx = (pos.x - rect.min.x) / rect.width().max(1.0);
                            let ny = (pos.y - rect.min.y) / rect.height().max(1.0);
                            let (ro, rd) = self.camera.screen_to_ray(nx, ny, self.world.mode);

                            // 1. Check XYZ Gizmo arrows first (for vertical Y lift / single-axis / Rotate / Scale)
                            let mut hit_axis = GizmoAxis::None;
                            if let Some(sel) = self.session.selected_entity {
                                if let Some(e) = self.world.entity_by_uuid(sel) {
                                    if let Ok(t) = self.world.ecs.get::<&Transform3D>(e) {
                                        let axis = self.camera.pick_gizmo_axis(ro, rd, t.position, 2.0);
                                        if axis != GizmoAxis::None {
                                            hit_axis = axis;
                                            self.active_gizmo_axis = axis;
                                            self.gizmo_drag_start_transform = Some(*t);
                                        }
                                    }
                                }
                            }

                            // 2. Otherwise: The Sims-style Free Ground-Plane Drag OR Marquee Box Selection!
                            if hit_axis == GizmoAxis::None {
                                let picked_non_ground = self
                                    .world
                                    .pick_entity_ray(ro, rd)
                                    .filter(|&id| !self.is_ground_or_terrain(id));

                                if let Some(picked) = picked_non_ground {
                                    if !self.session.is_selected(picked) {
                                        self.session.select_single(Some(picked));
                                    } else {
                                        self.session.selected_entity = Some(picked);
                                    }
                                    if let Some(e) = self.world.entity_by_uuid(picked) {
                                        if let Ok(t) = self.world.ecs.get::<&Transform3D>(e) {
                                            let t_copy = *t;
                                            let footprint_radius = self.estimate_entity_footprint(picked);
                                            let (grab_offset_xz, height_above_terrain) = match self.world.mode {
                                                SceneMode::D3 => {
                                                    let ground_at_obj = self.terrain.sample_height(t_copy.position.x, t_copy.position.z);
                                                    let hit = self
                                                        .camera
                                                        .ray_terrain_hit(ro, rd, |x, z| self.terrain.sample_height(x, z))
                                                        .unwrap_or(Vec3::new(t_copy.position.x, ground_at_obj, t_copy.position.z));
                                                    (
                                                        Vec3::new(t_copy.position.x - hit.x, 0.0, t_copy.position.z - hit.z),
                                                        t_copy.position.y - ground_at_obj,
                                                    )
                                                }
                                                SceneMode::D2 => {
                                                    (Vec3::new(t_copy.position.x - ro.x, t_copy.position.y - ro.y, 0.0), 0.0)
                                                }
                                            };
                                            // Capture multi-selected peers so the whole group glides together!
                                            let mut peers = Vec::new();
                                            for peer_id in self.session.all_selected() {
                                                if peer_id == picked || self.is_ground_or_terrain(peer_id) {
                                                    continue;
                                                }
                                                if let Some(pe) = self.world.entity_by_uuid(peer_id) {
                                                    if let Ok(pt) = self.world.ecs.get::<&Transform3D>(pe) {
                                                        let peer_ground = if self.world.mode == SceneMode::D3 {
                                                            self.terrain.sample_height(pt.position.x, pt.position.z)
                                                        } else {
                                                            0.0
                                                        };
                                                        let rel_off = Vec3::new(
                                                            pt.position.x - t_copy.position.x,
                                                            pt.position.y - t_copy.position.y,
                                                            pt.position.z - t_copy.position.z,
                                                        );
                                                        peers.push((peer_id, rel_off, pt.position.y - peer_ground));
                                                    }
                                                }
                                            }
                                            let is_clear = self.check_placement_clear(picked, t_copy.position, footprint_radius);
                                            self.free_drag = Some(FreeDragState {
                                                entity_uuid: picked,
                                                before_scene: self.world.to_scene_document(),
                                                start_transform: t_copy,
                                                grab_offset_xz,
                                                height_above_terrain,
                                                footprint_radius,
                                                is_clear,
                                                peers,
                                            });
                                        }
                                    }
                                } else {
                                    // Clicked on empty ground/sky -> Start Marquee Box Multi-Selection!
                                    self.marquee_start = Some(pos);
                                    self.marquee_current = Some(pos);
                                }
                            }
                        }
                    }

                    // Active Marquee Box Selection update
                    if response.dragged_by(egui::PointerButton::Primary) && self.marquee_start.is_some() {
                        if let Some(pos) = response.interact_pointer_pos() {
                            self.marquee_current = Some(pos);
                        }
                    }

                    // Active Sims-Style Free Ground-Plane Dragging (single or multi-selected group)!
                    if response.dragged_by(egui::PointerButton::Primary) && self.free_drag.is_some() {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let nx = (pos.x - rect.min.x) / rect.width().max(1.0);
                            let ny = (pos.y - rect.min.y) / rect.height().max(1.0);
                            let (ro, rd) = self.camera.screen_to_ray(nx, ny, self.world.mode);

                            let (shift_down, alt_down, rot_left, rot_right) = ui.input(|i| {
                                (
                                    i.modifiers.shift,
                                    i.modifiers.alt,
                                    i.key_pressed(egui::Key::Comma) || i.key_pressed(egui::Key::Q),
                                    i.key_pressed(egui::Key::Period)
                                        || i.key_pressed(egui::Key::E)
                                        || i.key_pressed(egui::Key::R),
                                )
                            });
                            let use_snap = (self.sims_grid_snap && !alt_down) || (!self.sims_grid_snap && shift_down);
                            let snap_step = self.sims_snap_step.max(0.25);

                            let (entity_uuid, grab_off, height_off, footprint_r, peers_snapshot) = {
                                let fd = self.free_drag.as_ref().unwrap();
                                (
                                    fd.entity_uuid,
                                    fd.grab_offset_xz,
                                    fd.height_above_terrain,
                                    fd.footprint_radius,
                                    fd.peers.clone(),
                                )
                            };

                            let mut updated_pos = None;
                            if let Some(e) = self.world.entity_by_uuid(entity_uuid) {
                                if let Ok(mut t) = self.world.ecs.get::<&mut Transform3D>(e) {
                                    match self.world.mode {
                                        SceneMode::D3 => {
                                            if let Some(hit) = self
                                                .camera
                                                .ray_terrain_hit(ro, rd, |x, z| self.terrain.sample_height(x, z))
                                            {
                                                let mut tx = (hit.x + grab_off.x).clamp(-22.5, 22.5);
                                                let mut tz = (hit.z + grab_off.z).clamp(-22.5, 22.5);
                                                if use_snap {
                                                    tx = (tx / snap_step).round() * snap_step;
                                                    tz = (tz / snap_step).round() * snap_step;
                                                }
                                                let ground_y = self.terrain.sample_height(tx, tz);
                                                t.position = Vec3::new(tx, ground_y + height_off, tz);
                                            }
                                        }
                                        SceneMode::D2 => {
                                            let mut tx = ro.x + grab_off.x;
                                            let mut ty = ro.y + grab_off.y;
                                            if use_snap {
                                                tx = (tx / snap_step).round() * snap_step;
                                                ty = (ty / snap_step).round() * snap_step;
                                            }
                                            t.position.x = tx;
                                            t.position.y = ty;
                                        }
                                    }
                                    if rot_left {
                                        t.rotation = (Quat::from_rotation_y(-45.0_f32.to_radians()) * t.rotation).normalize();
                                    }
                                    if rot_right {
                                        t.rotation = (Quat::from_rotation_y(45.0_f32.to_radians()) * t.rotation).normalize();
                                    }
                                    updated_pos = Some(t.position);
                                }
                                // Move all multi-selected peers together conforming to the terrain!
                                if let Some(primary_pos) = updated_pos {
                                    for (peer_id, rel_off, peer_h) in &peers_snapshot {
                                        if let Some(pe) = self.world.entity_by_uuid(*peer_id) {
                                            if let Ok(mut pt) = self.world.ecs.get::<&mut Transform3D>(pe) {
                                                match self.world.mode {
                                                    SceneMode::D3 => {
                                                        let px = (primary_pos.x + rel_off.x).clamp(-22.5, 22.5);
                                                        let pz = (primary_pos.z + rel_off.z).clamp(-22.5, 22.5);
                                                        let py = self.terrain.sample_height(px, pz) + *peer_h;
                                                        pt.position = Vec3::new(px, py, pz);
                                                    }
                                                    SceneMode::D2 => {
                                                        pt.position.x = primary_pos.x + rel_off.x;
                                                        pt.position.y = primary_pos.y + rel_off.y;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                self.world.propagate_transforms();
                            }
                            if let Some(new_p) = updated_pos {
                                let clear = self.check_placement_clear(entity_uuid, new_p, footprint_r);
                                if let Some(fd) = &mut self.free_drag {
                                    fd.is_clear = clear;
                                }
                            }
                        }
                    }

                    // Active XYZ Gizmo Axis Dragging (single-axis precision, Y elevation, Rotate, Scale)
                    if response.dragged_by(egui::PointerButton::Primary) && self.active_gizmo_axis != GizmoAxis::None {
                        if let Some(sel) = self.session.selected_entity {
                            if let Some(e) = self.world.entity_by_uuid(sel) {
                                let delta = response.drag_delta();
                                let snap = ui.input(|i| i.modifiers.ctrl);
                                let amount = (delta.x - delta.y) * 0.028;
                                if let Ok(mut t) = self.world.ecs.get::<&mut Transform3D>(e) {
                                    match self.session.gizmo_mode {
                                        GizmoMode::Translate => {
                                            match self.active_gizmo_axis {
                                                GizmoAxis::X => t.position.x += delta.x * 0.03,
                                                GizmoAxis::Y => t.position.y -= delta.y * 0.03,
                                                GizmoAxis::Z => t.position.z += delta.y * 0.03,
                                                GizmoAxis::None => {}
                                            }
                                            if snap {
                                                t.position = (t.position * 2.0).round() * 0.5;
                                            }
                                        }
                                        GizmoMode::Rotate => {
                                            let q = match self.active_gizmo_axis {
                                                GizmoAxis::X => Quat::from_rotation_x(amount),
                                                GizmoAxis::Y => Quat::from_rotation_y(amount),
                                                GizmoAxis::Z => Quat::from_rotation_z(amount),
                                                GizmoAxis::None => Quat::IDENTITY,
                                            };
                                            t.rotation = (q * t.rotation).normalize();
                                        }
                                        GizmoMode::Scale => {
                                            let factor = (1.0 + amount * 0.5).clamp(0.2, 5.0);
                                            match self.active_gizmo_axis {
                                                GizmoAxis::X => t.scale.x = (t.scale.x * factor).clamp(0.1, 50.0),
                                                GizmoAxis::Y => t.scale.y = (t.scale.y * factor).clamp(0.1, 50.0),
                                                GizmoAxis::Z => t.scale.z = (t.scale.z * factor).clamp(0.1, 50.0),
                                                GizmoAxis::None => {}
                                            }
                                        }
                                    }
                                }
                                self.world.propagate_transforms();
                            }
                        }
                    }

                    if response.drag_stopped_by(egui::PointerButton::Primary) {
                        if let Some(fd) = self.free_drag.take() {
                            if !fd.peers.is_empty() {
                                let after = self.world.to_scene_document();
                                self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                                    label: format!("Move {} entities", fd.peers.len() + 1),
                                    before: fd.before_scene,
                                    after,
                                });
                                self.audio.play_procedural(ProceduralSfxPreset::UiClick, 0.22);
                            } else if let Some(e) = self.world.entity_by_uuid(fd.entity_uuid) {
                                if let Ok(after) = self.world.ecs.get::<&Transform3D>(e) {
                                    if *after != fd.start_transform {
                                        self.session.undo_stack.push(EditorCommand::SetTransform {
                                            entity_uuid: fd.entity_uuid,
                                            before: fd.start_transform,
                                            after: *after,
                                        });
                                        self.audio.play_procedural(ProceduralSfxPreset::UiClick, 0.2);
                                    }
                                }
                            }
                        }
                        if let (Some(m_start), Some(m_end)) = (self.marquee_start.take(), self.marquee_current.take()) {
                            let mrect = egui::Rect::from_two_pos(m_start, m_end);
                            if mrect.width() > 6.0 || mrect.height() > 6.0 {
                                let mut hits = Vec::new();
                                for (_e, (stable, t)) in self.world.ecs.query::<(&luro_core::StableId, &Transform3D)>().iter() {
                                    if self.is_ground_or_terrain(stable.0) {
                                        continue;
                                    }
                                    if let Some((sx, sy)) = self.camera.world_to_screen_norm(t.position, self.world.mode) {
                                        let sp = egui::pos2(rect.min.x + sx * rect.width(), rect.min.y + sy * rect.height());
                                        if mrect.contains(sp) {
                                            hits.push(stable.0);
                                        }
                                    }
                                }
                                let count = hits.len();
                                self.session.set_multi_selection(hits);
                                if count > 0 {
                                    self.toast(format!("🟦 Seleccionadas {count} entidad(es) (arrastra cualquiera juntas o Ctrl+D)"));
                                }
                            }
                        }
                        if let (Some(sel), Some(before)) = (self.session.selected_entity, self.gizmo_drag_start_transform.take()) {
                            if let Some(e) = self.world.entity_by_uuid(sel) {
                                if let Ok(after) = self.world.ecs.get::<&Transform3D>(e) {
                                    self.session.undo_stack.push(EditorCommand::SetTransform {
                                        entity_uuid: sel,
                                        before,
                                        after: *after,
                                    });
                                }
                            }
                        }
                        self.active_gizmo_axis = GizmoAxis::None;
                    }

                    if !pointer_in_hud && response.clicked_by(egui::PointerButton::Primary) {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let nx = (pos.x - rect.min.x) / rect.width().max(1.0);
                            let ny = (pos.y - rect.min.y) / rect.height().max(1.0);
                            let (origin, dir) = self.camera.screen_to_ray(nx, ny, self.world.mode);
                            let picked = self.world.pick_entity_ray(origin, dir);
                            let shift = ui.input(|i| i.modifiers.shift);
                            if shift {
                                if let Some(id) = picked {
                                    self.session.toggle_select(id);
                                }
                            } else {
                                self.session.select_single(picked);
                            }
                        }
                    }

                    // Render live translucent cyan Marquee Box overlay while dragging on empty space
                    if let (Some(m_start), Some(m_end)) = (self.marquee_start, self.marquee_current) {
                        let mrect = egui::Rect::from_two_pos(m_start, m_end);
                        ui.painter().rect_filled(
                            mrect,
                            2.0,
                            egui::Color32::from_rgba_unmultiplied(56, 189, 248, 42),
                        );
                        ui.painter().rect_stroke(
                            mrect,
                            2.0,
                            egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(56, 189, 248)),
                        );
                    }
                }
            }

            // --- Unreal Engine 5 / Unity Style Floating Viewport Toolbars & 3D Orientation Compass ---
            if self.session.play_state == EditorPlayState::Editing {
                let hud_frame = egui::Frame::none()
                    .fill(egui::Color32::from_rgba_unmultiplied(13, 17, 25, 224))
                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(42, 52, 72)))
                    .rounding(7.0)
                    .inner_margin(egui::Margin::symmetric(6.0, 3.0));

                // Top-Left Floating Viewport Bar: Camera Preset + Shading Mode + Sun Time-of-Day + Clean Text Chips
                let mut tl_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(tl_hud_rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                hud_frame.show(&mut tl_ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    egui::ComboBox::from_id_salt("vp_cam_preset")
                        .width(68.0)
                        .selected_text(match self.active_camera_preset {
                            CameraViewPreset::Perspective => "Persp",
                            CameraViewPreset::Top => "Top",
                            CameraViewPreset::Front => "Front",
                            CameraViewPreset::Side => "Side",
                            CameraViewPreset::Isometric => "Iso",
                        })
                        .show_ui(ui, |ui| {
                            for preset in [
                                CameraViewPreset::Perspective,
                                CameraViewPreset::Top,
                                CameraViewPreset::Front,
                                CameraViewPreset::Side,
                                CameraViewPreset::Isometric,
                            ] {
                                if ui.selectable_label(self.active_camera_preset == preset, preset.label()).clicked() {
                                    self.active_camera_preset = preset;
                                    self.camera.apply_view_preset(preset);
                                }
                            }
                            ui.separator();
                            if ui.button("Enfocar Selección (F)").clicked() {
                                self.focus_selected_entity();
                                ui.close_menu();
                            }
                        });

                    egui::ComboBox::from_id_salt("vp_debug_view")
                        .width(76.0)
                        .selected_text(match self.debug_mode {
                            RenderDebugMode::LitPbr => "Lit",
                            RenderDebugMode::Unlit => "Unlit",
                            RenderDebugMode::Normals => "Normals",
                            RenderDebugMode::Shadows => "Shadows",
                            RenderDebugMode::ShadowCascades => "CSM 3x",
                            RenderDebugMode::Wireframe => "Wireframe",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.debug_mode, RenderDebugMode::LitPbr, "Lit PBR");
                            ui.selectable_value(&mut self.debug_mode, RenderDebugMode::Unlit, "Unlit");
                            ui.selectable_value(&mut self.debug_mode, RenderDebugMode::Wireframe, "Wireframe");
                            ui.selectable_value(&mut self.debug_mode, RenderDebugMode::Normals, "Normals");
                            ui.selectable_value(&mut self.debug_mode, RenderDebugMode::Shadows, "Shadows");
                            ui.selectable_value(&mut self.debug_mode, RenderDebugMode::ShadowCascades, "CSM Cascades");
                        });

                    let mut tod = self.time_of_day;
                    if ui
                        .add(
                            egui::DragValue::new(&mut tod)
                                .range(5.0..=23.0)
                                .speed(0.1)
                                .prefix("Sol ")
                                .suffix("h"),
                        )
                        .on_hover_text("Hora del día en vivo (arrastra para mover el Sol 3D, nubes y sombras)")
                        .changed()
                    {
                        self.apply_time_of_day(tod);
                    }

                    let toggle_chip = |ui: &mut egui::Ui, active: bool, lbl: &str, tip: &str| -> bool {
                        let btn = egui::Button::new(egui::RichText::new(lbl).size(10.5).color(if active {
                            egui::Color32::from_rgb(224, 242, 254)
                        } else {
                            egui::Color32::from_rgb(130, 144, 168)
                        }))
                        .fill(if active {
                            egui::Color32::from_rgb(20, 82, 128)
                        } else {
                            egui::Color32::from_rgb(24, 30, 42)
                        })
                        .min_size(egui::vec2(28.0, 20.0));
                        ui.add(btn).on_hover_text(tip).clicked()
                    };
                    if toggle_chip(ui, self.enable_shadows, "CSM", "Sombras CSM 2048px") {
                        self.enable_shadows = !self.enable_shadows;
                    }
                    if toggle_chip(ui, self.enable_bloom, "Bloom", "HDR Bloom") {
                        self.enable_bloom = !self.enable_bloom;
                    }
                    if toggle_chip(ui, self.show_grid, "Grid", "Grid 3D estilo Unreal") {
                        self.show_grid = !self.show_grid;
                    }
                    if toggle_chip(ui, self.show_colliders, "Col", "Wireframe de Colisionadores") {
                        self.show_colliders = !self.show_colliders;
                    }
                    if toggle_chip(ui, self.mobile_touch_preview, "Touch", "Previsualizar Controles Táctiles") {
                        self.mobile_touch_preview = !self.mobile_touch_preview;
                    }
                    ui.menu_button(egui::RichText::new("Audio").size(10.5), |ui| {
                        ui.label(egui::RichText::new("AUDIO MIXER & MÚSICA (0 TOKENS)").size(10.5).color(egui::Color32::from_rgb(148, 163, 184)));
                        ui.checkbox(&mut self.audio.muted, "Silenciar Todo (Mute)");
                        let mut master = self.audio.master_volume;
                        if ui.add(egui::Slider::new(&mut master, 0.0..=1.2).text("Master")).changed() {
                            self.audio.set_bus_volume(AudioBus::Master, master);
                        }
                        let mut music_v = *self.audio.bus_volumes.get(&AudioBus::Music).unwrap_or(&0.45);
                        if ui.add(egui::Slider::new(&mut music_v, 0.0..=1.2).text("Música")).changed() {
                            self.audio.set_bus_volume(AudioBus::Music, music_v);
                        }
                        let mut sfx_v = *self.audio.bus_volumes.get(&AudioBus::Sfx).unwrap_or(&0.85);
                        if ui.add(egui::Slider::new(&mut sfx_v, 0.0..=1.2).text("SFX 3D")).changed() {
                            self.audio.set_bus_volume(AudioBus::Sfx, sfx_v);
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.small_button("Aventura").clicked() {
                                self.audio.start_ambient_music(AmbientMusicMood::Adventure);
                            }
                            if ui.small_button("Neon").clicked() {
                                self.audio.start_ambient_music(AmbientMusicMood::NeonArena);
                            }
                            if ui.small_button("Dungeon").clicked() {
                                self.audio.start_ambient_music(AmbientMusicMood::Dungeon);
                            }
                            if ui.small_button("Stop").clicked() {
                                self.audio.stop_music();
                            }
                        });
                    });
                    ui.menu_button(egui::RichText::new("Controles").size(10.5), |ui| {
                        ui.label(egui::RichText::new("INPUTMAP REASIGNABLE").size(10.5).color(egui::Color32::from_rgb(148, 163, 184)));
                        if let Some(waiting) = &self.rebinding_action {
                            ui.label(
                                egui::RichText::new(format!("Pulsa cualquier tecla para '{waiting}'..."))
                                    .color(egui::Color32::from_rgb(250, 204, 21))
                                    .strong(),
                            );
                        }
                        for &(act, label) in InputMap::rebindable_actions() {
                            let cur_key = self.input.map.primary_key_label(act);
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(label).size(11.0));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let is_wait = self.rebinding_action.as_deref() == Some(act);
                                    let btn_txt = if is_wait { "...".into() } else { format!("[{cur_key}]") };
                                    if ui.small_button(btn_txt).clicked() {
                                        self.rebinding_action = Some(act.to_string());
                                    }
                                });
                            });
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.small_button("Guardar controls.json").clicked() {
                                match self.input.map.save_to_file("controls.json") {
                                    Ok(()) => self.toast("Controles guardados en controls.json"),
                                    Err(e) => self.toast(format!("Error: {e}")),
                                }
                            }
                            if ui.small_button("Restaurar Defaults").clicked() {
                                self.input.map = InputMap::default_action_map();
                                self.rebinding_action = None;
                                self.toast("Controles restaurados por defecto");
                            }
                        });
                    });
                    let coop_label = self
                        .net_session
                        .as_ref()
                        .map(|n| n.status_summary())
                        .unwrap_or_else(|| "Co-Op".into());
                    ui.menu_button(egui::RichText::new(coop_label).size(10.5), |ui| {
                        ui.label(egui::RichText::new("MULTIPLAYER CO-OP (UDP / LAN)").size(10.5).color(egui::Color32::from_rgb(56, 189, 248)));
                        if let Some(net) = &self.net_session {
                            ui.label(egui::RichText::new(format!("Activo: {}", net.status_summary())).color(egui::Color32::from_rgb(74, 222, 128)));
                            if ui.button("Desconectar Co-Op").clicked() {
                                if let Some(s) = self.net_session.take() {
                                    s.disconnect();
                                }
                                for (_, uid) in self.coop_avatars.drain() {
                                    let _ = self.world.despawn_by_uuid(uid);
                                }
                                self.toast("Sesión Co-Op cerrada");
                                ui.close_menu();
                            }
                        } else {
                            if ui.button("Host Co-Op (puerto 7777)").clicked() {
                                match NetSession::host("0.0.0.0:7777", "EditorHost", &self.world.scene_name) {
                                    Ok(s) => {
                                        let st = s.status_summary();
                                        self.net_session = Some(s);
                                        self.toast(format!("Co-Op iniciado: {st} (entra en Play o usa `luro play --join 127.0.0.1:7777`)"));
                                    }
                                    Err(e) => self.toast(format!("Error iniciando Host Co-Op: {e}")),
                                }
                                ui.close_menu();
                            }
                            ui.separator();
                            ui.label("Unirse a partida (IP:Puerto):");
                            ui.add(egui::TextEdit::singleline(&mut self.coop_join_addr).desired_width(170.0));
                            if ui.button("Conectar como Cliente").clicked() {
                                let addr = self.coop_join_addr.trim().to_string();
                                match NetSession::join(&addr, "EditorAlly") {
                                    Ok(s) => {
                                        self.net_session = Some(s);
                                        self.toast(format!("Conectando a Co-Op en {addr}..."));
                                    }
                                    Err(e) => self.toast(format!("Error conectando Co-Op: {e}")),
                                }
                                ui.close_menu();
                            }
                        }
                    });
                    ui.menu_button(egui::RichText::new("Clima").size(10.5), |ui| {
                        ui.label(egui::RichText::new("CLIMA GPU EN VIVO").size(10.5).color(egui::Color32::from_rgb(148, 163, 184)));
                        for &w in WeatherKind::all() {
                            if ui.selectable_label(self.world.environment.weather == w, w.label()).clicked() {
                                self.world.environment.weather = w;
                                self.toast(format!("Clima GPU: {}", w.label()));
                            }
                        }
                        ui.separator();
                        ui.label(egui::RichText::new("CICLO DÍA / NOCHE").size(10.5).color(egui::Color32::from_rgb(148, 163, 184)));
                        if ui.add(egui::Slider::new(&mut self.world.environment.time_of_day, 0.0..=24.0).text("Hora")).changed() {
                            let tod = self.world.environment.time_of_day;
                            apply_day_night_lighting(&mut self.world, tod);
                        }
                        ui.add(egui::Slider::new(&mut self.world.environment.cycle_speed, 0.0..=4.0).text("Velocidad"));
                    });
                    ui.menu_button(egui::RichText::new("Cámara").size(10.5), |ui| {
                        ui.label(egui::RichText::new("CÁMARA CINEMÁTICA & BOOKMARKS").size(10.5).color(egui::Color32::from_rgb(148, 163, 184)));
                        ui.checkbox(&mut self.turntable_mode, "Turntable 360° Showcase");
                        ui.separator();
                        for idx in 0..4 {
                            let has_bm = self.camera_bookmarks[idx].is_some();
                            ui.horizontal(|ui| {
                                ui.label(format!("Vista #{}:", idx + 1));
                                if ui.small_button("Guardar").clicked() {
                                    self.camera_bookmarks[idx] = Some((self.camera.position, self.camera.target));
                                    self.toast(format!("Bookmark de cámara #{} guardado (Ctrl+{})", idx + 1, idx + 1));
                                }
                                if ui.add_enabled(has_bm, egui::Button::new("Ir").small()).clicked() {
                                    self.camera_glide_target = self.camera_bookmarks[idx];
                                    self.turntable_mode = false;
                                }
                            });
                        }
                    });
                    ui.menu_button(egui::RichText::new("Sky/AA").size(10.5), |ui| {
                        ui.label(egui::RichText::new("SKYBOX & HDRI IBL").size(10.5).color(egui::Color32::from_rgb(148, 163, 184)));
                        for &preset in HdriPreset::all() {
                            if ui.selectable_label(self.hdri_preset == preset, preset.label()).clicked() {
                                self.pending_hdri_preset = Some(preset);
                                ui.close_menu();
                            }
                        }
                        ui.label(
                            egui::RichText::new("Tip: también puedes soltar un .hdr desde Windows")
                                .size(10.0)
                                .color(egui::Color32::from_rgb(125, 140, 165)),
                        );
                        ui.separator();
                        ui.label(egui::RichText::new("CALIDAD & ANTI-ALIASING").size(10.5).color(egui::Color32::from_rgb(148, 163, 184)));
                        ui.checkbox(&mut self.msaa_4x, "MSAA 4x Hardware (+Depth Resolve)");
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut self.graphics_quality, GraphicsQuality::HighDesktop, "High");
                            ui.selectable_value(&mut self.graphics_quality, GraphicsQuality::Medium, "Med");
                            ui.selectable_value(&mut self.graphics_quality, GraphicsQuality::LowMobile, "Mobile");
                        });
                        ui.separator();
                        ui.label(egui::RichText::new("POST-PROCESADO & COLOR GRADING").size(10.5).color(egui::Color32::from_rgb(148, 163, 184)));
                        ui.horizontal(|ui| {
                            if ui.small_button("UE5 Cine").clicked() {
                                self.post_process = PostProcessSettings::cinematic_ue5();
                            }
                            if ui.small_button("Fantasia").clicked() {
                                self.post_process = PostProcessSettings::vibrant_fantasy();
                            }
                            if ui.small_button("Noir").clicked() {
                                self.post_process = PostProcessSettings::noir_moody();
                            }
                            if ui.small_button("Neon").clicked() {
                                self.post_process = PostProcessSettings::cyber_neon();
                            }
                        });
                        ui.add(egui::Slider::new(&mut self.post_process.exposure, 0.4..=2.2).text("Exposición"));
                        ui.add(egui::Slider::new(&mut self.post_process.bloom_intensity, 0.0..=1.8).text("Bloom"));
                        ui.add(egui::Slider::new(&mut self.post_process.ssao_strength, 0.0..=1.5).text("SSAO"));
                        ui.add(egui::Slider::new(&mut self.post_process.saturation, 0.0..=1.8).text("Saturación"));
                        ui.add(egui::Slider::new(&mut self.post_process.contrast, 0.7..=1.5).text("Contraste"));
                        ui.add(egui::Slider::new(&mut self.post_process.vignette, 0.0..=0.9).text("Viñeta"));
                        ui.add(egui::Slider::new(&mut self.post_process.chromatic_aberration, 0.0..=0.015).text("Aberración Crom."));
                        ui.add(egui::Slider::new(&mut self.post_process.fog_scale, 0.0..=2.5).text("Niebla"));
                    });
                });

                // Top-Right Floating Transform Bar: W / E / R / Sculpt / Foliage / Sims Snap
                let mut tr_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(tr_hud_rect)
                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
                );
                hud_frame.show(&mut tr_ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let snap_btn = egui::Button::new(egui::RichText::new("Snap").size(10.5).color(if self.sims_grid_snap {
                        egui::Color32::WHITE
                    } else {
                        egui::Color32::from_rgb(176, 190, 212)
                    }))
                    .fill(if self.sims_grid_snap {
                        egui::Color32::from_rgb(14, 116, 144)
                    } else {
                        egui::Color32::from_rgb(26, 32, 44)
                    });
                    if ui
                        .add(snap_btn)
                        .on_hover_text("Snap a cuadrícula Sims (Shift = snap temporal, Alt = libre, Q/E = rotar 45°)")
                        .clicked()
                    {
                        self.sims_grid_snap = !self.sims_grid_snap;
                    }

                    if self.world.mode == SceneMode::D2 {
                        let tile_btn = egui::Button::new(egui::RichText::new("Tilemap").size(10.5).color(egui::Color32::WHITE))
                            .fill(if self.tilemap_mode {
                                egui::Color32::from_rgb(14, 132, 196)
                            } else {
                                egui::Color32::from_rgb(26, 32, 44)
                            });
                        if ui.add(tile_btn).on_hover_text("Pintar/Borrar tiles 2D en cuadrícula 1x1").clicked() {
                            self.tilemap_mode = !self.tilemap_mode;
                            self.show_grid = self.tilemap_mode || self.show_grid;
                        }
                    } else {
                        let foliage_btn = egui::Button::new(egui::RichText::new("Follaje").size(10.5).color(egui::Color32::WHITE))
                            .fill(if self.foliage_mode {
                                egui::Color32::from_rgb(16, 145, 92)
                            } else {
                                egui::Color32::from_rgb(26, 32, 44)
                            });
                        if ui.add(foliage_btn).on_hover_text("Brocha de Follaje 3D (pinta árboles, rocas y cristales)").clicked() {
                            self.foliage_mode = !self.foliage_mode;
                            if self.foliage_mode {
                                self.sculpt_mode = false;
                            }
                        }

                        let sculpt_btn = egui::Button::new(egui::RichText::new("Terreno").size(10.5).color(egui::Color32::WHITE))
                            .fill(if self.sculpt_mode {
                                egui::Color32::from_rgb(180, 100, 22)
                            } else {
                                egui::Color32::from_rgb(26, 32, 44)
                            });
                        if ui.add(sculpt_btn).on_hover_text("Esculpir Terreno 3D").clicked() {
                            self.sculpt_mode = !self.sculpt_mode;
                            if self.sculpt_mode {
                                self.foliage_mode = false;
                            }
                        }
                    }

                    for (mode, lbl, tip) in [
                        (GizmoMode::Scale, "R", "Escalar (R)"),
                        (GizmoMode::Rotate, "E", "Rotar (E)"),
                        (GizmoMode::Translate, "W", "Mover (W)"),
                    ] {
                        let active = !self.sculpt_mode && !self.foliage_mode && self.session.gizmo_mode == mode;
                        let btn = egui::Button::new(egui::RichText::new(lbl).strong().size(10.5).color(if active {
                            egui::Color32::WHITE
                        } else {
                            egui::Color32::from_rgb(176, 190, 212)
                        }))
                        .fill(if active {
                            egui::Color32::from_rgb(14, 132, 196)
                        } else {
                            egui::Color32::from_rgb(26, 32, 44)
                        })
                        .min_size(egui::vec2(24.0, 20.0));
                        if ui.add(btn).on_hover_text(tip).clicked() {
                            self.sculpt_mode = false;
                            self.foliage_mode = false;
                            self.session.gizmo_mode = mode;
                        }
                    }
                });

                // Interactive 3D Orientation Compass Gizmo (Unity / Unreal / Blender Style)
                if self.world.mode == SceneMode::D3 && rect.width() > 320.0 && rect.height() > 200.0 {
                    let center = compass_rect.center();
                    let radius = compass_size * 0.45;
                    let painter = ui.painter();
                    painter.circle_filled(center, radius + 3.0, egui::Color32::from_rgba_unmultiplied(13, 17, 25, 195));
                    painter.circle_stroke(center, radius + 3.0, egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(44, 54, 74)));

                    let (cam_right, cam_up, cam_fwd) = self.camera.camera_basis();
                    let mut axes = [
                        (Vec3::X, "X", egui::Color32::from_rgb(239, 68, 68), CameraViewPreset::Side),
                        (Vec3::Y, "Y", egui::Color32::from_rgb(34, 197, 94), CameraViewPreset::Top),
                        (Vec3::Z, "Z", egui::Color32::from_rgb(59, 130, 246), CameraViewPreset::Front),
                    ];
                    axes.sort_by(|a, b| {
                        let da = a.0.dot(cam_fwd);
                        let db = b.0.dot(cam_fwd);
                        db.partial_cmp(&da).unwrap_or(std::cmp::Ordering::Equal)
                    });

                    let pointer_clicked = ui.input(|i| i.pointer.primary_clicked());
                    let pointer_pos = ui.input(|i| i.pointer.interact_pos());
                    let mut picked_preset: Option<CameraViewPreset> = None;

                    for (axis_vec, label, col, preset) in axes {
                        let sx = axis_vec.dot(cam_right);
                        let sy = -axis_vec.dot(cam_up);
                        let tip = center + egui::vec2(sx, sy) * (radius * 0.72);
                        painter.line_segment([center, tip], egui::Stroke::new(2.0_f32, col));
                        painter.circle_filled(tip, 8.0_f32, col);
                        painter.text(tip, egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(9.5), egui::Color32::WHITE);
                        if pointer_clicked {
                            if let Some(p) = pointer_pos {
                                if p.distance(tip) <= 10.0 {
                                    picked_preset = Some(preset);
                                }
                            }
                        }
                    }
                    if pointer_clicked && picked_preset.is_none() {
                        if let Some(p) = pointer_pos {
                            if p.distance(center) <= 8.0 {
                                picked_preset = Some(CameraViewPreset::Perspective);
                            }
                        }
                    }
                    if let Some(preset) = picked_preset {
                        self.active_camera_preset = preset;
                        self.camera.apply_view_preset(preset);
                        self.toast(format!("🎥 Vista: {}", preset.label()));
                    }
                }
            }

            // Subtle Bottom-Left Contextual Hint Pill (clean text, zero tofu boxes)
            let mode_label = if let Some(fd) = &self.free_drag {
                let (pos_str, rot_deg) = self
                    .world
                    .entity_by_uuid(fd.entity_uuid)
                    .and_then(|e| self.world.ecs.get::<&Transform3D>(e).ok().map(|t| {
                        let (yaw, _, _) = t.rotation.to_euler(EulerRot::YXZ);
                        (format!("{:.1}, {:.1}, {:.1}", t.position.x, t.position.y, t.position.z), yaw.to_degrees().round())
                    }))
                    .unwrap_or_else(|| ("0,0,0".into(), 0.0));
                let status = if fd.is_clear { "Libre" } else { "Superpuesto" };
                format!("Sims Drag ({pos_str}) | {rot_deg:.0}° | {status} | Q/E Rotar 45° | Shift Snap")
            } else if self.sculpt_mode {
                "ESCULPIENDO | Clic Izq: Esculpir | Clic Der+WASD: Volar".into()
            } else if self.foliage_mode {
                "FOLLAJE | Arrastra sobre el terreno para pintar props | Ctrl+Z deshace trazo".into()
            } else {
                match self.session.play_state {
                    EditorPlayState::Editing => {
                        let sel_count = self.session.all_selected().len();
                        if sel_count > 1 {
                            format!("{sel_count} entidades seleccionadas | Arrastra juntas | Ctrl+D Duplicar | Del Borrar")
                        } else {
                            "Arrastra objeto (Sims) | Vacio: Marquee | RMB+WASD: Volar | F: Enfocar | Ctrl+K: Comandos".into()
                        }
                    }
                    EditorPlayState::Playing => "JUGANDO | WASD Mover | Shift Correr | Espacio Saltar | F Atacar".into(),
                    EditorPlayState::Paused => "PAUSADO".into(),
                }
            };
            let hint_w = (mode_label.len() as f32 * 6.0 + 22.0).min(rect.width() - 24.0);
            let pill_rect = egui::Rect::from_min_size(
                egui::pos2(rect.min.x + 10.0, rect.max.y - 30.0),
                egui::vec2(hint_w, 22.0),
            );
            ui.painter().rect_filled(pill_rect, 5.0, egui::Color32::from_rgba_unmultiplied(12, 16, 24, 190));
            ui.painter().rect_stroke(pill_rect, 5.0, egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(46, 58, 82, 160)));
            ui.painter().text(
                pill_rect.left_center() + egui::vec2(8.0, 0.0),
                egui::Align2::LEFT_CENTER,
                mode_label,
                egui::FontId::proportional(11.0),
                egui::Color32::from_rgb(203, 213, 225),
            );

            // Widescreen Cinematic Sequencer Letterbox & Subtitle Overlay
            if self.cinematic_playing {
                let p = ui.painter_at(rect);
                let bar_h = (rect.height() * 0.105).clamp(32.0, 68.0);
                let top_bar = egui::Rect::from_min_max(
                    rect.min,
                    egui::pos2(rect.max.x, rect.min.y + bar_h),
                );
                let bot_bar = egui::Rect::from_min_max(
                    egui::pos2(rect.min.x, rect.max.y - bar_h),
                    rect.max,
                );
                p.rect_filled(top_bar, 0.0, egui::Color32::from_rgba_unmultiplied(4, 6, 10, 238));
                p.rect_filled(bot_bar, 0.0, egui::Color32::from_rgba_unmultiplied(4, 6, 10, 238));
                if let Some(sub) = &self.cinematic_subtitle {
                    p.text(
                        bot_bar.center(),
                        egui::Align2::CENTER_CENTER,
                        sub,
                        egui::FontId::proportional(15.5),
                        egui::Color32::from_rgb(248, 250, 252),
                    );
                }
                p.text(
                    egui::pos2(top_bar.max.x - 16.0, top_bar.center().y),
                    egui::Align2::RIGHT_CENTER,
                    "[ESPACIO] Saltar Cinemática",
                    egui::FontId::proportional(11.5),
                    egui::Color32::from_rgb(148, 163, 184),
                );
            }

            if self.session.play_state == EditorPlayState::Playing {
                // Live UI Canvas Overlay during Play Mode (responsive HUD + interactive touch controls!)
                if self.world.ui_canvas.enabled && !self.world.ui_canvas.widgets.is_empty() {
                    let ref_res = self.world.ui_canvas.reference_resolution;
                    let score = self.stdlib.score;
                    let collected = self.stdlib.collected_count;
                    let pointer_pos = ui.input(|i| i.pointer.interact_pos());
                    let pointer_down = ui.input(|i| i.pointer.primary_down());

                    for widget in &self.world.ui_canvas.widgets {
                        if !widget.visible {
                            continue;
                        }
                        let [wx, wy, ww, wh] = widget.resolve_rect(rect.width(), rect.height(), ref_res);
                        let wrect = egui::Rect::from_min_size(
                            rect.min + egui::vec2(wx, wy),
                            egui::vec2(ww, wh),
                        );
                        draw_ui_widget_visual(ui.painter(), wrect, widget, false, Some((score, collected)));

                        // Interactive click/touch injection for Buttons & TouchControls in Play Mode
                        if pointer_down {
                            if let Some(p) = pointer_pos {
                                if wrect.contains(p) {
                                    match &widget.kind {
                                        UiWidgetKind::TouchButton { action, .. }
                                        | UiWidgetKind::Button { action, .. } => {
                                            match action.as_str() {
                                                "jump" => self.input.set_source(InputSource::Key("Space".into()), true),
                                                "attack" => self.input.set_source(InputSource::Key("F".into()), true),
                                                "sprint" => self.input.set_source(InputSource::Key("Shift".into()), true),
                                                "interact" => self.input.set_source(InputSource::Key("E".into()), true),
                                                _ => {}
                                            }
                                        }
                                        UiWidgetKind::TouchJoystick { .. } => {
                                            let d = p - wrect.center();
                                            let dead = wrect.width() * 0.12;
                                            if d.x > dead {
                                                self.input.set_source(InputSource::Key("D".into()), true);
                                            } else if d.x < -dead {
                                                self.input.set_source(InputSource::Key("A".into()), true);
                                            }
                                            if d.y < -dead {
                                                self.input.set_source(InputSource::Key("W".into()), true);
                                            } else if d.y > dead {
                                                self.input.set_source(InputSource::Key("S".into()), true);
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                } else {
                    let score_rect = egui::Rect::from_min_size(egui::pos2(rect.max.x - 160.0, rect.min.y + 10.0), egui::vec2(150.0, 30.0));
                    ui.painter().rect_filled(score_rect, 8.0, egui::Color32::from_rgba_unmultiplied(16, 155, 98, 225));
                    ui.painter().text(
                        score_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("HP {:.0} | Pts {}", self.stdlib.player_hp, self.stdlib.score),
                        egui::FontId::proportional(13.5),
                        egui::Color32::WHITE,
                    );
                }

                // Floating 3D-Projected Damage / Score / Heal Popups ("Game Feel Juice")
                for pop in &self.stdlib.floating_popups {
                    if let Some((nx, ny)) = self.camera.world_to_screen_norm(pop.world_pos, self.world.mode) {
                        if (0.0..=1.0).contains(&nx) && (0.0..=1.0).contains(&ny) {
                            let sx = rect.min.x + nx * rect.width();
                            let sy = rect.min.y + ny * rect.height();
                            let alpha = ((pop.lifetime / pop.max_lifetime.max(0.01)).clamp(0.0, 1.0) * 255.0) as u8;
                            ui.painter().text(
                                egui::pos2(sx + 1.0, sy + 1.0),
                                egui::Align2::CENTER_CENTER,
                                &pop.text,
                                egui::FontId::proportional(15.0),
                                egui::Color32::from_rgba_unmultiplied(0, 0, 0, alpha),
                            );
                            ui.painter().text(
                                egui::pos2(sx, sy),
                                egui::Align2::CENTER_CENTER,
                                &pop.text,
                                egui::FontId::proportional(15.0),
                                egui::Color32::from_rgba_unmultiplied(pop.color[0], pop.color[1], pop.color[2], alpha),
                            );
                        }
                    }
                }

                // Tactical Mini-Map Radar (top-right during 3D/2D Play Mode)
                {
                    let radar_r = 52.0_f32;
                    let radar_center = egui::pos2(rect.max.x - radar_r - 16.0, rect.min.y + radar_r + 48.0);
                    ui.painter().circle_filled(
                        radar_center,
                        radar_r,
                        egui::Color32::from_rgba_unmultiplied(10, 15, 26, 206),
                    );
                    ui.painter().circle_stroke(
                        radar_center,
                        radar_r,
                        egui::Stroke::new(1.5_f32, egui::Color32::from_rgba_unmultiplied(56, 189, 248, 165)),
                    );
                    ui.painter().circle_stroke(
                        radar_center,
                        radar_r * 0.5,
                        egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(100, 116, 139, 90)),
                    );
                    ui.painter().text(
                        radar_center - egui::vec2(0.0, radar_r - 8.0),
                        egui::Align2::CENTER_CENTER,
                        "N",
                        egui::FontId::proportional(9.0),
                        egui::Color32::from_rgb(148, 163, 184),
                    );

                    let player_origin = self
                        .world
                        .ecs
                        .query::<(&Tag, &Transform3D)>()
                        .iter()
                        .find(|(_, (t, _))| t.0 == "Player")
                        .map(|(_, (_, tr))| tr.position)
                        .unwrap_or(Vec3::ZERO);
                    let radar_range = 24.0_f32;
                    for (_e, (t, tag_opt, scripts)) in self
                        .world
                        .ecs
                        .query::<(&Transform3D, Option<&Tag>, &ScriptList)>()
                        .iter()
                    {
                        let tag = tag_opt.map(|x| x.0.as_str()).unwrap_or("");
                        let is_boss = scripts.0.iter().any(|s| s.script_uri == "luro.ai.boss_guardian");
                        let is_portal = scripts.0.iter().any(|s| s.script_uri == "luro.gameplay.portal");
                        let dot_info: Option<(egui::Color32, f32)> = if is_boss {
                            Some((egui::Color32::from_rgb(250, 204, 21), 4.6))
                        } else if is_portal {
                            Some((egui::Color32::from_rgb(192, 132, 252), 4.0))
                        } else {
                            match tag {
                                "Enemy" => Some((egui::Color32::from_rgb(248, 113, 113), 3.4)),
                                "Collectible" => Some((egui::Color32::from_rgb(56, 189, 248), 2.6)),
                                "Npc" => Some((egui::Color32::from_rgb(52, 211, 153), 3.5)),
                                _ => None,
                            }
                        };
                        if let Some((col, radius)) = dot_info {
                            let dx = (t.position.x - player_origin.x) / radar_range;
                            let dz = if self.world.mode == SceneMode::D3 {
                                (t.position.z - player_origin.z) / radar_range
                            } else {
                                -(t.position.y - player_origin.y) / radar_range
                            };
                            let mut v = egui::vec2(dx, dz);
                            let len = v.length();
                            if len > 0.92 {
                                v = v / len * 0.92;
                            }
                            ui.painter().circle_filled(radar_center + v * (radar_r - 5.0), radius, col);
                        }
                    }
                    ui.painter().circle_filled(radar_center, 3.8, egui::Color32::WHITE);
                }

                // Boss Health Bar (top-center when fighting a Behavior Tree Boss Guardian)
                if let Some((boss_name, b_hp, b_max, phase)) = &self.stdlib.active_boss_hud {
                    let bw = 340.0_f32.min(rect.width() * 0.52);
                    let boss_rect = egui::Rect::from_center_size(
                        egui::pos2(rect.center().x, rect.min.y + 52.0),
                        egui::vec2(bw, 34.0),
                    );
                    ui.painter().rect_filled(boss_rect, 6.0, egui::Color32::from_rgba_unmultiplied(15, 18, 28, 224));
                    let frac = (*b_hp / b_max.max(1.0)).clamp(0.0, 1.0);
                    let fill_rect = egui::Rect::from_min_size(
                        boss_rect.min + egui::vec2(3.0, 18.0),
                        egui::vec2((boss_rect.width() - 6.0) * frac, 12.0),
                    );
                    let bar_col = if frac < 0.5 {
                        egui::Color32::from_rgb(239, 68, 68)
                    } else {
                        egui::Color32::from_rgb(217, 119, 6)
                    };
                    ui.painter().rect_filled(fill_rect, 4.0, bar_col);
                    ui.painter().text(
                        boss_rect.min + egui::vec2(8.0, 9.0),
                        egui::Align2::LEFT_CENTER,
                        format!("{}  [{}]", boss_name, phase.label()),
                        egui::FontId::proportional(11.0),
                        egui::Color32::from_rgb(254, 226, 226),
                    );
                    ui.painter().text(
                        egui::pos2(boss_rect.max.x - 8.0, boss_rect.min.y + 9.0),
                        egui::Align2::RIGHT_CENTER,
                        format!("{:.0}/{:.0}", b_hp, b_max),
                        egui::FontId::proportional(10.5),
                        egui::Color32::from_rgb(226, 232, 240),
                    );
                }

                // Live Quest Tracker & Inventory Bar (top-left below Play pill)
                if !self.stdlib.quests.is_empty() {
                    let potions = *self.stdlib.inventory.get("HealthPotion").unwrap_or(&0);
                    let crystals = *self.stdlib.inventory.get("EnergyCrystal").unwrap_or(&0);
                    let q_h = 34.0 + (self.stdlib.quests.len() as f32) * 18.0;
                    let q_rect = egui::Rect::from_min_size(
                        egui::pos2(rect.min.x + 12.0, rect.min.y + 44.0),
                        egui::vec2(236.0, q_h),
                    );
                    ui.painter().rect_filled(q_rect, 6.0, egui::Color32::from_rgba_unmultiplied(12, 16, 26, 200));
                    ui.painter().rect_stroke(q_rect, 6.0, egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(71, 85, 105, 140)));
                    ui.painter().text(
                        q_rect.min + egui::vec2(10.0, 12.0),
                        egui::Align2::LEFT_CENTER,
                        format!("MISIONES  |  [Q] Pociones: {potions}  |  Cristales: {crystals}"),
                        egui::FontId::proportional(10.0),
                        egui::Color32::from_rgb(125, 211, 252),
                    );
                    for (idx, q) in self.stdlib.quests.iter().enumerate() {
                        let y = q_rect.min.y + 28.0 + (idx as f32) * 18.0;
                        let mark = if q.is_complete() { "[OK]" } else { "[  ]" };
                        let col = if q.is_complete() {
                            egui::Color32::from_rgb(52, 211, 153)
                        } else {
                            egui::Color32::from_rgb(226, 232, 240)
                        };
                        ui.painter().text(
                            egui::pos2(q_rect.min.x + 10.0, y),
                            egui::Align2::LEFT_CENTER,
                            format!("{mark} {} ({}/{})", q.title, q.current, q.target),
                            egui::FontId::proportional(10.5),
                            col,
                        );
                    }
                }

                // NPC Interaction Hint & Interactive Dialogue + Item Shop Box (bottom-center)
                let mut clicked_choice: Option<usize> = None;
                if let Some(dlg) = &self.stdlib.active_dialogue {
                    let has_choices = !dlg.choices.is_empty();
                    let box_h = if has_choices { 104.0 } else { 68.0 };
                    let dw = 540.0_f32.min(rect.width() - 28.0);
                    let d_rect = egui::Rect::from_center_size(
                        egui::pos2(rect.center().x, rect.max.y - box_h * 0.5 - 16.0),
                        egui::vec2(dw, box_h),
                    );
                    ui.painter().rect_filled(d_rect, 8.0, egui::Color32::from_rgba_unmultiplied(15, 23, 42, 238));
                    ui.painter().rect_stroke(d_rect, 8.0, egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(56, 189, 248)));
                    ui.painter().text(
                        d_rect.min + egui::vec2(12.0, 14.0),
                        egui::Align2::LEFT_CENTER,
                        format!("{}  |  Tus puntos: {}  |  Daño Espada: {:.0}", dlg.speaker, self.stdlib.score, self.stdlib.player_melee_damage),
                        egui::FontId::proportional(11.5),
                        egui::Color32::from_rgb(56, 189, 248),
                    );
                    ui.painter().text(
                        d_rect.min + egui::vec2(12.0, 36.0),
                        egui::Align2::LEFT_CENTER,
                        &dlg.text,
                        egui::FontId::proportional(11.0),
                        egui::Color32::from_rgb(241, 245, 249),
                    );
                    if has_choices {
                        let ptr = ui.input(|i| i.pointer.interact_pos());
                        let just_clicked = ui.input(|i| i.pointer.primary_clicked());
                        let btn_w = (dw - 36.0) / dlg.choices.len().max(1) as f32;
                        for (c_idx, ch) in dlg.choices.iter().enumerate() {
                            let c_rect = egui::Rect::from_min_size(
                                egui::pos2(d_rect.min.x + 12.0 + c_idx as f32 * (btn_w + 6.0), d_rect.max.y - 38.0),
                                egui::vec2(btn_w, 28.0),
                            );
                            let can_afford = self.stdlib.score >= ch.cost_score;
                            let hovered = ptr.map(|p| c_rect.contains(p)).unwrap_or(false);
                            let fill = if !can_afford {
                                egui::Color32::from_rgba_unmultiplied(51, 65, 85, 180)
                            } else if hovered {
                                egui::Color32::from_rgb(14, 116, 144)
                            } else {
                                egui::Color32::from_rgb(30, 58, 95)
                            };
                            ui.painter().rect_filled(c_rect, 5.0, fill);
                            ui.painter().text(
                                c_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                &ch.label,
                                egui::FontId::proportional(10.0),
                                if can_afford { egui::Color32::WHITE } else { egui::Color32::from_rgb(148, 163, 184) },
                            );
                            if hovered && just_clicked {
                                clicked_choice = Some(c_idx);
                            }
                        }
                    }
                } else if let Some(hint) = &self.stdlib.nearby_npc_prompt {
                    let h_rect = egui::Rect::from_center_size(
                        egui::pos2(rect.center().x, rect.max.y - 40.0),
                        egui::vec2(300.0, 28.0),
                    );
                    ui.painter().rect_filled(h_rect, 6.0, egui::Color32::from_rgba_unmultiplied(15, 23, 42, 220));
                    ui.painter().text(
                        h_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        hint,
                        egui::FontId::proportional(11.5),
                        egui::Color32::from_rgb(253, 224, 71),
                    );
                }
                if let Some(c_idx) = clicked_choice {
                    let p_pos = self
                        .world
                        .ecs
                        .query::<(&Tag, &Transform3D)>()
                        .iter()
                        .find(|(_, (t, _))| t.0 == "Player")
                        .map(|(_, (_, tr))| tr.position);
                    self.stdlib.select_dialogue_choice(c_idx, p_pos);
                }

                // Victory / Defeated Game Loop Banner
                if self.stdlib.game_status != GamePlayStatus::Playing {
                    let (banner_bg, title_txt, sub_txt) = match self.stdlib.game_status {
                        GamePlayStatus::Victory => (
                            egui::Color32::from_rgba_unmultiplied(16, 140, 92, 232),
                            "NIVEL COMPLETADO!",
                            format!("Score: {}  |  Enemigos KO: {}", self.stdlib.score, self.stdlib.enemies_defeated),
                        ),
                        GamePlayStatus::Defeated => (
                            egui::Color32::from_rgba_unmultiplied(185, 38, 48, 232),
                            "DERROTADO",
                            "Presiona E o Espacio para reaparecer con vida completa".into(),
                        ),
                        GamePlayStatus::Playing => unreachable!(),
                    };
                    let b_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(380.0, 84.0));
                    ui.painter().rect_filled(b_rect, 10.0, banner_bg);
                    ui.painter().rect_stroke(
                        b_rect,
                        10.0,
                        egui::Stroke::new(1.5_f32, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 160)),
                    );
                    ui.painter().text(
                        b_rect.center() - egui::vec2(0.0, 14.0),
                        egui::Align2::CENTER_CENTER,
                        title_txt,
                        egui::FontId::proportional(20.0),
                        egui::Color32::WHITE,
                    );
                    ui.painter().text(
                        b_rect.center() + egui::vec2(0.0, 16.0),
                        egui::Align2::CENTER_CENTER,
                        sub_txt,
                        egui::FontId::proportional(13.0),
                        egui::Color32::from_rgb(241, 245, 249),
                    );
                }
            }

            if self.session.play_state == EditorPlayState::Paused {
                ui.painter().rect_filled(rect, 0.0, egui::Color32::from_rgba_unmultiplied(8, 12, 22, 165));
                let p_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(290.0, 175.0));
                ui.painter().rect_filled(p_rect, 10.0, egui::Color32::from_rgba_unmultiplied(15, 23, 42, 245));
                ui.painter().rect_stroke(p_rect, 10.0, egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(56, 189, 248)));
                ui.painter().text(
                    p_rect.min + egui::vec2(p_rect.width() * 0.5, 28.0),
                    egui::Align2::CENTER_CENTER,
                    "JUEGO PAUSADO",
                    egui::FontId::proportional(18.0),
                    egui::Color32::WHITE,
                );
                let mut pause_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(p_rect.shrink2(egui::vec2(24.0, 52.0)))
                        .layout(egui::Layout::top_down_justified(egui::Align::Center)),
                );
                if pause_ui.button("Continuar (ESC)").clicked() {
                    self.session.play_state = EditorPlayState::Playing;
                }
                pause_ui.add_space(6.0);
                if pause_ui.button("Detener y Volver al Editor").clicked() {
                    if let Some(restored) = self.session.stop_play_mode() {
                        self.world = restored;
                        self.physics.reset(self.world.mode);
                        self.stdlib.reset();
                        self.scripts.reset_runtime_state();
                        self.audio.stop_music();
                        self.anim_clip_idx = 0;
                        self.toast("Escena restaurada");
                    }
                }
            }

            // Drag & Drop target on Viewport (from Content Browser Prefabs / GLB / Assets!)
            if self.dragging_asset.is_some() {
                if let Some(pointer) = ui.input(|i| i.pointer.hover_pos()) {
                    if rect.contains(pointer) {
                        ui.painter().rect_stroke(
                            rect.shrink(2.0),
                            4.0,
                            egui::Stroke::new(2.5_f32, egui::Color32::from_rgb(56, 189, 248)),
                        );
                        if ui.input(|i| i.pointer.any_released()) {
                            if let Some(payload) = self.dragging_asset.take() {
                                let nx = (pointer.x - rect.min.x) / rect.width().max(1.0);
                                let ny = (pointer.y - rect.min.y) / rect.height().max(1.0);
                                let (origin, dir) = self.camera.screen_to_ray(nx, ny, self.world.mode);
                                let hit = if dir.y.abs() > 1e-4 {
                                    let t = (-origin.y / dir.y).clamp(0.5, 60.0);
                                    let p = origin + dir * t;
                                    Vec3::new(p.x.clamp(-21.0, 21.0), 0.0, p.z.clamp(-21.0, 21.0))
                                } else {
                                    Vec3::new(self.camera.target.x, 0.0, self.camera.target.z)
                                };
                                self.drop_asset_at(payload, hit);
                            }
                        }
                    }
                }
            }

            if let Some((msg, at)) = &self.toast_msg {
                if at.elapsed().as_secs_f32() < 3.5 {
                    let toast_rect = egui::Rect::from_center_size(egui::pos2(rect.center().x, rect.max.y - 24.0), egui::vec2(410.0, 26.0));
                    ui.painter().rect_filled(toast_rect, 13.0, egui::Color32::from_rgba_unmultiplied(14, 116, 144, 232));
                    ui.painter().text(toast_rect.center(), egui::Align2::CENTER_CENTER, msg, egui::FontId::proportional(12.0), egui::Color32::WHITE);
                }
            }

            // Live AI Real-Time Building Banner inside the 3D Viewport!
            if let Some(live) = &self.live_ai {
                let total = live.steps.len().max(1);
                let done = live.next_index.min(total);
                let progress = done as f32 / total as f32;
                let current_text = if live.finished {
                    format!("✅ IA terminó ({done}/{total} pasos) — Acepta o Revierte en el Copiloto")
                } else {
                    format!("⚡ IA construyendo en vivo ({done}/{total}): {}", live.steps[done].label)
                };
                let banner = egui::Rect::from_center_size(egui::pos2(rect.center().x, rect.min.y + 52.0), egui::vec2(470.0, 34.0));
                ui.painter().rect_filled(banner, 8.0, egui::Color32::from_rgba_unmultiplied(16, 26, 44, 235));
                ui.painter().rect_stroke(banner, 8.0, egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(56, 189, 248)));
                let bar_bg = egui::Rect::from_min_max(egui::pos2(banner.min.x + 8.0, banner.max.y - 6.0), egui::pos2(banner.max.x - 8.0, banner.max.y - 2.0));
                let bar_fill = egui::Rect::from_min_max(bar_bg.min, egui::pos2(bar_bg.min.x + bar_bg.width() * progress, bar_bg.max.y));
                ui.painter().rect_filled(bar_bg, 2.0, egui::Color32::from_rgb(35, 45, 65));
                ui.painter().rect_filled(bar_fill, 2.0, egui::Color32::from_rgb(52, 211, 153));
                ui.painter().text(
                    egui::pos2(banner.center().x, banner.min.y + 13.0),
                    egui::Align2::CENTER_CENTER,
                    current_text,
                    egui::FontId::proportional(11.5),
                    egui::Color32::WHITE,
                );
            }

            if self.mobile_touch_preview {
                let pad_center = egui::pos2(rect.min.x + 80.0, rect.max.y - 80.0);
                ui.painter().circle_stroke(pad_center, 48.0_f32, egui::Stroke::new(2.0_f32, egui::Color32::from_white_alpha(150)));
                ui.painter().circle_filled(pad_center, 18.0_f32, egui::Color32::from_white_alpha(115));
                let jump_center = egui::pos2(rect.max.x - 80.0, rect.max.y - 80.0);
                ui.painter().circle_filled(jump_center, 32.0_f32, egui::Color32::from_rgba_unmultiplied(16, 185, 129, 175));
                ui.painter().text(jump_center, egui::Align2::CENTER_CENTER, "JUMP", egui::FontId::proportional(12.5), egui::Color32::WHITE);
            }
        }
    }

    fn is_ground_or_terrain(&self, uuid: uuid::Uuid) -> bool {
        let Some(e) = self.world.entity_by_uuid(uuid) else { return false };
        if let Ok(m) = self.world.ecs.get::<&MeshComponent>(e) {
            if m.mesh_uri == "procedural://terrain" || m.mesh_uri == "builtin://plane" {
                return true;
            }
        }
        if let Ok(n) = self.world.ecs.get::<&Name>(e) {
            let l = n.0.to_lowercase();
            if l.contains("terrain") || l == "ground" || l == "ground2d" {
                return true;
            }
        }
        false
    }

    fn estimate_entity_footprint(&self, uuid: uuid::Uuid) -> f32 {
        let Some(e) = self.world.entity_by_uuid(uuid) else { return 0.9 };
        if let Ok(col) = self.world.ecs.get::<&ColliderShape>(e) {
            return match *col {
                ColliderShape::Box { half_extents } => half_extents[0].max(half_extents[2]).clamp(0.6, 4.5),
                ColliderShape::Sphere { radius } => radius.clamp(0.6, 4.5),
                ColliderShape::Capsule { radius, .. } => (radius * 1.4).clamp(0.6, 4.5),
            };
        }
        if let Ok(t) = self.world.ecs.get::<&Transform3D>(e) {
            let s = t.scale.x.abs().max(t.scale.z.abs());
            return (s * 0.85).clamp(0.7, 4.0);
        }
        0.9
    }

    fn check_placement_clear(&self, moving_uuid: uuid::Uuid, candidate_pos: Vec3, radius: f32) -> bool {
        for (entity, (stable, t)) in self.world.ecs.query::<(&luro_core::StableId, &Transform3D)>().iter() {
            if stable.0 == moving_uuid || self.is_ground_or_terrain(stable.0) {
                continue;
            }
            if let Ok(m) = self.world.ecs.get::<&MeshComponent>(entity) {
                if m.mesh_uri == "builtin://water" {
                    continue;
                }
            }
            let other_r = self.estimate_entity_footprint(stable.0);
            let dx = candidate_pos.x - t.position.x;
            let dz = candidate_pos.z - t.position.z;
            let min_dist = (radius + other_r) * 0.72;
            if dx * dx + dz * dz < min_dist * min_dist {
                return false;
            }
        }
        true
    }

    fn reparent_entity(&mut self, child_uuid: uuid::Uuid, new_parent: Option<uuid::Uuid>) {
        if new_parent == Some(child_uuid) {
            return;
        }
        // Prevent cycles: walk ancestors of `new_parent`
        if let Some(mut cur) = new_parent {
            for _ in 0..64 {
                if cur == child_uuid {
                    self.toast("⚠ No se puede asignar un hijo como padre de sí mismo");
                    return;
                }
                let next = self
                    .world
                    .entity_by_uuid(cur)
                    .and_then(|e| self.world.ecs.get::<&Hierarchy>(e).ok().and_then(|h| h.parent));
                if let Some(p) = next {
                    cur = p;
                } else {
                    break;
                }
            }
        }

        let before = self.world.to_scene_document();
        if let Some(e) = self.world.entity_by_uuid(child_uuid) {
            if let Ok(mut h) = self.world.ecs.get::<&mut Hierarchy>(e) {
                h.parent = new_parent;
            }
        }
        self.world.propagate_transforms();
        let after = self.world.to_scene_document();
        self.session.undo_stack.push(EditorCommand::SceneSnapshot {
            label: "Reparent Entity".into(),
            before,
            after,
        });
        if let Some(pid) = new_parent {
            self.collapsed_entities.remove(&pid);
            self.toast("🌲 Entidad anidada como hija (Ctrl+Z disponible)");
        } else {
            self.toast("🔼 Entidad movida a la raíz");
        }
    }

    fn draw_hierarchy_subtree(
        &mut self,
        ui: &mut egui::Ui,
        uuid: uuid::Uuid,
        depth: usize,
        names: &HashMap<uuid::Uuid, String>,
        children_map: &HashMap<uuid::Uuid, Vec<uuid::Uuid>>,
        pending_reparent: &mut Option<(uuid::Uuid, Option<uuid::Uuid>)>,
    ) {
        let Some(name) = names.get(&uuid) else { return };
        let kids = children_map.get(&uuid).map(|v| v.as_slice()).unwrap_or(&[]);
        let has_kids = !kids.is_empty();
        let is_collapsed = self.collapsed_entities.contains(&uuid);
        let badge_col = entity_badge_color(name);
        let selected = self.session.is_selected(uuid);

        let row_resp = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if depth > 0 {
                    ui.add_space((depth as f32) * 14.0);
                }
                if has_kids {
                    let arrow = if is_collapsed { ">" } else { "v" };
                    if ui.small_button(arrow).clicked() {
                        if is_collapsed {
                            self.collapsed_entities.remove(&uuid);
                        } else {
                            self.collapsed_entities.insert(uuid);
                        }
                    }
                } else {
                    ui.add_space(16.0);
                }

                // Crisp UE5/Unity style colored vector dot indicator (zero missing glyphs!)
                let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 14.0), egui::Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.5_f32, badge_col);

                let label = if has_kids && is_collapsed {
                    format!("{name} ({})", kids.len())
                } else {
                    name.clone()
                };
                let resp = ui.add(
                    egui::Button::new(label)
                        .selected(selected)
                        .frame(selected)
                        .sense(egui::Sense::click_and_drag()),
                );
                if resp.clicked() {
                    if ui.input(|i| i.modifiers.shift) {
                        self.session.toggle_select(uuid);
                    } else {
                        self.session.select_single(Some(uuid));
                    }
                }
                if resp.drag_started() {
                    self.dragging_hierarchy_entity = Some(uuid);
                }
                resp.context_menu(|ui| {
                    self.session.select_single(Some(uuid));
                    if ui.button("Enfocar Cámara (F)").clicked() {
                        self.focus_selected_entity();
                        ui.close_menu();
                    }
                    if ui.button("Duplicar (Ctrl+D)").clicked() {
                        self.duplicate_selected();
                        ui.close_menu();
                    }
                    if ui.button("Guardar como Prefab (.lprefab)").clicked() {
                        self.save_selected_as_prefab();
                        ui.close_menu();
                    }
                    if ui.button("Mover a Raíz").clicked() {
                        *pending_reparent = Some((uuid, None));
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Eliminar (Del)").clicked() {
                        self.delete_selected_entities();
                        ui.close_menu();
                    }
                });
                resp
            })
            .inner;

        // Drop target for reparenting inside Hierarchy
        if let Some(dragged) = self.dragging_hierarchy_entity {
            if dragged != uuid {
                if let Some(ptr) = ui.input(|i| i.pointer.hover_pos()) {
                    if row_resp.rect.contains(ptr) {
                        ui.painter().rect_stroke(
                            row_resp.rect,
                            3.0,
                            egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(56, 189, 248)),
                        );
                        if ui.input(|i| i.pointer.any_released()) {
                            *pending_reparent = Some((dragged, Some(uuid)));
                        }
                    }
                }
            }
        }

        if has_kids && !is_collapsed {
            for &kid in kids {
                self.draw_hierarchy_subtree(ui, kid, depth + 1, names, children_map, pending_reparent);
            }
        }
    }

    fn ui_hierarchy(&mut self, ui: &mut egui::Ui) {
        let panel_rect = ui.available_rect_before_wrap();
        if self.dragging_asset.is_some() {
            if let Some(pointer) = ui.input(|i| i.pointer.hover_pos()) {
                if panel_rect.contains(pointer) {
                    ui.painter().rect_stroke(
                        panel_rect.shrink(1.0),
                        4.0,
                        egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(52, 211, 153)),
                    );
                    if ui.input(|i| i.pointer.any_released()) {
                        if let Some(payload) = self.dragging_asset.take() {
                            let pos = Vec3::new(self.camera.target.x, 0.0, self.camera.target.z);
                            self.drop_asset_at(payload, pos);
                        }
                    }
                }
            }
        }

        ui.horizontal(|ui| {
            ui.menu_button("+ Crear", |ui| {
                if ui.button("Entidad Vacía").clicked() {
                    let before = self.world.to_scene_document();
                    let bp = EntityBlueprint::new(format!("Entity_{}", self.world.entity_count() + 1));
                    self.world.spawn_blueprint(&bp);
                    self.world.propagate_transforms();
                    let after = self.world.to_scene_document();
                    self.session.select_single(Some(bp.uuid));
                    self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                        label: "Create Empty Entity".into(),
                        before,
                        after,
                    });
                    ui.close_menu();
                }
                ui.separator();
                for &(lbl, name, uri, y, dyn_rb, tag) in &[
                    ("Cubo 3D", "Cube", "builtin://cube", 0.5, false, None),
                    ("Esfera 3D", "Sphere", "builtin://sphere", 0.5, false, None),
                    ("Luz Puntual", "PointLight", "point_light", 2.8, false, None),
                    ("Casa", "Cottage", "builtin://house", 0.0, false, None),
                    ("Torre", "WatchTower", "builtin://tower", 0.0, false, None),
                    ("Árbol Pino", "PineTree", "builtin://pine_tree", 0.0, false, None),
                    ("Cristal", "Crystal", "builtin://crystal", 0.45, false, Some("Collectible")),
                    ("Centinela", "Sentinel", "builtin://sentinel", 1.25, false, Some("Enemy")),
                ] {
                    if ui.button(lbl).clicked() {
                        let col = if uri == "point_light" {
                            [1.0, 0.80, 0.35, 1.0]
                        } else {
                            [1.0, 1.0, 1.0, 1.0]
                        };
                        self.spawn_asset(name, uri, col, y, dyn_rb, tag);
                        ui.close_menu();
                    }
                }
                ui.separator();
                let mut special_prefab: Option<u8> = None;
                if ui.button("Hoguera (Fuego GPU + Luz)").clicked() {
                    special_prefab = Some(1);
                    ui.close_menu();
                }
                if ui.button("Jefe Guardián (Behavior Tree)").clicked() {
                    special_prefab = Some(2);
                    ui.close_menu();
                }
                if ui.button("NPC Tienda / Diálogo [E]").clicked() {
                    special_prefab = Some(3);
                    ui.close_menu();
                }
                if ui.button("Portal de Nivel [E]").clicked() {
                    special_prefab = Some(4);
                    ui.close_menu();
                }
                if ui.button("Checkpoint Respawn").clicked() {
                    special_prefab = Some(5);
                    ui.close_menu();
                }
                if ui.button("Trampolín / Jump Pad").clicked() {
                    special_prefab = Some(6);
                    ui.close_menu();
                }
                if ui.button("Plataforma Móvil 3D").clicked() {
                    special_prefab = Some(7);
                    ui.close_menu();
                }
                if ui.button("Foco Direccional (Spot Light)").clicked() {
                    special_prefab = Some(8);
                    ui.close_menu();
                }
                if let Some(kind) = special_prefab {
                    let before = self.world.to_scene_document();
                    let p = self.camera.target;
                    let gy = if self.world.mode == SceneMode::D3 { self.terrain.sample_height(p.x, p.z) } else { 0.0 };
                    let bp = match kind {
                        1 => {
                            let mut e = EntityBlueprint::new(format!("Campfire_{}", self.world.entity_count() + 1));
                            e.transform = Transform3D::from_xyz(p.x, gy + 0.3, p.z);
                            e.transform.scale = Vec3::splat(0.5);
                            e.mesh = Some(MeshComponent::primitive("builtin://rock", [0.36, 0.32, 0.30, 1.0]));
                            e.light = Some(LightComponent { kind: LightKind::Point, color: [1.0, 0.56, 0.18], intensity: 3.5, shadows: false });
                            e.particle_emitter = Some(ParticleEmitterComponent::fire());
                            e
                        }
                        2 => {
                            let mut e = EntityBlueprint::new(format!("TitanBoss_{}", self.world.entity_count() + 1));
                            e.tag = Some("Enemy".into());
                            e.transform = Transform3D::from_xyz(p.x, gy + 1.55, p.z);
                            e.transform.scale = Vec3::splat(1.75);
                            e.mesh = Some(MeshComponent {
                                mesh_uri: "builtin://sentinel".into(),
                                material_uri: Some("tex://metal".into()),
                                base_color: [1.0, 0.30, 0.22, 1.0],
                                metallic: 0.78,
                                roughness: 0.24,
                                cast_shadows: true,
                            });
                            e.particle_emitter = Some(ParticleEmitterComponent::sparks());
                            e.scripts.push(ScriptAttachment {
                                script_uri: "luro.ai.boss_guardian".into(),
                                params: BTreeMap::from([("max_hp".into(), "180".into())]),
                            });
                            e
                        }
                        3 => {
                            let mut e = EntityBlueprint::new(format!("MerchantNpc_{}", self.world.entity_count() + 1));
                            e.tag = Some("Npc".into());
                            e.transform = Transform3D::from_xyz(p.x, gy + 0.75, p.z);
                            e.mesh = Some(MeshComponent::primitive("builtin://hero", [0.82, 0.94, 1.0, 1.0]));
                            e.scripts.push(ScriptAttachment {
                                script_uri: "luro.npc.dialogue".into(),
                                params: BTreeMap::from([("dialogue".into(), "Bienvenido a la tienda! Mejora tu espada o compra pociones.".into())]),
                            });
                            e
                        }
                        4 => {
                            let mut e = EntityBlueprint::new(format!("LevelPortal_{}", self.world.entity_count() + 1));
                            e.transform = Transform3D::from_xyz(p.x, gy, p.z);
                            e.transform.scale = Vec3::splat(1.2);
                            e.mesh = Some(MeshComponent::primitive("builtin://ruin_arch", [1.0, 1.0, 1.0, 1.0]));
                            e.particle_emitter = Some(ParticleEmitterComponent::magic());
                            e.scripts.push(ScriptAttachment {
                                script_uri: "luro.gameplay.portal".into(),
                                params: BTreeMap::from([
                                    ("target_scene".into(), "template://fps".into()),
                                    ("label".into(), "Arena Neon 3D".into()),
                                ]),
                            });
                            e
                        }
                        5 => {
                            let mut e = EntityBlueprint::new(format!("Checkpoint_{}", self.world.entity_count() + 1));
                            e.transform = Transform3D::from_xyz(p.x, gy + 0.35, p.z);
                            e.mesh = Some(MeshComponent::primitive("builtin://crystal", [0.22, 0.88, 1.0, 1.0]));
                            e.light = Some(LightComponent { kind: LightKind::Point, color: [0.22, 0.88, 1.0], intensity: 2.6, shadows: false });
                            e.particle_emitter = Some(ParticleEmitterComponent::magic());
                            e.scripts.push(ScriptAttachment {
                                script_uri: "luro.gameplay.checkpoint".into(),
                                params: BTreeMap::new(),
                            });
                            e
                        }
                        6 => {
                            let mut e = EntityBlueprint::new(format!("JumpPad_{}", self.world.entity_count() + 1));
                            e.transform = Transform3D::from_xyz(p.x, gy + 0.12, p.z);
                            e.transform.scale = Vec3::new(1.6, 0.22, 1.6);
                            e.mesh = Some(MeshComponent::primitive("builtin://cube", [0.16, 0.96, 0.62, 1.0]));
                            e.light = Some(LightComponent { kind: LightKind::Point, color: [0.16, 0.96, 0.62], intensity: 2.8, shadows: false });
                            e.scripts.push(ScriptAttachment {
                                script_uri: "luro.gameplay.jump_pad".into(),
                                params: BTreeMap::from([("launch_force".into(), "19.0".into())]),
                            });
                            e
                        }
                        7 => {
                            let mut e = EntityBlueprint::new(format!("MovingPlatform_{}", self.world.entity_count() + 1));
                            e.transform = Transform3D::from_xyz(p.x, gy + 1.1, p.z);
                            e.transform.scale = Vec3::new(3.0, 0.35, 3.0);
                            e.mesh = Some(MeshComponent::primitive("builtin://cube", [0.35, 0.72, 0.96, 1.0]));
                            e.rigid_body = Some(RigidBodyKind::Static);
                            e.collider = Some(ColliderShape::Box { half_extents: [1.5, 0.18, 1.5] });
                            e.scripts.push(ScriptAttachment {
                                script_uri: "luro.gameplay.moving_platform".into(),
                                params: BTreeMap::from([
                                    ("axis".into(), "x".into()),
                                    ("distance".into(), "3.5".into()),
                                    ("speed".into(), "1.6".into()),
                                ]),
                            });
                            e
                        }
                        _ => {
                            let mut e = EntityBlueprint::new(format!("SpotLight_{}", self.world.entity_count() + 1));
                            e.transform = Transform3D::from_xyz(p.x, gy + 5.5, p.z + 2.5);
                            e.transform.rotation = glam::Quat::from_euler(glam::EulerRot::YXZ, 0.0, -1.05, 0.0);
                            e.transform.scale = Vec3::splat(0.32);
                            let mut bulb = MeshComponent::primitive("builtin://sphere", [1.0, 0.94, 0.72, 1.0]);
                            bulb.material_uri = Some("emissive://glow".into());
                            bulb.cast_shadows = false;
                            e.mesh = Some(bulb);
                            e.light = Some(LightComponent {
                                kind: LightKind::Spot,
                                color: [1.0, 0.92, 0.70],
                                intensity: 4.5,
                                shadows: false,
                            });
                            e
                        }
                    };
                    let id = bp.uuid;
                    self.world.spawn_blueprint(&bp);
                    self.world.propagate_transforms();
                    self.session.select_single(Some(id));
                    let after = self.world.to_scene_document();
                    self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                        label: format!("Create {}", bp.name),
                        before,
                        after,
                    });
                    self.toast(format!("Creado '{}' (Ctrl+Z disponible)", bp.name));
                }
            });
            ui.label(
                egui::RichText::new(format!("{:?} | {}", self.world.mode, self.world.entity_count()))
                    .size(11.0)
                    .color(egui::Color32::from_rgb(56, 189, 248)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let grp_lbl = if self.hierarchy_group_by_category { "Grupos" } else { "Arbol" };
                if ui
                    .small_button(grp_lbl)
                    .on_hover_text("Alternar carpetas colapsables por categoría vs árbol plano")
                    .clicked()
                {
                    self.hierarchy_group_by_category = !self.hierarchy_group_by_category;
                }
                if ui.small_button("-").on_hover_text("Colapsar todo").clicked() {
                    for cat in HIERARCHY_CATEGORIES {
                        self.collapsed_categories.insert(cat);
                    }
                    for (id, _, _) in self.world.list_entities() {
                        self.collapsed_entities.insert(id);
                    }
                }
                if ui.small_button("+").on_hover_text("Expandir todo").clicked() {
                    self.collapsed_categories.clear();
                    self.collapsed_entities.clear();
                }
            });
        });
        ui.add(egui::TextEdit::singleline(&mut self.hierarchy_filter).hint_text("Filtrar entidades..."));
        ui.add_space(3.0);

        let mut pending_reparent: Option<(uuid::Uuid, Option<uuid::Uuid>)> = None;

        // Root drop bar while dragging an entity to unparent it cleanly
        if let Some(dragged) = self.dragging_hierarchy_entity {
            let (root_rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.0), egui::Sense::hover());
            let hovered = ui.input(|i| i.pointer.hover_pos().map(|p| root_rect.contains(p)).unwrap_or(false));
            ui.painter().rect_filled(
                root_rect,
                4.0,
                if hovered {
                    egui::Color32::from_rgb(14, 116, 144)
                } else {
                    egui::Color32::from_rgb(26, 36, 52)
                },
            );
            ui.painter().text(
                root_rect.center(),
                egui::Align2::CENTER_CENTER,
                "🔼 Soltar aquí para mover a Raíz",
                egui::FontId::proportional(11.0),
                egui::Color32::WHITE,
            );
            if hovered && ui.input(|i| i.pointer.any_released()) {
                pending_reparent = Some((dragged, None));
            }
            ui.add_space(3.0);
        }

        let filter = self.hierarchy_filter.to_lowercase();
        let entities = self.world.list_entities();
        let mut names: HashMap<uuid::Uuid, String> = HashMap::with_capacity(entities.len());
        let mut children_map: HashMap<uuid::Uuid, Vec<uuid::Uuid>> = HashMap::new();
        let mut roots: Vec<uuid::Uuid> = Vec::new();
        let all_ids: HashSet<uuid::Uuid> = entities.iter().map(|(id, _, _)| *id).collect();

        for (id, name, parent) in &entities {
            names.insert(*id, name.clone());
            if let Some(p) = parent {
                if all_ids.contains(p) {
                    children_map.entry(*p).or_default().push(*id);
                    continue;
                }
            }
            roots.push(*id);
        }

        let scroll_h = (ui.available_height() - 40.0).max(80.0);
        egui::ScrollArea::vertical().max_height(scroll_h).show(ui, |ui| {
            if !filter.is_empty() {
                for (uuid, name, _) in &entities {
                    if !name.to_lowercase().contains(&filter) {
                        continue;
                    }
                    let selected = self.session.is_selected(*uuid);
                    let badge_col = entity_badge_color(name);
                    ui.horizontal(|ui| {
                        let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 14.0), egui::Sense::hover());
                        ui.painter().circle_filled(dot_rect.center(), 3.5_f32, badge_col);
                        if ui.selectable_label(selected, name).clicked() {
                            self.session.select_single(Some(*uuid));
                        }
                    });
                }
            } else if self.hierarchy_group_by_category {
                let mut grouped: BTreeMap<&'static str, Vec<uuid::Uuid>> = BTreeMap::new();
                for root_id in &roots {
                    let name = names.get(root_id).map(|s| s.as_str()).unwrap_or("");
                    let cat = categorize_entity(name);
                    grouped.entry(cat).or_default().push(*root_id);
                }
                for cat in HIERARCHY_CATEGORIES {
                    let Some(group_roots) = grouped.get(cat) else { continue };
                    let is_col = self.collapsed_categories.contains(cat);
                    let arrow = if is_col { ">" } else { "v" };
                    let header_text = egui::RichText::new(format!("{arrow}  {cat} ({})", group_roots.len()))
                        .strong()
                        .size(11.5)
                        .color(egui::Color32::from_rgb(186, 230, 253));
                    if ui.selectable_label(false, header_text).clicked() {
                        if is_col {
                            self.collapsed_categories.remove(cat);
                        } else {
                            self.collapsed_categories.insert(cat);
                        }
                    }
                    if !is_col {
                        for &root_id in group_roots {
                            self.draw_hierarchy_subtree(
                                ui,
                                root_id,
                                1,
                                &names,
                                &children_map,
                                &mut pending_reparent,
                            );
                        }
                    }
                }
            } else {
                for &root_id in &roots {
                    self.draw_hierarchy_subtree(
                        ui,
                        root_id,
                        0,
                        &names,
                        &children_map,
                        &mut pending_reparent,
                    );
                }
            }
        });

        if let Some((child, new_parent)) = pending_reparent {
            self.dragging_hierarchy_entity = None;
            self.reparent_entity(child, new_parent);
        }

        if self.session.selected_entity.is_some() {
            ui.separator();
            ui.horizontal(|ui| {
                if ui.small_button("F").on_hover_text("Enfocar cámara (F)").clicked() {
                    self.focus_selected_entity();
                }
                if ui.small_button("Dup").on_hover_text("Duplicar (Ctrl+D)").clicked() {
                    self.duplicate_selected();
                }
                if ui.small_button("Prefab").on_hover_text("Guardar entidad (y sus hijos) como .lprefab").clicked() {
                    self.save_selected_as_prefab();
                }
                if ui.small_button("Del").on_hover_text("Eliminar selección (Del)").clicked() {
                    self.delete_selected_entities();
                }
            });
        }
    }

    fn ui_ai_copilot(&mut self, ui: &mut egui::Ui) {
        // 1. Clean Studio Header Bar (Active Engine + Tokens Saved + Expand Wide AI Studio + Config + Clear)
        egui::Frame::none()
            .fill(egui::Color32::from_rgb(16, 20, 29))
            .rounding(7.0)
            .inner_margin(egui::Margin::symmetric(8.0, 6.0))
            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(36, 44, 62)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (engine_lbl, engine_col) = match self.provider_choice {
                        ProviderChoice::NoneOffline => ("Local Vault ($0)", egui::Color32::from_rgb(74, 222, 128)),
                        ProviderChoice::OllamaLocal => ("Ollama Local", egui::Color32::from_rgb(56, 189, 248)),
                        ProviderChoice::ByokOpenAi => ("BYOK LLM", egui::Color32::from_rgb(192, 132, 252)),
                    };
                    let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 12.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot_rect.center(), 3.5_f32, engine_col);
                    ui.strong(egui::RichText::new(engine_lbl).size(11.5).color(engine_col));
                    ui.label(
                        egui::RichText::new(format!("| {} tok ahorrados", self.vault.stats.estimated_tokens_saved))
                            .size(10.5)
                            .color(egui::Color32::from_rgb(148, 163, 184)),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Limpiar").on_hover_text("Limpiar conversación").clicked() {
                            self.chat_history.truncate(1);
                        }
                        if ui.small_button("Config").on_hover_text("Configurar Ollama / API Key").clicked() {
                            self.focus_or_open_tab(EditorTab::AiSettings);
                        }
                        if ui
                            .small_button("Amplio")
                            .on_hover_text("Cambiar al layout AI Studio con panel de Copiloto IA amplio (40%)")
                            .clicked()
                        {
                            self.dock_state = ai_studio_dock_state();
                            self.focus_or_open_tab(EditorTab::AiCopilot);
                        }
                    });
                });
            });

        ui.add_space(6.0);

        // 2. Compact 1-Row Categorized Quick Actions (never crushes the chat history!)
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Acciones:").size(11.0).color(egui::Color32::from_rgb(148, 163, 184)));
            for (idx, cat_name) in ["Biomas", "Mundo", "Ambiente"].iter().enumerate() {
                if ui.selectable_label(self.ai_quick_category == idx, egui::RichText::new(*cat_name).size(11.0)).clicked() {
                    self.ai_quick_category = idx;
                }
            }
        });
        ui.add_space(2.0);
        let quick_items: &[(&str, &str)] = match self.ai_quick_category {
            0 => &[
                ("Volcánico", "Viste el mundo con un bioma volcánico"),
                ("Desierto", "Viste el mundo con un bioma desierto"),
                ("Bosque", "Viste el mundo con un bioma bosque"),
            ],
            1 => &[
                ("+ Aldea", "Agrega una aldea de 3 casas y una torre"),
                ("+ Montañas", "Crea 3 montañas en el terreno"),
                ("+ Enemigos", "Agrega 3 enemigos patrullando"),
            ],
            _ => &[
                ("+ Lago", "Agrega un lago de agua"),
                ("Noche Neon", "Cambia el ambiente a noche neon y agrega una luz cyan"),
                ("Atardecer", "Cambia el ambiente a atardecer"),
            ],
        };
        ui.columns(3, |cols| {
            for (i, (label, prompt)) in quick_items.iter().enumerate() {
                let btn = egui::Button::new(egui::RichText::new(*label).size(11.5))
                    .min_size(egui::vec2(cols[i].available_width(), 24.0));
                if cols[i].add(btn).clicked() {
                    self.send_ai_chat((*prompt).to_string());
                }
            }
        });

        ui.add_space(6.0);

        // 3. Live Step-by-Step Preview Card inside Copiloto IA (Accept / Revert / Skip)
        let mut want_finish = false;
        let mut want_accept = false;
        let mut want_revert = false;
        if let Some(live) = &self.live_ai {
            let total = live.steps.len().max(1);
            let done = live.next_index.min(total);
            egui::Frame::none()
                .fill(egui::Color32::from_rgb(16, 32, 50))
                .rounding(8.0)
                .inner_margin(egui::Margin::same(10.0))
                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(56, 189, 248)))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(egui::RichText::new(if live.finished { "Previsualización Lista" } else { "Construyendo en Tiempo Real" }).color(egui::Color32::from_rgb(125, 211, 252)));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(format!("{done}/{total}")).strong());
                        });
                    });
                    ui.add_space(3.0);
                    ui.add(egui::ProgressBar::new(done as f32 / total as f32).animate(!live.finished));
                    if let Some(last) = live.completed_labels.last() {
                        ui.label(egui::RichText::new(format!("Último paso: {last}")).size(11.0).color(egui::Color32::from_rgb(167, 243, 208)));
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if !live.finished && ui.small_button("Terminar Ya").clicked() {
                            want_finish = true;
                        }
                        if ui.add(egui::Button::new(egui::RichText::new("Aceptar").color(egui::Color32::WHITE)).fill(egui::Color32::from_rgb(16, 155, 98))).clicked() {
                            want_accept = true;
                        }
                        if ui.add(egui::Button::new(egui::RichText::new("Revertir").color(egui::Color32::WHITE)).fill(egui::Color32::from_rgb(185, 45, 55))).clicked() {
                            want_revert = true;
                        }
                    });
                });
            ui.add_space(6.0);
        }
        if want_finish {
            self.finish_live_ai_immediately();
        }
        if want_accept {
            self.accept_live_ai();
        } else if want_revert {
            self.revert_live_ai();
        }

        // 4. Spacious, Breathable Conversation Feed (occupies ~75% of panel height!)
        let composer_reserve = 114.0;
        let chat_h = (ui.available_height() - composer_reserve).max(120.0);
        egui::Frame::none()
            .fill(egui::Color32::from_rgb(14, 17, 24))
            .rounding(8.0)
            .inner_margin(egui::Margin::same(8.0))
            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(30, 37, 52)))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("ai_chat_scroll")
                    .max_height(chat_h)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        for entry in &self.chat_history {
                            let (bg, border, title, col) = if entry.is_user {
                                (
                                    egui::Color32::from_rgb(20, 40, 66),
                                    egui::Color32::from_rgb(38, 86, 138),
                                    "Tú",
                                    egui::Color32::from_rgb(125, 211, 252),
                                )
                            } else {
                                (
                                    egui::Color32::from_rgb(24, 29, 40),
                                    egui::Color32::from_rgb(40, 49, 68),
                                    "Luro IA",
                                    egui::Color32::from_rgb(110, 231, 183),
                                )
                            };
                            egui::Frame::none()
                                .fill(bg)
                                .stroke(egui::Stroke::new(1.0_f32, border))
                                .rounding(8.0)
                                .inner_margin(egui::Margin::same(10.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.strong(egui::RichText::new(title).size(12.0).color(col));
                                        if let Some(b) = &entry.badge {
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                egui::Frame::none()
                                                    .fill(egui::Color32::from_rgb(16, 46, 38))
                                                    .rounding(4.0)
                                                    .inner_margin(egui::Margin::symmetric(5.0, 1.5))
                                                    .show(ui, |ui| {
                                                        ui.label(egui::RichText::new(b).size(10.0).color(egui::Color32::from_rgb(110, 231, 183)));
                                                    });
                                            });
                                        }
                                    });
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new(&entry.text)
                                            .size(12.5)
                                            .color(egui::Color32::from_rgb(228, 234, 244)),
                                    );
                                });
                            ui.add_space(8.0);
                        }
                    });
            });

        ui.add_space(6.0);

        // 5. Modern Multi-line Prompt Composer
        egui::Frame::none()
            .fill(egui::Color32::from_rgb(15, 19, 27))
            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(44, 56, 78)))
            .rounding(8.0)
            .inner_margin(egui::Margin::same(6.0))
            .show(ui, |ui| {
                let resp = ui.add(
                    egui::TextEdit::multiline(&mut self.chat_input)
                        .frame(false)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text("Describe qué crear o modificar en el mundo... (Enter enviar | Shift+Enter nueva línea)"),
                );
                let enter_send = resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let send_btn = egui::Button::new(
                        egui::RichText::new("Ejecutar").strong().size(12.0).color(egui::Color32::WHITE),
                    )
                    .fill(egui::Color32::from_rgb(14, 132, 196))
                    .min_size(egui::vec2(96.0, 26.0));
                    if ui.add(send_btn).clicked() || enter_send {
                        let txt = std::mem::take(&mut self.chat_input);
                        self.send_ai_chat(txt);
                    }
                    if ui
                        .add(egui::Button::new(egui::RichText::new("Auditar QA").size(11.5)).min_size(egui::vec2(78.0, 26.0)))
                        .on_hover_text("Ejecutar auditoría AI QA Playtester sobre la escena actual")
                        .clicked()
                    {
                        self.last_qa = Some(run_qa_audit(&self.world));
                        self.focus_or_open_tab(EditorTab::ProfilerQa);
                        self.toast("Auditoría AI QA lista en Profiler & QA");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new("Ctrl+Z undo").size(10.0).color(egui::Color32::from_rgb(118, 132, 156)));
                    });
                });
            });
    }

    fn ui_inspector(&mut self, ui: &mut egui::Ui) {
        let Some(sel_uuid) = self.session.selected_entity else {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new("Sin selección")
                        .strong()
                        .size(14.0)
                        .color(egui::Color32::from_rgb(180, 192, 212)),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Haz clic en una entidad en el Viewport o Jerarquía\n(o pulsa Ctrl+K para buscarla).")
                        .size(11.5)
                        .color(egui::Color32::from_rgb(130, 144, 168)),
                );
            });
            return;
        };
        let Some(entity) = self.world.entity_by_uuid(sel_uuid) else {
            self.session.selected_entity = None;
            return;
        };

        let multi_count = self.session.all_selected().len();
        let card_frame = egui::Frame::none()
            .fill(egui::Color32::from_rgb(24, 29, 40))
            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(38, 46, 64)))
            .rounding(7.0)
            .inner_margin(egui::Margin::same(8.0));

        egui::ScrollArea::vertical().show(ui, |ui| {
            // --- Entity Header Card (Unity / Unreal Details Header) ---
            card_frame.show(ui, |ui| {
                if let Ok(mut name) = self.world.ecs.get::<&mut Name>(entity) {
                    let badge_col = entity_badge_color(&name.0);
                    let tag = entity_short_tag(&name.0);
                    ui.horizontal(|ui| {
                        egui::Frame::none()
                            .fill(badge_col)
                            .rounding(4.0)
                            .inner_margin(egui::Margin::symmetric(5.0, 2.0))
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(tag).strong().size(10.0).color(egui::Color32::WHITE));
                            });
                        ui.add(egui::TextEdit::singleline(&mut name.0).desired_width(f32::INFINITY));
                    });
                }
                if multi_count > 1 {
                    ui.label(
                        egui::RichText::new(format!("Selección múltiple activa ({multi_count} entidades)"))
                            .size(11.0)
                            .color(egui::Color32::from_rgb(56, 189, 248)),
                    );
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.small_button("Enfocar").clicked() {
                        self.focus_selected_entity();
                    }
                    if ui.small_button("Duplicar").clicked() {
                        self.duplicate_selected();
                    }
                    if ui.small_button("Prefab").clicked() {
                        self.save_selected_as_prefab();
                    }
                    if ui.small_button("Eliminar").on_hover_text("Eliminar selección (Del)").clicked() {
                        self.delete_selected_entities();
                    }
                });
            });

            ui.add_space(6.0);

            // --- Transform Component Card (RGB X/Y/Z Axis Badges + Row Resets) ---
            card_frame.show(ui, |ui| {
                egui::CollapsingHeader::new(egui::RichText::new("Transform").strong()).default_open(true).show(ui, |ui| {
                    let mut changed = false;
                    let mut before_t = Transform3D::default();
                    let mut after_t = Transform3D::default();
                    let axis_badge = |ui: &mut egui::Ui, lbl: &str, col: egui::Color32| {
                        egui::Frame::none()
                            .fill(col)
                            .rounding(3.0)
                            .inner_margin(egui::Margin::symmetric(4.0, 1.0))
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(lbl).strong().size(10.5).color(egui::Color32::WHITE));
                            });
                    };

                    if let Ok(mut t) = self.world.ecs.get::<&mut Transform3D>(entity) {
                        before_t = *t;
                        ui.horizontal(|ui| {
                            ui.add_sized([34.0, 18.0], egui::Label::new(egui::RichText::new("Pos").size(11.5).color(egui::Color32::from_rgb(160, 174, 196))));
                            axis_badge(ui, "X", egui::Color32::from_rgb(200, 48, 52));
                            changed |= ui.add(egui::DragValue::new(&mut t.position.x).speed(0.1).max_decimals(2)).changed();
                            axis_badge(ui, "Y", egui::Color32::from_rgb(38, 165, 76));
                            changed |= ui.add(egui::DragValue::new(&mut t.position.y).speed(0.1).max_decimals(2)).changed();
                            axis_badge(ui, "Z", egui::Color32::from_rgb(44, 110, 215));
                            changed |= ui.add(egui::DragValue::new(&mut t.position.z).speed(0.1).max_decimals(2)).changed();
                            if ui.small_button("Rst").on_hover_text("Reset Posición").clicked() {
                                t.position = Vec3::ZERO;
                                changed = true;
                            }
                        });
                        let (mut rx, mut ry, mut rz) = t.rotation.to_euler(EulerRot::XYZ);
                        let (mut dx, mut dy, mut dz) = (rx.to_degrees(), ry.to_degrees(), rz.to_degrees());
                        let mut rot_c = false;
                        ui.horizontal(|ui| {
                            ui.add_sized([34.0, 18.0], egui::Label::new(egui::RichText::new("Rot").size(11.5).color(egui::Color32::from_rgb(160, 174, 196))));
                            axis_badge(ui, "X", egui::Color32::from_rgb(200, 48, 52));
                            rot_c |= ui.add(egui::DragValue::new(&mut dx).speed(1.0).suffix("°").max_decimals(1)).changed();
                            axis_badge(ui, "Y", egui::Color32::from_rgb(38, 165, 76));
                            rot_c |= ui.add(egui::DragValue::new(&mut dy).speed(1.0).suffix("°").max_decimals(1)).changed();
                            axis_badge(ui, "Z", egui::Color32::from_rgb(44, 110, 215));
                            rot_c |= ui.add(egui::DragValue::new(&mut dz).speed(1.0).suffix("°").max_decimals(1)).changed();
                            if ui.small_button("Rst").on_hover_text("Reset Rotación").clicked() {
                                t.rotation = Quat::IDENTITY;
                                changed = true;
                            }
                        });
                        if rot_c {
                            rx = dx.to_radians();
                            ry = dy.to_radians();
                            rz = dz.to_radians();
                            t.rotation = Quat::from_euler(EulerRot::XYZ, rx, ry, rz);
                            changed = true;
                        }
                        ui.horizontal(|ui| {
                            ui.add_sized([34.0, 18.0], egui::Label::new(egui::RichText::new("Scl").size(11.5).color(egui::Color32::from_rgb(160, 174, 196))));
                            axis_badge(ui, "X", egui::Color32::from_rgb(200, 48, 52));
                            changed |= ui.add(egui::DragValue::new(&mut t.scale.x).speed(0.05).max_decimals(2)).changed();
                            axis_badge(ui, "Y", egui::Color32::from_rgb(38, 165, 76));
                            changed |= ui.add(egui::DragValue::new(&mut t.scale.y).speed(0.05).max_decimals(2)).changed();
                            axis_badge(ui, "Z", egui::Color32::from_rgb(44, 110, 215));
                            changed |= ui.add(egui::DragValue::new(&mut t.scale.z).speed(0.05).max_decimals(2)).changed();
                            if ui.small_button("Rst").on_hover_text("Reset Escala").clicked() {
                                t.scale = Vec3::ONE;
                                changed = true;
                            }
                        });
                        after_t = *t;
                    }
                    if changed {
                        self.world.propagate_transforms();
                        self.session.undo_stack.push(EditorCommand::SetTransform {
                            entity_uuid: sel_uuid,
                            before: before_t,
                            after: after_t,
                        });
                    }
                });
            });

            // --- Mesh & PBR Material Card (with Live Swatch + 1-Click Material Presets) ---
            let mut save_lmat_clicked = false;
            if let Ok(mut mesh) = self.world.ecs.get::<&mut MeshComponent>(entity) {
                ui.add_space(6.0);
                card_frame.show(ui, |ui| {
                    egui::CollapsingHeader::new(egui::RichText::new("Mesh & Material PBR (GGX)").strong()).default_open(true).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Mesh:");
                            ui.add(egui::TextEdit::singleline(&mut mesh.mesh_uri).desired_width(f32::INFINITY));
                        });
                        let current_mat = mesh.material_uri.clone().unwrap_or_else(|| "(Auto)".into());
                        egui::ComboBox::from_label("Textura / Shader GPU").selected_text(current_mat).show_ui(ui, |ui| {
                            if ui.selectable_label(mesh.material_uri.is_none(), "(Auto PBR)").clicked() {
                                mesh.material_uri = None;
                            }
                            for m in [
                                "tex://grass",
                                "tex://stone",
                                "tex://wood",
                                "tex://metal",
                                "tex://crystal",
                                "emissive://glow",
                                "shader://VolcanicLava",
                                "shader://SciFiHologram",
                                "shader://MagicCrystal",
                            ] {
                                if ui.selectable_label(mesh.material_uri.as_deref() == Some(m), m).clicked() {
                                    mesh.material_uri = Some(m.to_string());
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Albedo Tint:");
                            ui.color_edit_button_rgba_unmultiplied(&mut mesh.base_color);
                            ui.checkbox(&mut mesh.cast_shadows, "Sombras CSM");
                        });
                        ui.add(egui::Slider::new(&mut mesh.metallic, 0.0..=1.0).text("Metallic"));
                        ui.add(egui::Slider::new(&mut mesh.roughness, 0.05..=1.0).text("Roughness"));

                        ui.add_space(3.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new("Presets:").size(10.5).color(egui::Color32::from_rgb(148, 163, 184)));
                            for (lbl, met, rough, tint, tex) in [
                                ("Mate", 0.0, 0.88, None, None),
                                ("Plástico", 0.05, 0.28, None, None),
                                ("Acero", 0.92, 0.22, Some([0.82, 0.86, 0.92, 1.0]), Some("tex://metal")),
                                ("Oro", 0.98, 0.18, Some([1.0, 0.80, 0.30, 1.0]), Some("tex://metal")),
                                ("Cristal", 0.88, 0.10, Some([0.36, 0.92, 1.0, 1.0]), Some("tex://crystal")),
                                ("Obsidiana", 0.35, 0.22, Some([0.16, 0.14, 0.24, 1.0]), Some("tex://stone")),
                                ("Esmeralda", 0.75, 0.14, Some([0.18, 0.94, 0.62, 1.0]), Some("tex://crystal")),
                                ("Piedra", 0.04, 0.84, Some([0.58, 0.60, 0.64, 1.0]), Some("tex://stone")),
                                ("Madera", 0.02, 0.74, Some([0.70, 0.48, 0.28, 1.0]), Some("tex://wood")),
                            ] {
                                if ui.small_button(lbl).clicked() {
                                    mesh.metallic = met;
                                    mesh.roughness = rough;
                                    if let Some(t) = tex {
                                        mesh.material_uri = Some(t.to_string());
                                    }
                                    if let Some(c) = tint {
                                        mesh.base_color = c;
                                    }
                                }
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui
                                .button(egui::RichText::new("Guardar .lmat").size(11.0).strong())
                                .on_hover_text("Guarda este material PBR en assets/materials/ como archivo .lmat reutilizable")
                                .clicked()
                            {
                                save_lmat_clicked = true;
                            }
                        });
                    });
                });
            }
            if save_lmat_clicked {
                self.save_selected_material_lmat();
            }

            if let Ok(mut light) = self.world.ecs.get::<&mut LightComponent>(entity) {
                ui.add_space(6.0);
                card_frame.show(ui, |ui| {
                    egui::CollapsingHeader::new(egui::RichText::new("Iluminación").strong()).default_open(true).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Tipo:");
                            ui.selectable_value(&mut light.kind, LightKind::Directional, "Sol");
                            ui.selectable_value(&mut light.kind, LightKind::Point, "Puntual");
                            ui.selectable_value(&mut light.kind, LightKind::Spot, "Foco");
                        });
                        ui.horizontal(|ui| {
                            ui.label("Color:");
                            ui.color_edit_button_rgb(&mut light.color);
                        });
                        ui.add(egui::Slider::new(&mut light.intensity, 0.0..=8.0).text("Intensidad"));
                    });
                });
            }

            if let Ok(mut scripts) = self.world.ecs.get::<&mut ScriptList>(entity) {
                ui.add_space(6.0);
                card_frame.show(ui, |ui| {
                    egui::CollapsingHeader::new(egui::RichText::new(format!("Scripts ({})", scripts.0.len())).strong()).default_open(true).show(ui, |ui| {
                        for s in &mut scripts.0 {
                            ui.group(|ui| {
                                ui.label(egui::RichText::new(&s.script_uri).monospace().color(egui::Color32::from_rgb(125, 211, 252)));
                                for (k, v) in &mut s.params {
                                    ui.horizontal(|ui| {
                                        ui.label(format!("{k}:"));
                                        ui.text_edit_singleline(v);
                                    });
                                }
                            });
                        }
                    });
                });
            }

            // --- Physics & Collider Component Card ---
            let has_rb = self.world.ecs.get::<&RigidBodyKind>(entity).is_ok();
            let has_col = self.world.ecs.get::<&ColliderShape>(entity).is_ok();
            if has_rb || has_col {
                ui.add_space(6.0);
                card_frame.show(ui, |ui| {
                    egui::CollapsingHeader::new(egui::RichText::new("Física & Colisionador (Rapier)").strong()).default_open(true).show(ui, |ui| {
                        if let Ok(mut rb) = self.world.ecs.get::<&mut RigidBodyKind>(entity) {
                            ui.horizontal(|ui| {
                                ui.label("Cuerpo:");
                                ui.selectable_value(&mut *rb, RigidBodyKind::Static, "Estático");
                                ui.selectable_value(&mut *rb, RigidBodyKind::Dynamic, "Dinámico");
                                ui.selectable_value(&mut *rb, RigidBodyKind::Kinematic, "Cinemático");
                            });
                        }
                        if let Ok(mut col) = self.world.ecs.get::<&mut ColliderShape>(entity) {
                            match &mut *col {
                                ColliderShape::Box { half_extents } => {
                                    ui.horizontal(|ui| {
                                        ui.label("Box:");
                                        ui.add(egui::DragValue::new(&mut half_extents[0]).speed(0.05).range(0.05..=50.0).prefix("X:"));
                                        ui.add(egui::DragValue::new(&mut half_extents[1]).speed(0.05).range(0.05..=50.0).prefix("Y:"));
                                        ui.add(egui::DragValue::new(&mut half_extents[2]).speed(0.05).range(0.05..=50.0).prefix("Z:"));
                                    });
                                }
                                ColliderShape::Sphere { radius } => {
                                    ui.add(egui::Slider::new(radius, 0.1..=20.0).text("Radio Esfera"));
                                }
                                ColliderShape::Capsule { half_height, radius } => {
                                    ui.add(egui::Slider::new(half_height, 0.1..=5.0).text("Altura Cápsula"));
                                    ui.add(egui::Slider::new(radius, 0.1..=3.0).text("Radio Cápsula"));
                                }
                            }
                        }
                    });
                });
            }

            let has_sprite = self.world.ecs.get::<&SpriteComponent>(entity).is_ok();
            if has_sprite {
                ui.add_space(6.0);
                card_frame.show(ui, |ui| {
                    egui::CollapsingHeader::new(egui::RichText::new("Sprite 2D & Sprite Sheet").strong()).default_open(true).show(ui, |ui| {
                        if let Ok(mut sp) = self.world.ecs.get::<&mut SpriteComponent>(entity) {
                            ui.horizontal(|ui| {
                                ui.label("Textura:");
                                ui.text_edit_singleline(&mut sp.texture_path);
                            });
                            ui.horizontal(|ui| {
                                ui.label("Color:");
                                ui.color_edit_button_rgba_unmultiplied(&mut sp.color);
                                ui.checkbox(&mut sp.flip_x, "Flip X");
                                ui.checkbox(&mut sp.flip_y, "Flip Y");
                            });
                            ui.add(egui::Slider::new(&mut sp.sorting_layer, -10..=20).text("Capa (Z-Order)"));
                            ui.separator();
                            ui.label(egui::RichText::new("Animación Sprite Sheet:").size(11.0).color(egui::Color32::from_rgb(148, 163, 184)));
                            ui.horizontal(|ui| {
                                ui.label("Cols:");
                                ui.add(egui::DragValue::new(&mut sp.sheet_cols).range(1..=32));
                                ui.label("Filas:");
                                ui.add(egui::DragValue::new(&mut sp.sheet_rows).range(1..=32));
                                ui.label("Frame:");
                                ui.add(egui::DragValue::new(&mut sp.frame_index).range(0..=255));
                            });
                            ui.add(egui::Slider::new(&mut sp.anim_fps, 0.0..=30.0).text("FPS Animación"));
                        }
                    });
                });
            }

            let has_particles = self.world.ecs.get::<&ParticleEmitterComponent>(entity).is_ok();
            if has_particles {
                ui.add_space(6.0);
                card_frame.show(ui, |ui| {
                    egui::CollapsingHeader::new(egui::RichText::new("Emisor de Partículas GPU").strong()).default_open(true).show(ui, |ui| {
                        if let Ok(mut em) = self.world.ecs.get::<&mut ParticleEmitterComponent>(entity) {
                            ui.checkbox(&mut em.enabled, "Activo");
                            ui.horizontal_wrapped(|ui| {
                                for (lbl, preset_fn) in [
                                    ("Fuego", ParticleEmitterComponent::fire as fn() -> ParticleEmitterComponent),
                                    ("Magia", ParticleEmitterComponent::magic),
                                    ("Chispas", ParticleEmitterComponent::sparks),
                                    ("Humo", ParticleEmitterComponent::smoke),
                                    ("Lluvia", ParticleEmitterComponent::rain),
                                ] {
                                    let is_cur = matches!(
                                        (lbl, em.preset),
                                        ("Fuego", ParticlePreset::Fire)
                                            | ("Magia", ParticlePreset::Magic)
                                            | ("Chispas", ParticlePreset::Sparks)
                                            | ("Humo", ParticlePreset::Smoke)
                                            | ("Lluvia", ParticlePreset::Rain)
                                    );
                                    if ui.selectable_label(is_cur, lbl).clicked() {
                                        *em = preset_fn();
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Color:");
                                ui.color_edit_button_rgba_unmultiplied(&mut em.color);
                            });
                            ui.add(egui::Slider::new(&mut em.count, 4..=96).text("Cantidad"));
                            ui.add(egui::Slider::new(&mut em.size, 0.04..=0.8).text("Tamaño"));
                            ui.add(egui::Slider::new(&mut em.spread, 0.1..=10.0).text("Dispersión"));
                            ui.add(egui::Slider::new(&mut em.speed, 0.2..=6.0).text("Velocidad"));
                            ui.add(egui::Slider::new(&mut em.rise_height, 0.4..=10.0).text("Altura"));
                        }
                    });
                });
            }

            // --- Unity / Unreal Engine "+ Add Component" Menu ---
            ui.add_space(8.0);
            let mut add_action: Option<u8> = None;
            ui.horizontal(|ui| {
                ui.menu_button("+ Añadir Componente", |ui| {
                    if self.world.ecs.get::<&MeshComponent>(entity).is_err() && ui.button("Mesh 3D (PBR)").clicked() {
                        add_action = Some(1);
                        ui.close_menu();
                    }
                    if self.world.ecs.get::<&LightComponent>(entity).is_err() && ui.button("Luz Puntual").clicked() {
                        add_action = Some(2);
                        ui.close_menu();
                    }
                    if !has_particles && ui.button("Partículas GPU (Fuego)").clicked() {
                        add_action = Some(5);
                        ui.close_menu();
                    }
                    if !has_particles && ui.button("Partículas GPU (Magia)").clicked() {
                        add_action = Some(6);
                        ui.close_menu();
                    }
                    if !has_rb && ui.button("Física Estática (Collider Box)").clicked() {
                        add_action = Some(3);
                        ui.close_menu();
                    }
                    if !has_rb && ui.button("Física Dinámica (Gravedad + Box)").clicked() {
                        add_action = Some(4);
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Script: Controlador 3D (WASD)").clicked() {
                        add_action = Some(10);
                        ui.close_menu();
                    }
                    if ui.button("Script: Enemigo Patrulla A*").clicked() {
                        add_action = Some(11);
                        ui.close_menu();
                    }
                    if ui.button("Script: Jefe Guardián (Behavior Tree)").clicked() {
                        add_action = Some(13);
                        ui.close_menu();
                    }
                    if ui.button("Script: NPC con Diálogo [E]").clicked() {
                        add_action = Some(14);
                        ui.close_menu();
                    }
                    if ui.button("Script: Portal de Nivel [E]").clicked() {
                        add_action = Some(15);
                        ui.close_menu();
                    }
                    if ui.button("Script: Checkpoint Respawn").clicked() {
                        add_action = Some(16);
                        ui.close_menu();
                    }
                    if ui.button("Script: Coleccionable (+25 pts)").clicked() {
                        add_action = Some(12);
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Tag: Player").clicked() {
                        add_action = Some(20);
                        ui.close_menu();
                    }
                    if ui.button("Tag: Enemy").clicked() {
                        add_action = Some(21);
                        ui.close_menu();
                    }
                    if ui.button("Tag: Collectible").clicked() {
                        add_action = Some(22);
                        ui.close_menu();
                    }
                });
                if ui.button("Promover al Vault").clicked() {
                    self.promote_selected_to_vault();
                }
            });

            if let Some(act) = add_action {
                let before = self.world.to_scene_document();
                match act {
                    1 => {
                        let _ = self.world.ecs.insert_one(entity, MeshComponent::primitive("builtin://cube", [0.82, 0.86, 0.92, 1.0]));
                    }
                    2 => {
                        let _ = self.world.ecs.insert_one(
                            entity,
                            LightComponent {
                                kind: LightKind::Point,
                                color: [1.0, 0.85, 0.55],
                                intensity: 3.0,
                                shadows: false,
                            },
                        );
                    }
                    3 => {
                        let _ = self.world.ecs.insert(
                            entity,
                            (
                                RigidBodyKind::Static,
                                ColliderShape::Box { half_extents: [0.5, 0.5, 0.5] },
                            ),
                        );
                    }
                    4 => {
                        let _ = self.world.ecs.insert(
                            entity,
                            (
                                RigidBodyKind::Dynamic,
                                ColliderShape::Box { half_extents: [0.5, 0.5, 0.5] },
                            ),
                        );
                    }
                    5 => {
                        let _ = self.world.ecs.insert_one(entity, ParticleEmitterComponent::fire());
                    }
                    6 => {
                        let _ = self.world.ecs.insert_one(entity, ParticleEmitterComponent::magic());
                    }
                    10 => self.attach_script_to_selected("luro.movement.tps_3d"),
                    11 => self.attach_script_to_selected("luro.ai.patrol_enemy"),
                    12 => self.attach_script_to_selected("luro.gameplay.collectible"),
                    13 => {
                        let _ = self.world.ecs.insert_one(entity, Tag("Enemy".into()));
                        self.attach_script_to_selected("luro.ai.boss_guardian");
                    }
                    14 => {
                        let _ = self.world.ecs.insert_one(entity, Tag("Npc".into()));
                        self.attach_script_to_selected("luro.npc.dialogue");
                    }
                    15 => {
                        self.attach_script_to_selected("luro.gameplay.portal");
                    }
                    16 => {
                        self.attach_script_to_selected("luro.gameplay.checkpoint");
                    }
                    20 => {
                        let _ = self.world.ecs.insert_one(entity, Tag("Player".into()));
                    }
                    21 => {
                        let _ = self.world.ecs.insert_one(entity, Tag("Enemy".into()));
                    }
                    22 => {
                        let _ = self.world.ecs.insert_one(entity, Tag("Collectible".into()));
                    }
                    _ => {}
                }
                let after = self.world.to_scene_document();
                self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                    label: "Add Component".into(),
                    before,
                    after,
                });
                self.toast("Componente añadido a la entidad (Ctrl+Z disponible)");
            }
        });
    }

    fn ui_behavior_graph(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Visual Blueprints -> Luau --!strict:");
            let mut changed = false;
            if ui.small_button("Patrulla Orbital").clicked() {
                self.behavior_graph = BehaviorGraph::preset_orbital_patrol();
                changed = true;
            }
            if ui.small_button("Impulso Salto").clicked() {
                self.behavior_graph = BehaviorGraph::preset_jump_booster();
                changed = true;
            }
            if ui.small_button("Torreta Spawner").clicked() {
                self.behavior_graph = BehaviorGraph::preset_turret_spawner();
                changed = true;
            }
            if ui.small_button("Cristal Arcoíris").clicked() {
                self.behavior_graph = BehaviorGraph::preset_rainbow_crystal();
                changed = true;
            }
            ui.separator();
            ui.menu_button("+ Nodo", |ui| {
                if ui.button("Mover (X, Y, Z)").clicked() {
                    self.behavior_graph.add_node_chained(BehaviorNodeKind::MoveOffset { dx: 1.5, dy: 0.0, dz: 0.0 });
                    changed = true;
                    ui.close_menu();
                }
                if ui.button("Rotar Continuo").clicked() {
                    self.behavior_graph.add_node_chained(BehaviorNodeKind::RotateSpin { rx: 0.0, ry: 2.0, rz: 0.0 });
                    changed = true;
                    ui.close_menu();
                }
                if ui.button("Pulsar Escala").clicked() {
                    self.behavior_graph.add_node_chained(BehaviorNodeKind::PulseScale { base: 1.0, amp: 0.2, speed: 3.0 });
                    changed = true;
                    ui.close_menu();
                }
                if ui.button("Color Arcoíris").clicked() {
                    self.behavior_graph.add_node_chained(BehaviorNodeKind::RainbowColor { speed: 2.0 });
                    changed = true;
                    ui.close_menu();
                }
                if ui.button("Reproducir SFX (coin)").clicked() {
                    self.behavior_graph.add_node_chained(BehaviorNodeKind::PlaySfx { preset: "coin".into() });
                    changed = true;
                    ui.close_menu();
                }
                if ui.button("Spawnear Esfera").clicked() {
                    self.behavior_graph.add_node_chained(BehaviorNodeKind::SpawnEntity {
                        name: "BpOrb".into(),
                        mesh_uri: "builtin://sphere".into(),
                        offset_y: 1.2,
                    });
                    changed = true;
                    ui.close_menu();
                }
            });
            if changed {
                self.behavior_luau_preview = self.behavior_graph.compile_to_luau();
                self.behavior_status = match self.scripts.validate_luau_source(&self.behavior_luau_preview) {
                    Ok(()) => format!("OK · '{}' validado (0 tokens)", self.behavior_graph.name),
                    Err(e) => format!("Error: {e}"),
                };
            }
            ui.separator();
            let apply_btn = egui::Button::new(
                egui::RichText::new("Compilar y Aplicar a Entidad").strong().color(egui::Color32::WHITE),
            )
            .fill(egui::Color32::from_rgb(16, 155, 98));
            if ui.add(apply_btn).clicked() {
                self.behavior_luau_preview = self.behavior_graph.compile_to_luau();
                let uri = format!("blueprints/{}.luau", self.behavior_graph.name);
                match self.scripts.register_script(&uri, &self.behavior_luau_preview) {
                    Ok(()) => {
                        if let Some(sel) = self.session.selected_entity {
                            let before = self.world.to_scene_document();
                            if let Some(ent) = self.world.entity_by_uuid(sel) {
                                if let Ok(mut sl) = self.world.ecs.get::<&mut ScriptList>(ent) {
                                    if !sl.0.iter().any(|s| s.script_uri == uri) {
                                        sl.0.push(ScriptAttachment {
                                            script_uri: uri.clone(),
                                            params: BTreeMap::new(),
                                        });
                                    }
                                }
                            }
                            let after = self.world.to_scene_document();
                            self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                                label: format!("Apply Blueprint {}", self.behavior_graph.name),
                                before,
                                after,
                            });
                            self.behavior_status = format!("Aplicado '{uri}' a la entidad seleccionada! Pulsa Play.");
                            self.toast(format!("Blueprint '{}' aplicado a entidad", self.behavior_graph.name));
                        } else {
                            self.behavior_status = "Compilado OK · Selecciona una entidad en la Jerarquía para aplicarlo.".into();
                        }
                    }
                    Err(e) => {
                        self.behavior_status = format!("Error de compilación Luau: {e}");
                    }
                }
            }
            ui.separator();
            if ui.small_button("Guardar .lblueprint").clicked() {
                match self.behavior_graph.save_to_file(&self.behavior_file_path) {
                    Ok(()) => {
                        self.behavior_status = format!("Guardado en {}", self.behavior_file_path);
                        self.toast(format!("Blueprint guardado: {}", self.behavior_file_path));
                    }
                    Err(e) => self.behavior_status = format!("Error guardando: {e}"),
                }
            }
            if ui.small_button("Cargar").clicked() {
                match BehaviorGraph::load_from_file(&self.behavior_file_path) {
                    Ok(loaded) => {
                        self.behavior_graph = loaded;
                        self.behavior_luau_preview = self.behavior_graph.compile_to_luau();
                        self.behavior_status = format!("Cargado {}", self.behavior_file_path);
                    }
                    Err(e) => self.behavior_status = format!("Error cargando: {e}"),
                }
            }
            ui.add(egui::TextEdit::singleline(&mut self.behavior_file_path).desired_width(170.0));
        });

        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(&self.behavior_status)
                    .size(11.0)
                    .color(egui::Color32::from_rgb(52, 211, 153)),
            );
            if let Some(src) = self.behavior_link_source {
                ui.label(
                    egui::RichText::new(format!("· Conectando desde nodo #{src} (haz clic en otro nodo para unir)"))
                        .size(11.0)
                        .color(egui::Color32::from_rgb(250, 204, 21)),
                );
                if ui.small_button("Cancelar").clicked() {
                    self.behavior_link_source = None;
                }
            }
        });
        ui.separator();

        let avail = ui.available_size();
        let mut graph_mutated = false;
        let mut pending_connect: Option<(u32, u32)> = None;
        ui.horizontal(|ui| {
            // Left: Draggable Blueprint Node Canvas with Bezier Execution Wires
            let canvas_size = egui::vec2((avail.x * 0.56).max(260.0), (avail.y - 6.0).max(180.0));
            let (rect, _resp) = ui.allocate_exact_size(canvas_size, egui::Sense::hover());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 6.0, egui::Color32::from_rgb(13, 17, 26));
            painter.rect_stroke(rect, 6.0, egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(40, 52, 72)));

            // Blueprint grid lines
            let step = 26.0_f32;
            let mut gx = rect.min.x;
            while gx < rect.max.x {
                painter.line_segment(
                    [egui::pos2(gx, rect.min.y), egui::pos2(gx, rect.max.y)],
                    egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 10)),
                );
                gx += step;
            }
            let mut gy = rect.min.y;
            while gy < rect.max.y {
                painter.line_segment(
                    [egui::pos2(rect.min.x, gy), egui::pos2(rect.max.x, gy)],
                    egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 10)),
                );
                gy += step;
            }

            let node_w = 188.0_f32;
            let node_h = 68.0_f32;

            // Draw execution Bezier wires
            for edge in &self.behavior_graph.edges {
                let from_n = self.behavior_graph.nodes.iter().find(|n| n.id == edge.from_node);
                let to_n = self.behavior_graph.nodes.iter().find(|n| n.id == edge.to_node);
                if let (Some(a), Some(b)) = (from_n, to_n) {
                    let p0 = rect.min + egui::vec2(a.pos[0] + node_w, a.pos[1] + 34.0);
                    let p3 = rect.min + egui::vec2(b.pos[0], b.pos[1] + 34.0);
                    let dx = ((p3.x - p0.x).abs() * 0.5).max(40.0);
                    let p1 = p0 + egui::vec2(dx, 0.0);
                    let p2 = p3 - egui::vec2(dx, 0.0);
                    let mut pts = Vec::with_capacity(17);
                    for s in 0..=16 {
                        let t = s as f32 / 16.0;
                        let omt = 1.0 - t;
                        let x = omt * omt * omt * p0.x
                            + 3.0 * omt * omt * t * p1.x
                            + 3.0 * omt * t * t * p2.x
                            + t * t * t * p3.x;
                        let y = omt * omt * omt * p0.y
                            + 3.0 * omt * omt * t * p1.y
                            + 3.0 * omt * t * t * p2.y
                            + t * t * t * p3.y;
                        pts.push(egui::pos2(x, y));
                    }
                    painter.add(egui::Shape::line(
                        pts,
                        egui::Stroke::new(2.4_f32, egui::Color32::from_rgb(56, 189, 248)),
                    ));
                }
            }

            // Draw draggable + selectable nodes
            for node in &mut self.behavior_graph.nodes {
                let nrect = egui::Rect::from_min_size(
                    rect.min + egui::vec2(node.pos[0], node.pos[1]),
                    egui::vec2(node_w, node_h),
                );
                let nresp = ui.interact(nrect, ui.id().with(("bp_node", node.id)), egui::Sense::click_and_drag());
                if nresp.clicked() {
                    if let Some(src) = self.behavior_link_source.take() {
                        pending_connect = Some((src, node.id));
                    } else {
                        self.behavior_selected_node = Some(node.id);
                    }
                }
                if nresp.dragged() {
                    self.behavior_selected_node = Some(node.id);
                    let d = nresp.drag_delta();
                    node.pos[0] = (node.pos[0] + d.x).clamp(6.0, (canvas_size.x - node_w - 6.0).max(8.0));
                    node.pos[1] = (node.pos[1] + d.y).clamp(6.0, (canvas_size.y - node_h - 6.0).max(8.0));
                }
                let is_sel = self.behavior_selected_node == Some(node.id);
                let [hr, hg, hb] = node.kind.category_color();
                painter.rect_filled(nrect, 6.0, egui::Color32::from_rgb(24, 31, 46));
                let header = egui::Rect::from_min_size(nrect.min, egui::vec2(node_w, 22.0));
                painter.rect_filled(header, 6.0, egui::Color32::from_rgb(hr, hg, hb));
                let border_col = if is_sel {
                    egui::Color32::from_rgb(250, 204, 21)
                } else {
                    egui::Color32::from_rgb(71, 85, 105)
                };
                painter.rect_stroke(nrect, 6.0, egui::Stroke::new(if is_sel { 2.0_f32 } else { 1.2_f32 }, border_col));
                painter.text(
                    header.min + egui::vec2(8.0, 11.0),
                    egui::Align2::LEFT_CENTER,
                    format!("#{} {}", node.id, node.kind.title()),
                    egui::FontId::proportional(10.0),
                    egui::Color32::WHITE,
                );
                painter.text(
                    nrect.min + egui::vec2(8.0, 42.0),
                    egui::Align2::LEFT_CENTER,
                    node.kind.summary(),
                    egui::FontId::proportional(10.5),
                    egui::Color32::from_rgb(203, 213, 225),
                );
                if !node.kind.is_event() {
                    painter.circle_filled(egui::pos2(nrect.min.x, nrect.min.y + 34.0), 4.5, egui::Color32::from_rgb(248, 250, 252));
                }
                painter.circle_filled(egui::pos2(nrect.max.x, nrect.min.y + 34.0), 4.5, egui::Color32::from_rgb(56, 189, 248));
            }

            // Right: Selected Node Live Parameter Inspector + Generated --!strict Luau Preview
            ui.vertical(|ui| {
                if let Some(sel_id) = self.behavior_selected_node {
                    let mut remove_sel = false;
                    if let Some(node) = self.behavior_graph.nodes.iter_mut().find(|n| n.id == sel_id) {
                        ui.group(|ui| {
                            ui.horizontal(|ui| {
                                ui.strong(format!("Nodo #{sel_id}: {}", node.kind.title()));
                                if ui.small_button("Conectar ->").clicked() {
                                    self.behavior_link_source = Some(sel_id);
                                }
                                if ui.small_button("Borrar").clicked() {
                                    remove_sel = true;
                                }
                            });
                            match &mut node.kind {
                                BehaviorNodeKind::OnInterval { seconds } => {
                                    graph_mutated |= ui.add(egui::Slider::new(seconds, 0.2..=10.0).text("Segundos")).changed();
                                }
                                BehaviorNodeKind::MoveOffset { dx, dy, dz } => {
                                    graph_mutated |= ui.add(egui::Slider::new(dx, -10.0..=10.0).text("dX")).changed();
                                    graph_mutated |= ui.add(egui::Slider::new(dy, -10.0..=10.0).text("dY")).changed();
                                    graph_mutated |= ui.add(egui::Slider::new(dz, -10.0..=10.0).text("dZ")).changed();
                                }
                                BehaviorNodeKind::OrbitMotion { radius, speed } => {
                                    graph_mutated |= ui.add(egui::Slider::new(radius, 0.2..=12.0).text("Radio")).changed();
                                    graph_mutated |= ui.add(egui::Slider::new(speed, 0.2..=8.0).text("Velocidad")).changed();
                                }
                                BehaviorNodeKind::RotateSpin { rx, ry, rz } => {
                                    graph_mutated |= ui.add(egui::Slider::new(rx, -6.0..=6.0).text("Rot X")).changed();
                                    graph_mutated |= ui.add(egui::Slider::new(ry, -6.0..=6.0).text("Rot Y")).changed();
                                    graph_mutated |= ui.add(egui::Slider::new(rz, -6.0..=6.0).text("Rot Z")).changed();
                                }
                                BehaviorNodeKind::PulseScale { base, amp, speed } => {
                                    graph_mutated |= ui.add(egui::Slider::new(base, 0.2..=4.0).text("Base")).changed();
                                    graph_mutated |= ui.add(egui::Slider::new(amp, 0.0..=1.5).text("Amplitud")).changed();
                                    graph_mutated |= ui.add(egui::Slider::new(speed, 0.2..=8.0).text("Velocidad")).changed();
                                }
                                BehaviorNodeKind::RainbowColor { speed } => {
                                    graph_mutated |= ui.add(egui::Slider::new(speed, 0.2..=8.0).text("Velocidad RGB")).changed();
                                }
                                BehaviorNodeKind::PlaySfx { preset } => {
                                    ui.horizontal(|ui| {
                                        ui.label("SFX:");
                                        graph_mutated |= ui.text_edit_singleline(preset).changed();
                                    });
                                }
                                BehaviorNodeKind::SpawnEntity { name, mesh_uri, offset_y } => {
                                    graph_mutated |= ui.text_edit_singleline(name).changed();
                                    graph_mutated |= ui.text_edit_singleline(mesh_uri).changed();
                                    graph_mutated |= ui.add(egui::Slider::new(offset_y, -2.0..=6.0).text("Offset Y")).changed();
                                }
                                BehaviorNodeKind::LogMessage { text } => {
                                    graph_mutated |= ui.text_edit_singleline(text).changed();
                                }
                                _ => {
                                    ui.label("Nodo de evento/condición (sin parámetros extra).");
                                }
                            }
                        });
                    }
                    if remove_sel {
                        self.behavior_graph.remove_node(sel_id);
                        self.behavior_selected_node = None;
                        graph_mutated = true;
                    }
                }
                ui.label(egui::RichText::new("Luau --!strict generado en vivo:").size(11.0).strong());
                egui::ScrollArea::vertical().id_salt("bp_luau_scroll").show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.behavior_luau_preview)
                            .code_editor()
                            .desired_width(f32::INFINITY)
                            .desired_rows(9),
                    );
                });
            });
        });

        if let Some((from, to)) = pending_connect {
            if self.behavior_graph.connect(from, to) {
                graph_mutated = true;
                self.behavior_status = format!("Conectado nodo #{from} -> #{to}");
            }
        }
        if graph_mutated {
            self.behavior_luau_preview = self.behavior_graph.compile_to_luau();
        }
    }

    fn ui_shader_graph(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Material / Shader Graph -> WGSL (naga):");
            if ui.small_button("Lava").clicked() {
                self.shader_graph = ShaderGraph::preset_lava();
                self.shader_wgsl_preview = self.shader_graph.compile_to_wgsl();
                self.shader_validation_status = validate_wgsl_with_naga(&self.shader_wgsl_preview).unwrap_or_else(|e| e);
            }
            if ui.small_button("Holograma").clicked() {
                self.shader_graph = ShaderGraph::preset_hologram();
                self.shader_wgsl_preview = self.shader_graph.compile_to_wgsl();
                self.shader_validation_status = validate_wgsl_with_naga(&self.shader_wgsl_preview).unwrap_or_else(|e| e);
            }
            if ui.small_button("Cristal").clicked() {
                self.shader_graph = ShaderGraph::preset_emerald_crystal();
                self.shader_wgsl_preview = self.shader_graph.compile_to_wgsl();
                self.shader_validation_status = validate_wgsl_with_naga(&self.shader_wgsl_preview).unwrap_or_else(|e| e);
            }
            ui.separator();
            ui.add(egui::TextEdit::singleline(&mut self.shader_prompt).desired_width(180.0).hint_text("Prompt de shader..."));
            if ui.small_button("IA Shader").clicked() {
                self.shader_graph = ShaderGraph::from_prompt(&self.shader_prompt);
                self.shader_wgsl_preview = self.shader_graph.compile_to_wgsl();
                self.shader_validation_status = validate_wgsl_with_naga(&self.shader_wgsl_preview).unwrap_or_else(|e| e);
                self.toast(format!("Grafo '{}' generado y validado con naga", self.shader_graph.name));
            }
            if ui.small_button("⚡ Aplicar Shader en Vivo").clicked() {
                let (col, met, rough) = self.shader_graph.extract_material_preview();
                let uri = self.shader_graph.shader_uri();
                let live_wgsl = self.shader_graph.compile_live_scene_wgsl();
                match validate_wgsl_with_naga(&live_wgsl) {
                    Ok(report) => {
                        self.shader_validation_status = format!("GPU Live: {report}");
                        self.pending_custom_shaders.push((uri.clone(), live_wgsl));
                        let mut applied = false;
                        if let Some(sel) = self.session.selected_entity {
                            let before = self.world.to_scene_document();
                            if let Some(e) = self.world.entity_by_uuid(sel) {
                                if let Ok(mut m) = self.world.ecs.get::<&mut MeshComponent>(e) {
                                    m.base_color = col;
                                    m.metallic = met;
                                    m.roughness = rough;
                                    m.material_uri = Some(uri.clone());
                                    applied = true;
                                }
                            }
                            if applied {
                                let after = self.world.to_scene_document();
                                self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                                    label: format!("Apply Live Shader {uri}"),
                                    before,
                                    after,
                                });
                            }
                        }
                        if applied {
                            self.toast(format!("Shader GPU en vivo '{uri}' compilado y aplicado en el Viewport"));
                        } else {
                            self.toast(format!("Shader '{uri}' compilado en GPU (selecciona una entidad para aplicarlo)"));
                        }
                    }
                    Err(e) => {
                        self.shader_validation_status = e.clone();
                        self.toast(format!("Error WGSL: {e}"));
                    }
                }
            }
            if ui.small_button("Guardar en Vault").clicked() {
                let wgsl = self.shader_graph.compile_to_wgsl();
                let id = format!("vault.shader.{}", self.shader_graph.name.to_lowercase());
                self.vault.register_with_payload(
                    AssetManifest {
                        id: id.clone(),
                        version: "1.0.0".into(),
                        kind: AssetKind::Shader,
                        mode: CapabilityMode::D3,
                        license: "MIT".into(),
                        origin: AssetOrigin::Manual,
                        verified: true,
                        summary: format!("Shader WGSL '{}' validado con naga", self.shader_graph.name),
                        capabilities: vec!["shader".into(), "wgsl".into(), self.shader_graph.name.to_lowercase()],
                        tags: vec!["shader".into(), "material".into(), self.shader_graph.name.to_lowercase()],
                        entry: format!("shaders/{id}.wgsl"),
                        parameters: BTreeMap::new(),
                    },
                    wgsl,
                );
                self.toast(format!("Shader guardado en Luro Vault: {id}"));
            }
        });

        ui.colored_label(egui::Color32::from_rgb(110, 231, 183), &self.shader_validation_status);

        // Interactive Node Canvas + Live WGSL side-by-side
        ui.columns(2, |cols| {
            let canvas_size = egui::vec2(cols[0].available_width(), (cols[0].available_height() - 4.0).max(160.0));
            let (canvas_rect, _) = cols[0].allocate_exact_size(canvas_size, egui::Sense::hover());
            let painter = cols[0].painter_at(canvas_rect);
            painter.rect_filled(canvas_rect, 6.0, egui::Color32::from_rgb(12, 16, 23));

            // Draw subtle dot grid on node canvas
            let mut gx = canvas_rect.min.x + 16.0;
            while gx < canvas_rect.max.x {
                let mut gy = canvas_rect.min.y + 16.0;
                while gy < canvas_rect.max.y {
                    painter.circle_filled(egui::pos2(gx, gy), 1.0_f32, egui::Color32::from_rgba_unmultiplied(100, 120, 150, 50));
                    gy += 24.0;
                }
                gx += 24.0;
            }

            // Draw Bezier wires between linked nodes
            for link in &self.shader_graph.links {
                let from = self.shader_graph.nodes.iter().find(|n| n.id == link.from_node);
                let to = self.shader_graph.nodes.iter().find(|n| n.id == link.to_node);
                if let (Some(a), Some(b)) = (from, to) {
                    let p0 = canvas_rect.min + egui::vec2(a.pos[0] + 128.0, a.pos[1] + 24.0);
                    let p3 = canvas_rect.min + egui::vec2(b.pos[0], b.pos[1] + 24.0);
                    let p1 = p0 + egui::vec2(42.0, 0.0);
                    let p2 = p3 - egui::vec2(42.0, 0.0);
                    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                        [p0, p1, p2, p3],
                        false,
                        egui::Color32::TRANSPARENT,
                        egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(56, 189, 248)),
                    ));
                }
            }

            // Draw draggable interactive nodes!
            let mut graph_changed = false;
            for node in &mut self.shader_graph.nodes {
                let nrect = egui::Rect::from_min_size(canvas_rect.min + egui::vec2(node.pos[0], node.pos[1]), egui::vec2(128.0, 54.0));
                let resp = cols[0].interact(nrect, egui::Id::new(("sg_node", node.id)), egui::Sense::drag());
                if resp.dragged() {
                    node.pos[0] = (node.pos[0] + resp.drag_delta().x).clamp(4.0, 800.0);
                    node.pos[1] = (node.pos[1] + resp.drag_delta().y).clamp(4.0, 400.0);
                }
                let header_col = match node.kind {
                    ShaderNodeKind::PbrOutput { .. } => egui::Color32::from_rgb(16, 145, 92),
                    ShaderNodeKind::ColorConst(_) => egui::Color32::from_rgb(180, 95, 25),
                    ShaderNodeKind::EmissiveBoost { .. } => egui::Color32::from_rgb(147, 51, 234),
                    _ => egui::Color32::from_rgb(24, 96, 152),
                };
                painter.rect_filled(nrect, 6.0, egui::Color32::from_rgb(25, 31, 44));
                painter.rect_stroke(nrect, 6.0, egui::Stroke::new(1.0_f32, header_col));
                let hrect = egui::Rect::from_min_size(nrect.min, egui::vec2(128.0, 18.0));
                painter.rect_filled(hrect, 5.0, header_col);
                painter.text(hrect.center(), egui::Align2::CENTER_CENTER, &node.title, egui::FontId::proportional(11.0), egui::Color32::WHITE);

                let body_pos = nrect.min + egui::vec2(6.0, 22.0);
                let mut child_ui = cols[0].new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(body_pos, egui::vec2(116.0, 28.0))));
                match &mut node.kind {
                    ShaderNodeKind::ColorConst(rgb) => {
                        graph_changed |= child_ui.color_edit_button_rgb(rgb).changed();
                    }
                    ShaderNodeKind::SinWave { frequency, .. } => {
                        graph_changed |= child_ui.add(egui::DragValue::new(frequency).speed(0.2).prefix("Hz:")).changed();
                    }
                    ShaderNodeKind::Fresnel { power } => {
                        graph_changed |= child_ui.add(egui::DragValue::new(power).speed(0.1).prefix("Pow:")).changed();
                    }
                    ShaderNodeKind::EmissiveBoost { strength } => {
                        graph_changed |= child_ui.add(egui::DragValue::new(strength).speed(0.1).prefix("Glow:")).changed();
                    }
                    ShaderNodeKind::PbrOutput { metallic, roughness } => {
                        child_ui.horizontal(|ui| {
                            graph_changed |= ui.add(egui::DragValue::new(metallic).speed(0.05).range(0.0..=1.0).prefix("M:")).changed();
                            graph_changed |= ui.add(egui::DragValue::new(roughness).speed(0.05).range(0.05..=1.0).prefix("R:")).changed();
                        });
                    }
                    _ => {
                        child_ui.label(egui::RichText::new("Auto Input").size(10.0));
                    }
                }
            }
            if graph_changed {
                self.shader_wgsl_preview = self.shader_graph.compile_to_wgsl();
                self.shader_validation_status = validate_wgsl_with_naga(&self.shader_wgsl_preview).unwrap_or_else(|e| e);
            }

            // Right column: Live compiled WGSL output
            egui::ScrollArea::vertical().show(&mut cols[1], |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.shader_wgsl_preview)
                        .code_editor()
                        .desired_width(f32::INFINITY),
                );
            });
        });
    }

    fn ui_animator(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Rig: {} ({} huesos | GPU Skinning)", self.skinned_rig.name, self.skinned_rig.bones.len()));
            ui.separator();
            ui.checkbox(&mut self.anim_playing, "Reproducir");
            ui.add(egui::Slider::new(&mut self.anim_speed, 0.1..=2.5).text("Vel."));
            ui.add(egui::Slider::new(&mut self.anim_blend_duration, 0.02..=0.50).text("Cross-Fade (s)"));
            ui.checkbox(&mut self.anim_foot_ik_enabled, "Foot IK");
            if self.skinned_rig.clips.len() >= 3 && ui.small_button("Probar Slash (F)").clicked() {
                self.anim_clip_idx = 2;
                self.anim_crossfade.transition_to(2, self.anim_blend_duration);
                self.anim_time = 0.0;
                self.anim_playing = true;
                self.anim_attack_timer = self.skinned_rig.clips[2].duration;
            }
            ui.separator();
            ui.label(".glb:");
            ui.add(egui::TextEdit::singleline(&mut self.anim_glb_path).desired_width(175.0));
            if ui.small_button("Cargar").clicked() {
                match SkinnedAsset::load_gltf(&self.anim_glb_path) {
                    Ok(asset) => {
                        self.anim_status = format!(
                            "Cargado '{}' ({} huesos, {} clips | GPU Skinning activo)",
                            asset.name,
                            asset.bones.len(),
                            asset.clips.len()
                        );
                        self.skinned_rig = asset;
                        self.skinned_rig_dirty = true;
                        self.anim_clip_idx = 0;
                        self.anim_time = 0.0;
                        self.toast("Rig .glb animado cargado en GPU Skinning");
                    }
                    Err(e) => self.anim_status = format!("Error: {e}"),
                }
            }
            if ui.small_button("Rig Default").clicked() {
                self.skinned_rig = SkinnedAsset::procedural_rigged_hero();
                self.skinned_rig_dirty = true;
                self.anim_clip_idx = 0;
                self.anim_status = "Rig integrado activo: 6 huesos (GPU Skinning | Idle / Run / HeroSlash)".into();
            }
        });

        ui.columns(2, |cols| {
            // Left: Visual Animation State Machine Graph (Idle <-> Run <-> HeroSlash)
            cols[0].strong("State Machine Visual");
            let sm_size = egui::vec2(cols[0].available_width(), (cols[0].available_height() - 18.0).max(115.0));
            let (sm_rect, _) = cols[0].allocate_exact_size(sm_size, egui::Sense::hover());
            let painter = cols[0].painter_at(sm_rect);
            painter.rect_filled(sm_rect, 6.0, egui::Color32::from_rgb(13, 18, 28));
            painter.rect_stroke(sm_rect, 6.0, egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(45, 58, 78)));

            let clip_count = self.skinned_rig.clips.len();
            let node_w = 104.0_f32;
            let node_h = 34.0_f32;
            let positions = [
                sm_rect.min + egui::vec2(16.0, 26.0),
                sm_rect.min + egui::vec2((sm_rect.width() * 0.5 - node_w * 0.5).max(132.0), 26.0),
                sm_rect.min + egui::vec2((sm_rect.width() * 0.34).max(80.0), (sm_rect.height() - node_h - 14.0).max(74.0)),
            ];

            // Draw transition wires between states
            if clip_count >= 2 {
                let p0 = positions[0] + egui::vec2(node_w, node_h * 0.5);
                let p1 = positions[1] + egui::vec2(0.0, node_h * 0.5);
                painter.line_segment([p0, p1], egui::Stroke::new(1.8_f32, egui::Color32::from_rgb(56, 189, 248)));
                painter.text(
                    egui::pos2((p0.x + p1.x) * 0.5, p0.y - 10.0),
                    egui::Align2::CENTER_CENTER,
                    "speed > 0.1",
                    egui::FontId::proportional(9.5),
                    egui::Color32::from_rgb(148, 163, 184),
                );
            }
            if clip_count >= 3 {
                let p0 = positions[0] + egui::vec2(node_w * 0.5, node_h);
                let p1 = positions[1] + egui::vec2(node_w * 0.5, node_h);
                let p2 = positions[2] + egui::vec2(node_w * 0.5, 0.0);
                painter.line_segment([p0, p2], egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(251, 191, 36)));
                painter.line_segment([p1, p2], egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(251, 191, 36)));
                painter.text(
                    egui::pos2(p2.x + 48.0, (p0.y + p2.y) * 0.5),
                    egui::Align2::CENTER_CENTER,
                    "F / Slash",
                    egui::FontId::proportional(9.5),
                    egui::Color32::from_rgb(251, 191, 36),
                );
            }

            for (idx, clip) in self.skinned_rig.clips.iter().take(3).enumerate() {
                let nr = egui::Rect::from_min_size(positions[idx], egui::vec2(node_w, node_h));
                let active = self.anim_clip_idx == idx;
                let fill = if active {
                    egui::Color32::from_rgb(16, 132, 86)
                } else {
                    egui::Color32::from_rgb(28, 36, 52)
                };
                painter.rect_filled(nr, 6.0, fill);
                painter.rect_stroke(
                    nr,
                    6.0,
                    egui::Stroke::new(
                        if active { 2.0_f32 } else { 1.0_f32 },
                        if active {
                            egui::Color32::from_rgb(110, 231, 183)
                        } else {
                            egui::Color32::from_rgb(80, 96, 120)
                        },
                    ),
                );
                painter.text(
                    nr.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{} ({:.1}s)", clip.name, clip.duration),
                    egui::FontId::proportional(11.0),
                    egui::Color32::WHITE,
                );
                let resp = cols[0].interact(nr, egui::Id::new(("sm_state", idx)), egui::Sense::click());
                if resp.clicked() {
                    self.anim_clip_idx = idx;
                    self.anim_crossfade.transition_to(idx, self.anim_blend_duration);
                    self.anim_time = 0.0;
                }
            }

            // Right: Interactive Keyframe Timeline Scrubber per Bone
            let dur = self.skinned_rig.clips.get(self.anim_clip_idx).map(|c| c.duration).unwrap_or(1.0).max(0.05);
            cols[1].horizontal(|ui| {
                ui.strong(format!("🎞 Timeline ({:.2}s / {:.2}s)", self.anim_time, dur));
                ui.colored_label(egui::Color32::from_rgb(110, 231, 183), &self.anim_status);
            });
            let tl_size = egui::vec2(cols[1].available_width(), (cols[1].available_height() - 18.0).max(115.0));
            let (tl_rect, tl_resp) = cols[1].allocate_exact_size(tl_size, egui::Sense::click_and_drag());
            let tp = cols[1].painter_at(tl_rect);
            tp.rect_filled(tl_rect, 6.0, egui::Color32::from_rgb(12, 16, 24));
            let label_w = 72.0_f32;
            let track_x0 = tl_rect.min.x + label_w;
            let track_w = (tl_rect.width() - label_w - 8.0).max(40.0);

            if tl_resp.clicked() || tl_resp.dragged() {
                if let Some(pos) = tl_resp.interact_pointer_pos() {
                    let norm = ((pos.x - track_x0) / track_w).clamp(0.0, 1.0);
                    self.anim_time = norm * dur;
                }
            }

            let row_h = (tl_rect.height() / self.skinned_rig.bones.len().max(1) as f32).clamp(16.0, 24.0);
            for (b_idx, bone) in self.skinned_rig.bones.iter().enumerate() {
                let y = tl_rect.min.y + b_idx as f32 * row_h;
                if y + row_h > tl_rect.max.y + 2.0 {
                    break;
                }
                let row_bg = if b_idx % 2 == 0 {
                    egui::Color32::from_rgb(18, 24, 34)
                } else {
                    egui::Color32::from_rgb(14, 19, 28)
                };
                tp.rect_filled(
                    egui::Rect::from_min_size(egui::pos2(tl_rect.min.x, y), egui::vec2(tl_rect.width(), row_h)),
                    0.0,
                    row_bg,
                );
                tp.text(
                    egui::pos2(tl_rect.min.x + 6.0, y + row_h * 0.5),
                    egui::Align2::LEFT_CENTER,
                    &bone.name,
                    egui::FontId::proportional(10.5),
                    egui::Color32::from_rgb(203, 213, 225),
                );
                if let Some(clip) = self.skinned_rig.clips.get(self.anim_clip_idx) {
                    for ch in clip.channels.iter().filter(|c| c.bone_index == b_idx) {
                        for &kt in &ch.times {
                            let kx = track_x0 + (kt / dur).clamp(0.0, 1.0) * track_w;
                            let ky = y + row_h * 0.5;
                            let d = 4.0;
                            tp.add(egui::Shape::convex_polygon(
                                vec![
                                    egui::pos2(kx, ky - d),
                                    egui::pos2(kx + d, ky),
                                    egui::pos2(kx, ky + d),
                                    egui::pos2(kx - d, ky),
                                ],
                                egui::Color32::from_rgb(250, 204, 21),
                                egui::Stroke::NONE,
                            ));
                        }
                    }
                }
            }

            // Red draggable playhead line
            let ph_x = track_x0 + (self.anim_time / dur).clamp(0.0, 1.0) * track_w;
            tp.line_segment(
                [egui::pos2(ph_x, tl_rect.min.y), egui::pos2(ph_x, tl_rect.max.y)],
                egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(244, 63, 94)),
            );
        });

        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Secuenciador Cinemático (Cámara + FOV + Clima + Subtítulos):");
            if ui.small_button("Preset: Boss Reveal").clicked() {
                self.world.cinematic_track = Some(CinematicTrack::preset_boss_reveal());
                self.cinematic_time = 0.0;
                self.toast("Cinemática 'BossTitanReveal' cargada en la escena");
            }
            if ui.small_button("Preset: Valle Aéreo").clicked() {
                self.world.cinematic_track = Some(CinematicTrack::preset_valley_pan());
                self.cinematic_time = 0.0;
                self.toast("Cinemática 'EmeraldValleyIntro' cargada");
            }
            if ui.small_button("+ Capturar Keyframe Cámara").clicked() {
                let track = self
                    .world
                    .cinematic_track
                    .get_or_insert_with(|| CinematicTrack {
                        name: "CustomCutscene".into(),
                        autoplay_on_enter: true,
                        keyframes: Vec::new(),
                    });
                let next_t = if track.keyframes.is_empty() {
                    0.0
                } else {
                    track.duration() + 2.0
                };
                track.keyframes.push(CinematicKeyframe {
                    time: next_t,
                    camera_pos: self.camera.position.to_array(),
                    camera_target: self.camera.target.to_array(),
                    fov_degrees: self.camera.fov_degrees,
                    weather: Some(self.world.environment.weather),
                    subtitle: format!("Toma #{}: Nueva escena", track.keyframes.len() + 1),
                });
                self.toast(format!("Keyframe de cámara capturado en {next_t:.1}s"));
            }
            if let Some(track) = &mut self.world.cinematic_track {
                ui.checkbox(&mut track.autoplay_on_enter, "Autoplay al entrar");
                let dur = track.duration().max(0.1);
                if self.cinematic_playing {
                    if ui.small_button("⏹ Detener").clicked() {
                        self.cinematic_playing = false;
                        self.cinematic_subtitle = None;
                    }
                } else if ui.small_button("▶ Previsualizar").clicked() {
                    self.cinematic_playing = true;
                    self.cinematic_time = 0.0;
                }
                if ui.add(egui::Slider::new(&mut self.cinematic_time, 0.0..=dur).text("Tiempo (s)")).changed() {
                    if let Some(s) = track.sample(self.cinematic_time) {
                        self.camera.position = Vec3::from_array(s.camera_pos);
                        self.camera.target = Vec3::from_array(s.camera_target);
                        self.camera.fov_degrees = s.fov_degrees;
                        self.cinematic_subtitle = if s.subtitle.is_empty() { None } else { Some(s.subtitle) };
                    }
                }
                ui.label(format!("{} keyframes ({:.1}s)", track.keyframes.len(), dur));
            }
        });
    }

    fn ui_multimodal_ai(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Backend Multimodal:");
            ui.selectable_value(&mut self.mm_config.backend, MultimodalBackend::ProceduralZeroCost, "⚡ Sintetizador PBR ($0)");
            ui.selectable_value(&mut self.mm_config.backend, MultimodalBackend::ComfyUiLocal, "🖥 ComfyUI Local");
            ui.selectable_value(&mut self.mm_config.backend, MultimodalBackend::OpenAiImagesByok, "☁ OpenAI Images BYOK");
            if self.mm_config.backend == MultimodalBackend::ComfyUiLocal {
                ui.add(egui::TextEdit::singleline(&mut self.mm_config.comfyui_url).desired_width(170.0));
            } else if self.mm_config.backend == MultimodalBackend::OpenAiImagesByok {
                ui.add(egui::TextEdit::singleline(&mut self.mm_config.api_key).password(true).desired_width(160.0));
            }
        });
        ui.separator();

        // 1. PBR Albedo + Normal Map generator (Resolve-Before-Generate -> Luro Vault!)
        ui.horizontal(|ui| {
            ui.strong("Textura PBR (Albedo + Normal):");
            ui.add(egui::TextEdit::singleline(&mut self.mm_pbr_prompt).desired_width(280.0));
            if ui.button("🎨 Generar / Reutilizar PBR").clicked() {
                match generate_or_reuse_pbr_texture(&self.mm_pbr_prompt, &self.mm_config, &mut self.vault) {
                    Ok(mat) => {
                        self.pending_pbr_uploads.push((mat.vault_id.clone(), mat.albedo_path.clone(), mat.normal_path.clone()));
                        if let Some(sel) = self.session.selected_entity {
                            if let Some(e) = self.world.entity_by_uuid(sel) {
                                if let Ok(mut mesh) = self.world.ecs.get::<&mut MeshComponent>(e) {
                                    mesh.material_uri = Some(mat.vault_id.clone());
                                    mesh.base_color = [1.0, 1.0, 1.0, 1.0];
                                }
                            }
                        }
                        self.mm_status = format!("✅ {} → {} (aplicado a entidad seleccionada)", mat.vault_id, mat.summary);
                        self.toast(if mat.reused_from_vault { "Textura PBR reutilizada del Vault (0 costo)" } else { "Textura PBR generada y guardada en Vault" });
                    }
                    Err(e) => self.mm_status = format!("❌ {e}"),
                }
            }
        });

        // 2. 3D Asset generator
        ui.horizontal(|ui| {
            ui.strong("Asset 3D / Prefab por Prompt:");
            ui.add(egui::TextEdit::singleline(&mut self.mm_model_prompt).desired_width(280.0));
            if ui.button("🧊 Generar y Colocar en Escena").clicked() {
                let (name, uri) = pick_mesh_for_3d_prompt(&self.mm_model_prompt, self.world.mode);
                self.spawn_asset(name, uri, [1.0, 1.0, 1.0, 1.0], 0.0, false, None);
                self.mm_status = format!("✅ Colocado '{}' ({}) reutilizando geometría estilizada + Vault", name, uri);
            }
        });

        if !self.mm_status.is_empty() {
            ui.colored_label(egui::Color32::from_rgb(110, 231, 183), &self.mm_status);
        }
    }

    fn ui_assets(&mut self, ui: &mut egui::Ui, render_state: Option<&eframe::egui_wgpu::RenderState>) {
        // --- Unreal-5 Content Drawer Top Toolbar ---
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.asset_filter)
                    .desired_width(145.0)
                    .hint_text("Filtrar assets..."),
            );
            ui.separator();
            ui.label(".glb:");
            ui.add(egui::TextEdit::singleline(&mut self.import_glb_path).desired_width(155.0));
            let glb_btn = ui.add(egui::Button::new("+ Colocar .glb").sense(egui::Sense::click_and_drag()));
            if glb_btn.clicked() {
                let p = self.import_glb_path.clone();
                self.spawn_asset("GltfModel", &p, [1.0, 1.0, 1.0, 1.0], 0.0, false, None);
            }
            if glb_btn.drag_started() {
                let p = self.import_glb_path.clone();
                self.dragging_asset = Some(DragAssetPayload::GltfFile {
                    name: "GltfModel".into(),
                    path: p,
                });
            }
            ui.separator();
            ui.add(
                egui::TextEdit::singleline(&mut self.prefab_name_input)
                    .desired_width(110.0)
                    .hint_text("Nombre prefab"),
            );
            if ui.small_button("Guardar Prefab").clicked() {
                self.save_selected_as_prefab();
            }
            if ui.small_button("Refrescar").on_hover_text("Refrescar prefabs, materiales .lmat y .glb locales").clicked() {
                self.saved_prefabs = scan_prefabs_dir();
                self.saved_materials = scan_materials_dir();
                self.saved_glb_models = scan_glb_models_dir();
            }
            ui.label(
                egui::RichText::new("Arrastra tarjetas al Viewport o suelta .glb / .hdr / .lmat / .lprefab / .lscene desde Windows")
                    .size(10.5)
                    .color(egui::Color32::from_rgb(138, 152, 176)),
            );
        });
        ui.add_space(6.0);

        let filter = self.asset_filter.trim().to_lowercase();
        let card_w = 96.0_f32;
        let card_h = 104.0_f32;

        // Pre-warm GPU 3D thumbnails once (cached in VRAM -> 0 cost per frame!)
        let builtins: &[(&str, &str, &str, f32, bool, Option<&str>, [f32; 4], egui::Color32, &str)] = &[
            ("Héroe", "Hero", "builtin://hero", 0.85, false, None, [1.0, 1.0, 1.0, 1.0], egui::Color32::from_rgb(56, 189, 248), "RIG"),
            ("Pino", "PineTree", "builtin://pine_tree", 0.0, false, None, [1.0, 1.0, 1.0, 1.0], egui::Color32::from_rgb(52, 211, 153), "PROP"),
            ("Casa", "Cottage", "builtin://house", 0.0, false, None, [1.0, 1.0, 1.0, 1.0], egui::Color32::from_rgb(245, 158, 11), "ARCH"),
            ("Torre", "WatchTower", "builtin://tower", 0.0, false, None, [1.0, 1.0, 1.0, 1.0], egui::Color32::from_rgb(245, 158, 11), "ARCH"),
            ("Portal", "RuinPortal", "builtin://ruin_arch", 0.0, false, None, [1.0, 1.0, 1.0, 1.0], egui::Color32::from_rgb(245, 158, 11), "ARCH"),
            ("Cristal", "Crystal", "builtin://crystal", 0.45, false, Some("Collectible"), [0.42, 0.94, 1.0, 1.0], egui::Color32::from_rgb(168, 85, 247), "VFX"),
            ("Centinela", "Sentinel", "builtin://sentinel", 1.25, false, Some("Enemy"), [1.0, 1.0, 1.0, 1.0], egui::Color32::from_rgb(244, 63, 94), "NPC"),
            ("Cofre", "Chest", "builtin://chest", 0.0, false, Some("Collectible"), [1.0, 1.0, 1.0, 1.0], egui::Color32::from_rgb(250, 204, 21), "LOOT"),
            ("Roca", "Boulder", "builtin://rock", 0.0, false, None, [0.88, 0.90, 0.94, 1.0], egui::Color32::from_rgb(148, 163, 184), "PROP"),
            ("Caja", "WoodCrate", "builtin://crate_wood", 1.2, true, None, [1.0, 1.0, 1.0, 1.0], egui::Color32::from_rgb(217, 119, 6), "PHYS"),
            ("Agua", "WaterLagoon", "builtin://water", 0.12, false, None, [0.20, 0.72, 0.88, 0.88], egui::Color32::from_rgb(14, 165, 233), "MAT"),
            ("Luz", "PointLight", "point_light", 2.8, false, None, [1.0, 0.82, 0.32, 1.0], egui::Color32::from_rgb(251, 191, 36), "LIGHT"),
            ("Sprite 2D", "Sprite2D", "sprite2d", 0.0, false, None, [1.0, 1.0, 1.0, 1.0], egui::Color32::from_rgb(99, 102, 241), "2D"),
        ];

        let mut thumb_ids: HashMap<String, egui::TextureId> = HashMap::new();
        if let Some(rs) = render_state {
            for &(_, _, uri, _, _, _, col, _, _) in builtins {
                let preview_mesh = match uri {
                    "point_light" => "builtin://sphere",
                    "sprite2d" => "builtin://cube",
                    other => other,
                };
                let tid = self.ensure_asset_thumbnail(rs, uri, preview_mesh, col);
                thumb_ids.insert(uri.to_string(), tid);
            }
            let glbs = self.saved_glb_models.clone();
            for (_, path) in glbs {
                let tid = self.ensure_asset_thumbnail(rs, &path, &path, [1.0, 1.0, 1.0, 1.0]);
                thumb_ids.insert(path, tid);
            }
        }

        // Helper to draw one Unreal-5-style Content Browser card with GPU 3D preview thumbnail
        let draw_card = |ui: &mut egui::Ui,
                         title: &str,
                         badge: &str,
                         accent: egui::Color32,
                         thumb: Option<egui::TextureId>,
                         fallback_icon: &str|
         -> egui::Response {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(card_w, card_h), egui::Sense::click_and_drag());
            let hovered = resp.hovered();
            let p = ui.painter();
            p.rect_filled(
                rect,
                6.0,
                if hovered {
                    egui::Color32::from_rgb(30, 38, 54)
                } else {
                    egui::Color32::from_rgb(20, 25, 36)
                },
            );
            p.rect_stroke(
                rect,
                6.0,
                egui::Stroke::new(
                    if hovered { 1.5_f32 } else { 1.0_f32 },
                    if hovered { egui::Color32::from_rgb(56, 189, 248) } else { egui::Color32::from_rgb(38, 47, 66) },
                ),
            );

            let thumb_rect = egui::Rect::from_min_size(rect.min + egui::vec2(4.0, 4.0), egui::vec2(card_w - 8.0, 68.0));
            if let Some(tex_id) = thumb {
                p.image(
                    tex_id,
                    thumb_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            } else {
                p.rect_filled(thumb_rect, 4.0, egui::Color32::from_rgb(15, 20, 30));
                p.text(
                    thumb_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    fallback_icon,
                    egui::FontId::proportional(24.0),
                    accent,
                );
            }

            // Colored asset-type accent bar (Unreal Content Drawer signature!)
            let bar_rect = egui::Rect::from_min_size(egui::pos2(rect.min.x + 4.0, thumb_rect.max.y + 1.0), egui::vec2(card_w - 8.0, 2.5));
            p.rect_filled(bar_rect, 1.0, accent);

            // Small corner type badge
            let badge_rect = egui::Rect::from_min_size(thumb_rect.min + egui::vec2(3.0, 3.0), egui::vec2(36.0, 14.0));
            p.rect_filled(badge_rect, 3.0, egui::Color32::from_rgba_unmultiplied(11, 15, 22, 200));
            p.text(
                badge_rect.center(),
                egui::Align2::CENTER_CENTER,
                badge,
                egui::FontId::proportional(8.5),
                accent,
            );

            // Title text below bar
            p.text(
                egui::pos2(rect.center().x, bar_rect.max.y + 13.0),
                egui::Align2::CENTER_CENTER,
                title,
                egui::FontId::proportional(11.0),
                egui::Color32::from_rgb(228, 234, 244),
            );
            resp
        };

        // Unified horizontal/wrapped GPU Content Drawer Grid
        egui::ScrollArea::horizontal().id_salt("gpu_content_drawer").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;

                // 1. User Prefabs (.lprefab)
                let prefabs = self.saved_prefabs.clone();
                for (name, path) in prefabs {
                    if !filter.is_empty() && !name.to_lowercase().contains(&filter) {
                        continue;
                    }
                    let resp = draw_card(ui, &name, "PREFAB", egui::Color32::from_rgb(52, 211, 153), None, "PFB");
                    if resp.clicked() {
                        let pos = Vec3::new(self.camera.target.x, 0.0, self.camera.target.z);
                        self.instantiate_prefab_from_path(&path, pos);
                    }
                    if resp.drag_started() {
                        self.dragging_asset = Some(DragAssetPayload::PrefabFile { name, path });
                    }
                }

                // 1.5. Reusable PBR Materials (.lmat)
                let mats = self.saved_materials.clone();
                for (name, path, tint) in mats {
                    if !filter.is_empty() && !name.to_lowercase().contains(&filter) && !"material".contains(&filter) {
                        continue;
                    }
                    let swatch = rgba_to_color32(tint);
                    let resp = draw_card(ui, &name, "LMAT", swatch, None, "MAT");
                    if resp.clicked() {
                        self.apply_material_lmat_to_selected(&path);
                    }
                    resp.on_hover_text("Clic para aplicar este material PBR (.lmat) a la entidad seleccionada");
                }

                // 2. Local .glb / .gltf Models (with real GPU 3D thumbnails!)
                let glbs = self.saved_glb_models.clone();
                for (name, path) in glbs {
                    if !filter.is_empty() && !name.to_lowercase().contains(&filter) {
                        continue;
                    }
                    let thumb = thumb_ids.get(&path).copied();
                    let resp = draw_card(ui, &name, "GLB", egui::Color32::from_rgb(251, 191, 36), thumb, "GLB");
                    if resp.clicked() {
                        self.spawn_asset(&name, &path, [1.0, 1.0, 1.0, 1.0], 0.0, false, None);
                    }
                    if resp.drag_started() {
                        self.dragging_asset = Some(DragAssetPayload::GltfFile { name, path });
                    }
                }

                // 3. Built-in 3D/2D Studio Assets (with real GPU 3D thumbnails!)
                for &(label, name, uri, y, dynamic, tag, col, accent, badge) in builtins {
                    if !filter.is_empty()
                        && !label.to_lowercase().contains(&filter)
                        && !name.to_lowercase().contains(&filter)
                        && !badge.to_lowercase().contains(&filter)
                    {
                        continue;
                    }
                    let thumb = thumb_ids.get(uri).copied();
                    let resp = draw_card(ui, label, badge, accent, thumb, badge);
                    if resp.clicked() {
                        self.spawn_asset(name, uri, col, y, dynamic, tag);
                    }
                    if resp.drag_started() {
                        self.dragging_asset = Some(DragAssetPayload::Builtin {
                            name: name.to_string(),
                            mesh_uri: uri.to_string(),
                            color: col,
                            y_offset: y,
                            dynamic,
                            tag: tag.map(ToString::to_string),
                        });
                    }
                }
            });
        });
    }

    fn ui_designer(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.world.ui_canvas.enabled, "Canvas Activo en Play Mode");
            ui.separator();
            egui::ComboBox::from_id_salt("ui_device_preview")
                .selected_text(self.ui_preview_device.label())
                .show_ui(ui, |ui| {
                    for &dev in UiPreviewDevice::all() {
                        ui.selectable_value(&mut self.ui_preview_device, dev, dev.label());
                    }
                });
            ui.separator();
            if ui.small_button("+ Panel").clicked() {
                let w = UiWidget::new(
                    format!("Panel_{}", self.world.ui_canvas.widgets.len() + 1),
                    UiAnchor::Center,
                    [0.0, 0.0],
                    [260.0, 140.0],
                    UiWidgetKind::Panel,
                );
                self.selected_ui_widget = Some(w.id);
                self.world.ui_canvas.widgets.push(w);
            }
            if ui.small_button("+ Texto").clicked() {
                let w = UiWidget::new(
                    format!("Label_{}", self.world.ui_canvas.widgets.len() + 1),
                    UiAnchor::TopCenter,
                    [0.0, 22.0],
                    [220.0, 34.0],
                    UiWidgetKind::Label {
                        text: "LURO ENGINE".into(),
                        font_size: 18.0,
                    },
                );
                self.selected_ui_widget = Some(w.id);
                self.world.ui_canvas.widgets.push(w);
            }
            if ui.small_button("+ Botón").clicked() {
                let w = UiWidget::new(
                    format!("Button_{}", self.world.ui_canvas.widgets.len() + 1),
                    UiAnchor::BottomCenter,
                    [0.0, -28.0],
                    [160.0, 42.0],
                    UiWidgetKind::Button {
                        label: "ACCIÓN".into(),
                        action: "jump".into(),
                    },
                );
                self.selected_ui_widget = Some(w.id);
                self.world.ui_canvas.widgets.push(w);
            }
            if ui.small_button("+ Barra HP").clicked() {
                let w = UiWidget::new(
                    format!("HealthBar_{}", self.world.ui_canvas.widgets.len() + 1),
                    UiAnchor::TopLeft,
                    [20.0, 62.0],
                    [220.0, 28.0],
                    UiWidgetKind::ProgressBar {
                        label: "MANA".into(),
                        value: 75.0,
                        max_value: 100.0,
                        fill_color: [0.22, 0.58, 0.96, 1.0],
                    },
                );
                self.selected_ui_widget = Some(w.id);
                self.world.ui_canvas.widgets.push(w);
            }
            if ui.small_button("+ Joystick").clicked() {
                let w = UiWidget::new(
                    "TouchJoystick",
                    UiAnchor::BottomLeft,
                    [28.0, -28.0],
                    [120.0, 120.0],
                    UiWidgetKind::TouchJoystick {
                        radius: 52.0,
                        action_axis: "move".into(),
                    },
                );
                self.selected_ui_widget = Some(w.id);
                self.world.ui_canvas.widgets.push(w);
            }
            if ui.small_button("+ Touch Btn").clicked() {
                let w = UiWidget::new(
                    "TouchJump",
                    UiAnchor::BottomRight,
                    [-28.0, -28.0],
                    [88.0, 88.0],
                    UiWidgetKind::TouchButton {
                        label: "JUMP".into(),
                        action: "jump".into(),
                    },
                );
                self.selected_ui_widget = Some(w.id);
                self.world.ui_canvas.widgets.push(w);
            }
            if ui.small_button("↺ HUD Base").clicked() {
                self.world.ui_canvas = UiCanvas::default_hud();
                self.selected_ui_widget = self.world.ui_canvas.widgets.first().map(|w| w.id);
            }
        });
        ui.separator();

        let total_avail = ui.available_size();
        let inspector_w = 275.0_f32.min(total_avail.x * 0.42);
        let canvas_area_w = (total_avail.x - inspector_w - 14.0).max(180.0);
        let area_h = total_avail.y.max(140.0);

        ui.horizontal_top(|ui| {
            // Left: WYSIWYG Device Resolution Canvas (click & drag widgets live!)
            ui.vertical(|ui| {
                let [dev_w, dev_h] = self.ui_preview_device.resolution();
                let aspect = dev_w / dev_h.max(1.0);
                let mut preview_w = canvas_area_w - 8.0;
                let mut preview_h = preview_w / aspect;
                if preview_h > area_h - 8.0 {
                    preview_h = (area_h - 8.0).max(110.0);
                    preview_w = (preview_h * aspect).min(canvas_area_w - 8.0);
                }

                let (frame_rect, response) = ui.allocate_exact_size(
                    egui::vec2(preview_w, preview_h),
                    egui::Sense::click_and_drag(),
                );
                let painter = ui.painter_at(frame_rect);
                painter.rect_filled(frame_rect, 6.0, egui::Color32::from_rgb(16, 22, 34));
                painter.rect_stroke(
                    frame_rect,
                    6.0,
                    egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(71, 85, 105)),
                );
                // Safe-area dashed guide
                painter.rect_stroke(
                    frame_rect.shrink(8.0),
                    4.0,
                    egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(148, 163, 184, 55)),
                );
                painter.text(
                    frame_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    format!(
                        "{}  ({:.0}×{:.0})",
                        self.ui_preview_device.label(),
                        dev_w,
                        dev_h
                    ),
                    egui::FontId::proportional(11.5),
                    egui::Color32::from_rgba_unmultiplied(148, 163, 184, 90),
                );

                let ref_res = self.world.ui_canvas.reference_resolution;
                let scale_factor = (preview_w / ref_res[0]).min(preview_h / ref_res[1]).max(0.05);

                // Pick widget on press
                if response.clicked() || response.drag_started() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let mut hit = None;
                        for w in self.world.ui_canvas.widgets.iter().rev() {
                            if !w.visible {
                                continue;
                            }
                            let [wx, wy, ww, wh] = w.resolve_rect(preview_w, preview_h, ref_res);
                            let wr = egui::Rect::from_min_size(
                                frame_rect.min + egui::vec2(wx, wy),
                                egui::vec2(ww, wh),
                            );
                            if wr.contains(pos) {
                                hit = Some(w.id);
                                break;
                            }
                        }
                        self.selected_ui_widget = hit;
                    }
                }

                // Drag selected widget directly inside the WYSIWYG canvas!
                if response.dragged() {
                    let delta = response.drag_delta();
                    if let Some(sel_id) = self.selected_ui_widget {
                        if let Some(w) = self.world.ui_canvas.widgets.iter_mut().find(|w| w.id == sel_id) {
                            w.offset[0] += delta.x / scale_factor;
                            w.offset[1] += delta.y / scale_factor;
                        }
                    }
                }

                for w in &self.world.ui_canvas.widgets {
                    if !w.visible {
                        continue;
                    }
                    let [wx, wy, ww, wh] = w.resolve_rect(preview_w, preview_h, ref_res);
                    let wr = egui::Rect::from_min_size(
                        frame_rect.min + egui::vec2(wx, wy),
                        egui::vec2(ww, wh),
                    );
                    let is_sel = self.selected_ui_widget == Some(w.id);
                    draw_ui_widget_visual(&painter, wr, w, is_sel, None);
                }
            });

            ui.separator();

            // Right: Widget list & property inspector
            ui.vertical(|ui| {
                ui.set_width(inspector_w);
                egui::ScrollArea::vertical().max_height(area_h).show(ui, |ui| {
                    ui.strong(format!("Widgets ({})", self.world.ui_canvas.widgets.len()));
                    let widget_names: Vec<(uuid::Uuid, String, bool)> = self
                        .world
                        .ui_canvas
                        .widgets
                        .iter()
                        .map(|w| (w.id, w.name.clone(), w.visible))
                        .collect();
                    for (id, name, vis) in widget_names {
                        let sel = self.selected_ui_widget == Some(id);
                        let prefix = if vis { "👁" } else { "🚫" };
                        if ui.selectable_label(sel, format!("{prefix} {name}")).clicked() {
                            self.selected_ui_widget = Some(id);
                        }
                    }

                    if let Some(sel_id) = self.selected_ui_widget {
                        ui.separator();
                        let mut remove_sel = false;
                        if let Some(w) = self.world.ui_canvas.widgets.iter_mut().find(|w| w.id == sel_id) {
                            ui.horizontal(|ui| {
                                ui.label("Nombre:");
                                ui.text_edit_singleline(&mut w.name);
                            });
                            ui.checkbox(&mut w.visible, "Visible");
                            egui::ComboBox::from_id_salt("ui_anchor_combo")
                                .selected_text(format!("{:?}", w.anchor))
                                .show_ui(ui, |ui| {
                                    for &a in UiAnchor::all() {
                                        ui.selectable_value(&mut w.anchor, a, format!("{a:?}"));
                                    }
                                });
                            ui.horizontal(|ui| {
                                ui.label("Offset:");
                                ui.add(egui::DragValue::new(&mut w.offset[0]).prefix("X:").speed(1.0));
                                ui.add(egui::DragValue::new(&mut w.offset[1]).prefix("Y:").speed(1.0));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Tamaño:");
                                ui.add(egui::DragValue::new(&mut w.size[0]).prefix("W:").range(20.0..=1200.0));
                                ui.add(egui::DragValue::new(&mut w.size[1]).prefix("H:").range(16.0..=800.0));
                            });
                            ui.horizontal(|ui| {
                                ui.label("Fondo:");
                                ui.color_edit_button_rgba_unmultiplied(&mut w.bg_color);
                                ui.label("Texto:");
                                ui.color_edit_button_rgba_unmultiplied(&mut w.text_color);
                            });

                            match &mut w.kind {
                                UiWidgetKind::Panel => {}
                                UiWidgetKind::Label { text, font_size } => {
                                    ui.horizontal(|ui| {
                                        ui.label("Texto:");
                                        ui.text_edit_singleline(text);
                                    });
                                    ui.add(egui::Slider::new(font_size, 10.0..=48.0).text("Tamaño"));
                                }
                                UiWidgetKind::Button { label, action }
                                | UiWidgetKind::TouchButton { label, action } => {
                                    ui.horizontal(|ui| {
                                        ui.label("Etiqueta:");
                                        ui.text_edit_singleline(label);
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label("Acción:");
                                        ui.text_edit_singleline(action);
                                    });
                                }
                                UiWidgetKind::ProgressBar { label, value, max_value, fill_color } => {
                                    ui.horizontal(|ui| {
                                        ui.label("Etiqueta:");
                                        ui.text_edit_singleline(label);
                                    });
                                    ui.add(egui::Slider::new(value, 0.0..=(*max_value).max(1.0)).text("Valor"));
                                    ui.add(egui::DragValue::new(max_value).prefix("Max:").range(1.0..=10000.0));
                                    ui.horizontal(|ui| {
                                        ui.label("Relleno:");
                                        ui.color_edit_button_rgba_unmultiplied(fill_color);
                                    });
                                }
                                UiWidgetKind::TouchJoystick { radius, action_axis } => {
                                    ui.add(egui::Slider::new(radius, 24.0..=120.0).text("Radio"));
                                    ui.horizontal(|ui| {
                                        ui.label("Eje:");
                                        ui.text_edit_singleline(action_axis);
                                    });
                                }
                            }
                            if ui.small_button("🗑 Eliminar Widget").clicked() {
                                remove_sel = true;
                            }
                        }
                        if remove_sel {
                            self.world.ui_canvas.widgets.retain(|w| w.id != sel_id);
                            self.selected_ui_widget = None;
                        }
                    }
                });
            });
        });
    }

    fn ui_luau_editor(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Script:");
            ui.add(egui::TextEdit::singleline(&mut self.luau_script_name).desired_width(180.0));
            if ui.button("Validar y Adjuntar").clicked() {
                match self.scripts.register_script(&self.luau_script_name, &self.luau_code) {
                    Ok(()) => {
                        let name = self.luau_script_name.clone();
                        self.attach_script_to_selected(&name);
                        self.luau_status = format!("[OK] '{}' válido (--!strict)", name);
                    }
                    Err(e) => self.luau_status = format!("[Error] {e}"),
                }
            }
            ui.separator();
            ui.label(egui::RichText::new("Snippets:").size(11.0).color(egui::Color32::from_rgb(148, 163, 184)));
            if ui.small_button("Orbiter").clicked() {
                self.luau_script_name = "scripts/orbiter.luau".into();
                self.luau_code = "--!strict\n-- Movimiento orbital suave\nfunction on_update(dt: number)\n    move(math.cos(pos_x + dt) * 0.8 * dt, 0.0, math.sin(pos_z + dt) * 0.8 * dt)\nend\n".into();
            }
            if ui.small_button("Flotar").clicked() {
                self.luau_script_name = "scripts/hover_bob.luau".into();
                self.luau_code = "--!strict\n-- Levitacion vertical sinusoidal\nlocal t = 0.0\nfunction on_update(dt: number)\n    t = t + dt * 2.5\n    move(0.0, math.sin(t) * 0.6 * dt, 0.0)\nend\n".into();
            }
            if ui.small_button("Plataforma").clicked() {
                self.luau_script_name = "scripts/moving_platform.luau".into();
                self.luau_code = "--!strict\n-- Plataforma movil lateral\nlocal t = 0.0\nfunction on_update(dt: number)\n    t = t + dt\n    move(math.cos(t * 1.4) * 2.2 * dt, 0.0, 0.0)\nend\n".into();
            }
            ui.colored_label(egui::Color32::from_rgb(110, 231, 183), &self.luau_status);
        });
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add(egui::TextEdit::multiline(&mut self.luau_code).code_editor().desired_width(f32::INFINITY).desired_rows(6));
        });
    }

    fn ui_profiler_qa(&mut self, ui: &mut egui::Ui) {
        ui.columns(2, |cols| {
            cols[0].colored_label(
                egui::Color32::from_rgb(110, 231, 183),
                format!(
                    "{:.1}ms ({:.0} FPS) | Draws: {} (Batches: {}) | Visibles: {} | Culled: {} | LOD1: {} | Tris: {}",
                    self.frame_ms_smooth,
                    self.fps_smooth,
                    self.last_stats.draw_calls,
                    self.last_stats.instanced_batches,
                    self.last_stats.rendered_entities,
                    self.last_stats.culled_entities,
                    self.last_stats.lod_swaps,
                    self.last_stats.triangles,
                ),
            );
            let (rect, _) = cols[0].allocate_exact_size(egui::vec2(cols[0].available_width(), 90.0), egui::Sense::hover());
            let painter = cols[0].painter();
            painter.rect_filled(rect, 6.0, egui::Color32::from_rgb(12, 16, 24));
            let count = self.frame_history_ms.len().max(2);
            let step_x = rect.width() / (count - 1) as f32;
            let pts: Vec<egui::Pos2> = self
                .frame_history_ms
                .iter()
                .enumerate()
                .map(|(i, &ms)| egui::pos2(rect.min.x + i as f32 * step_x, rect.max.y - (ms / 33.3).clamp(0.0, 1.0) * rect.height()))
                .collect();
            painter.add(egui::Shape::line(pts, egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(52, 211, 153))));

            cols[1].horizontal(|ui| {
                ui.strong("AI QA Playtester");
                if ui.small_button("Auditar").clicked() {
                    self.last_qa = Some(run_qa_audit(&self.world));
                }
            });
            if let Some(qa) = &self.last_qa {
                cols[1].colored_label(egui::Color32::from_rgb(110, 231, 183), format!("Nota: {} ({}/100) | Móvil: {}", qa.grade, qa.score, if qa.mobile_ready { "SÍ" } else { "NO" }));
                for s in &qa.strengths {
                    cols[1].label(format!("[OK] {s}"));
                }
                for issue in &qa.issues {
                    cols[1].colored_label(egui::Color32::from_rgb(251, 191, 36), format!("[{}] {}", issue.severity, issue.message));
                }
            }
        });
    }

    fn ui_vault(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Buscar (BM25 + ES/EN):");
            ui.text_edit_singleline(&mut self.vault_search);
            ui.colored_label(
                egui::Color32::from_rgb(110, 231, 183),
                format!("{} items | ~{} tokens ahorrados", self.vault.len(), self.vault.stats.estimated_tokens_saved),
            );
            if ui.small_button("Exportar Catálogo").clicked() {
                let catalog = self.vault.export_community_catalog("Luro Local Vault");
                let _ = std::fs::create_dir_all(".luro/vault");
                if let Ok(json) = serde_json::to_string_pretty(&catalog) {
                    if std::fs::write(".luro/vault/catalog.json", json).is_ok() {
                        self.toast(format!("Catálogo exportado ({} paquetes) en .luro/vault/catalog.json", catalog.packages.len()));
                    }
                }
            }
            if ui.small_button("Sync .lpkg").on_hover_text("Importa paquetes .lpkg verificados desde workshop_mods/").clicked() {
                match self.vault.import_lpkg_dir("workshop_mods") {
                    Ok(list) => self.toast(format!("Sincronizados {} paquete(s) .lpkg desde workshop_mods/", list.len())),
                    Err(e) => self.toast(format!("Error sincronizando .lpkg: {e}")),
                }
            }
        });
        let entries: Vec<AssetManifest> = if self.vault_search.trim().is_empty() {
            self.vault.all_entries().into_iter().cloned().collect()
        } else {
            self.vault.search(&VaultQuery::from_text(&self.vault_search)).into_iter().map(|m| m.manifest).collect()
        };
        let mut attach_id = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for item in entries {
                ui.horizontal(|ui| {
                    ui.strong(egui::RichText::new(&item.id).color(egui::Color32::from_rgb(125, 211, 252)));
                    ui.label(&item.summary);
                    if ui.small_button("Adjuntar").clicked() {
                        attach_id = Some(item.id.clone());
                    }
                });
            }
        });
        if let Some(id) = attach_id {
            self.attach_script_to_selected(&id);
        }
    }

    fn draw_project_hub_modal(&mut self, ctx: &egui::Context) {
        if !self.show_project_hub {
            return;
        }
        let mut open = self.show_project_hub;
        egui::Window::new("Luro Project Hub — Proyectos Recientes & Creador Visual")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([720.0, 400.0])
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.columns(2, |cols| {
                    // Left column: Recent projects & playable demos
                    cols[0].strong("Proyectos Recientes & Demos");
                    cols[0].add_space(4.0);
                    let mut load_path: Option<(String, String)> = None;
                    egui::ScrollArea::vertical().max_height(310.0).show(&mut cols[0], |ui| {
                        for (name, path) in &self.recent_projects {
                            egui::Frame::none()
                                .fill(egui::Color32::from_rgb(20, 26, 38))
                                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(42, 54, 76)))
                                .rounding(6.0)
                                .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.strong(name);
                                            ui.label(
                                                egui::RichText::new(path)
                                                    .size(10.0)
                                                    .color(egui::Color32::from_rgb(148, 163, 184)),
                                            );
                                        });
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if ui.small_button("Abrir").clicked() {
                                                load_path = Some((name.clone(), path.clone()));
                                            }
                                        });
                                    });
                                });
                            ui.add_space(4.0);
                        }
                    });
                    if let Some((name, path)) = load_path {
                        match SceneDocument::load_from_file(&path) {
                            Ok(doc) => {
                                self.scene_path = path.clone();
                                self.load_scene_doc(doc, &name);
                                record_recent_project(&mut self.recent_projects, &name, &path);
                                self.show_project_hub = false;
                                self.toast(format!("Proyecto abierto: {name}"));
                            }
                            Err(e) => self.toast(format!("No se pudo abrir '{path}': {e}")),
                        }
                    }

                    // Right column: Visual New Project Creator
                    cols[1].strong("Crear Nuevo Proyecto");
                    cols[1].add_space(6.0);
                    cols[1].horizontal(|ui| {
                        ui.label("Nombre:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.hub_new_project_name)
                                .desired_width(f32::INFINITY),
                        );
                    });
                    cols[1].add_space(6.0);
                    cols[1].label("Plantilla inicial (0 tokens):");
                    let templates = [
                        ("Aventura RPG 3D", "Valle 3D, NPC Tienda, Cristales, Enemigos A* y Portales"),
                        ("Ciudadela Boss 3D", "Arena del Titán de Obsidiana + Intro Cinemática BossReveal"),
                        ("Arena Shooter FPS 3D", "Combate de plasma iluminado, pilares neon y oleadas"),
                        ("Plataformas 2D", "Sprite Sheet GPU animado, colisiones y monedas"),
                        ("Dungeon Top-Down 2D", "Exploración cenital 2D con muros sólidos y combate"),
                    ];
                    for (idx, (title, desc)) in templates.iter().enumerate() {
                        let sel = self.hub_new_project_template == idx;
                        if cols[1].selectable_label(sel, format!("{title} — {desc}")).clicked() {
                            self.hub_new_project_template = idx;
                        }
                    }
                    cols[1].add_space(10.0);
                    if cols[1]
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Crear y Abrir Proyecto")
                                    .strong()
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(egui::Color32::from_rgb(14, 116, 164)),
                        )
                        .clicked()
                    {
                        let raw_name = self.hub_new_project_name.trim().to_string();
                        let proj_name = if raw_name.is_empty() { "MyLuroGame" } else { raw_name.as_str() };
                        let slug: String = proj_name
                            .chars()
                            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
                            .collect();
                        let proj_dir = PathBuf::from("projects").join(&slug);
                        let scenes_dir = proj_dir.join("scenes");
                        let _ = std::fs::create_dir_all(&scenes_dir);
                        let doc = match self.hub_new_project_template {
                            1 => procedural::generate_boss_citadel_scene(proj_name, "template://adventure3d"),
                            2 => procedural::generate_fps_arena_scene(proj_name, 77),
                            3 => procedural::generate_2d_scene(proj_name, true),
                            4 => procedural::generate_2d_scene(proj_name, false),
                            _ => procedural::generate_3d_adventure_scene(proj_name, 42),
                        };
                        let manifest = luro_core::ProjectManifest::new(proj_name, doc.mode);
                        let _ = manifest.save_to_file(proj_dir.join("luro.toml"));
                        let scene_file = scenes_dir.join("main.lscene");
                        if let Err(e) = doc.save_to_file(&scene_file) {
                            self.toast(format!("Error creando proyecto: {e}"));
                        } else {
                            let path_str = scene_file.to_string_lossy().replace('\\', "/");
                            self.scene_path = path_str.clone();
                            self.load_scene_doc(doc, proj_name);
                            record_recent_project(&mut self.recent_projects, proj_name, &path_str);
                            self.show_project_hub = false;
                            self.toast(format!("Proyecto '{proj_name}' creado en projects/{slug}/"));
                        }
                    }
                });
            });
        self.show_project_hub = open;
    }

    fn ui_export(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for &target in ExportTarget::all() {
                if ui.button(target.display_name()).clicked() {
                    let doc = self.world.to_scene_document();
                    let cwd = std::env::current_dir().ok();
                    match cook_and_export(&doc, target, "dist", cwd.as_deref()) {
                        Ok(report) => {
                            self.export_status = format!(
                                "✅ {} -> {} ({} KB · {} chunks · {} · SHA {})",
                                target.folder_name(),
                                report.output_dir.display(),
                                (report.lpak_bytes / 1024).max(1),
                                report.chunks_packed,
                                target.texture_compression(),
                                &report.bundle_sha256[..12],
                            );
                            self.log(format!("[Cooker] {}", self.export_status));
                            self.toast(format!("🚀 Exportado {}", target.display_name()));
                            self.last_cook_report = Some(report);
                        }
                        Err(e) => {
                            self.export_status = format!("❌ Error al exportar: {e}");
                            self.toast(format!("Error exportando: {e}"));
                        }
                    }
                }
            }
        });
        if !self.export_status.is_empty() {
            ui.add_space(4.0);
            ui.colored_label(egui::Color32::from_rgb(110, 231, 183), &self.export_status);
        }
        if let Some(rep) = &self.last_cook_report {
            ui.horizontal_wrapped(|ui| {
                let budget_color = if rep.budget_passed {
                    egui::Color32::from_rgb(52, 211, 153)
                } else {
                    egui::Color32::from_rgb(251, 191, 36)
                };
                ui.colored_label(
                    budget_color,
                    format!(
                        "Presupuesto {}: {} | Batches: {}/{} | Prefabs: {} | Luau: {} | Archivos: {}",
                        rep.target.folder_name(),
                        if rep.budget_passed { "APROBADO" } else { "AVISOS" },
                        rep.estimated_instanced_batches,
                        rep.target.max_draw_call_budget(),
                        rep.prefabs_packed,
                        rep.scripts_validated,
                        rep.generated_files.join(", ")
                    ),
                );
            });
            for w in &rep.budget_warnings {
                ui.colored_label(egui::Color32::from_rgb(251, 191, 36), format!("⚠ {w}"));
            }
        }
    }

    fn ui_console(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.console_filter, 0, "Todo");
            ui.selectable_value(&mut self.console_filter, 1, "AI");
            ui.selectable_value(&mut self.console_filter, 2, "Cooker");
            ui.selectable_value(&mut self.console_filter, 3, "Errores");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Limpiar").clicked() {
                    self.console_logs.clear();
                }
                ui.label(
                    egui::RichText::new(format!("{} eventos", self.console_logs.len()))
                        .size(10.5)
                        .color(egui::Color32::from_rgb(138, 152, 176)),
                );
            });
        });
        ui.separator();
        egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
            for line in &self.console_logs {
                let low = line.to_lowercase();
                let show = match self.console_filter {
                    1 => low.contains("[ai]") || low.contains("ia"),
                    2 => low.contains("[cooker]") || low.contains("export"),
                    3 => low.contains("error") || low.contains("warn") || low.contains("panic"),
                    _ => true,
                };
                if !show {
                    continue;
                }
                let col = if low.contains("error") || low.contains("panic") {
                    egui::Color32::from_rgb(248, 113, 113)
                } else if low.contains("warn") {
                    egui::Color32::from_rgb(251, 191, 36)
                } else if low.contains("[cooker]") {
                    egui::Color32::from_rgb(110, 231, 183)
                } else if low.contains("[ai]") {
                    egui::Color32::from_rgb(125, 211, 252)
                } else {
                    egui::Color32::from_rgb(203, 213, 225)
                };
                ui.label(egui::RichText::new(line).monospace().size(11.5).color(col));
            }
        });
    }

    fn ui_ai_settings(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Presupuesto:");
            ui.selectable_value(&mut self.ai_budget, AiBudgetMode::ZeroCostLocal, "$0 Local/Vault");
            ui.selectable_value(&mut self.ai_budget, AiBudgetMode::Balanced, "Balanceado");
            ui.selectable_value(&mut self.ai_budget, AiBudgetMode::MaxCreative, "Máx. Creativo");
            ui.separator();
            ui.label("LLM:");
            ui.selectable_value(&mut self.provider_choice, ProviderChoice::NoneOffline, "Offline ($0)");
            ui.selectable_value(&mut self.provider_choice, ProviderChoice::OllamaLocal, "Ollama Local");
            ui.selectable_value(&mut self.provider_choice, ProviderChoice::ByokOpenAi, "BYOK API");
        });
        match self.provider_choice {
            ProviderChoice::OllamaLocal => {
                ui.horizontal(|ui| {
                    ui.label("Endpoint:");
                    ui.text_edit_singleline(&mut self.ollama_url);
                    ui.label("Modelo:");
                    ui.text_edit_singleline(&mut self.ollama_model);
                });
            }
            ProviderChoice::ByokOpenAi => {
                ui.horizontal(|ui| {
                    ui.label("URL:");
                    ui.text_edit_singleline(&mut self.byok_url);
                    ui.label("Modelo:");
                    ui.text_edit_singleline(&mut self.byok_model);
                    ui.label("API Key:");
                    ui.add(egui::TextEdit::singleline(&mut self.byok_key).password(true));
                });
            }
            ProviderChoice::NoneOffline => {}
        }
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(
                "Cuando Ollama Local o BYOK API está activo, el Copiloto invoca Tool-Calling JSON tipado (reproducido paso a paso en vivo) con fallback automático a 0 tokens si el LLM no responde.",
            )
            .size(11.0)
            .color(egui::Color32::from_rgb(148, 163, 184)),
        );
    }
}

const HIERARCHY_CATEGORIES: &[&str] = &[
    "Personajes",
    "Estructuras",
    "Entorno y Terreno",
    "Coleccionables",
    "Enemigos",
    "Luces y Cámaras",
    "Objetos y Props",
];

fn categorize_entity(name: &str) -> &'static str {
    let l = name.to_lowercase();
    if l.contains("player") || l.contains("hero") {
        "Personajes"
    } else if l.contains("house")
        || l.contains("cottage")
        || l.contains("tower")
        || l.contains("portal")
        || l.contains("arch")
        || l.contains("spire")
        || l.contains("gate")
    {
        "Estructuras"
    } else if l.contains("terrain")
        || l.contains("ground")
        || l.contains("tree")
        || l.contains("pine")
        || l.contains("rock")
        || l.contains("boulder")
        || l.contains("water")
        || l.contains("lagoon")
        || l.contains("lava")
    {
        "Entorno y Terreno"
    } else if l.contains("crystal") || l.contains("coin") || l.contains("chest") || l.contains("orb") || l.contains("energy") {
        "Coleccionables"
    } else if l.contains("sentinel") || l.contains("enemy") || l.contains("guard") {
        "Enemigos"
    } else if l.contains("light") || l.contains("sun") || l.contains("camera") || l.contains("beacon") {
        "Luces y Cámaras"
    } else {
        "Objetos y Props"
    }
}

fn entity_badge_color(name: &str) -> egui::Color32 {
    let l = name.to_lowercase();
    if l.contains("player") || l.contains("hero") {
        egui::Color32::from_rgb(56, 189, 248) // Cyan-blue Character
    } else if l.contains("light") || l.contains("sun") || l.contains("beacon") || l.contains("camera") {
        egui::Color32::from_rgb(250, 204, 21) // Gold Light/Camera
    } else if l.contains("water") || l.contains("lagoon") {
        egui::Color32::from_rgb(14, 165, 233) // Deep Water
    } else if l.contains("tree") || l.contains("pine") || l.contains("terrain") || l.contains("ground") {
        egui::Color32::from_rgb(52, 211, 153) // Emerald Nature
    } else if l.contains("crystal") || l.contains("coin") || l.contains("chest") || l.contains("orb") || l.contains("energy") {
        egui::Color32::from_rgb(192, 132, 252) // Violet Collectible
    } else if l.contains("sentinel") || l.contains("enemy") || l.contains("guard") {
        egui::Color32::from_rgb(244, 63, 94) // Crimson Enemy
    } else if l.contains("house") || l.contains("cottage") || l.contains("tower") || l.contains("portal") || l.contains("arch") || l.contains("gate") {
        egui::Color32::from_rgb(245, 158, 11) // Amber Architecture
    } else {
        egui::Color32::from_rgb(148, 163, 184) // Neutral Prop
    }
}

fn entity_short_tag(name: &str) -> &'static str {
    let l = name.to_lowercase();
    if l.contains("player") || l.contains("hero") {
        "CHAR"
    } else if l.contains("light") || l.contains("sun") || l.contains("beacon") {
        "LGT"
    } else if l.contains("camera") {
        "CAM"
    } else if l.contains("water") || l.contains("lagoon") {
        "H2O"
    } else if l.contains("tree") || l.contains("pine") || l.contains("terrain") || l.contains("ground") {
        "ENV"
    } else if l.contains("crystal") || l.contains("coin") || l.contains("chest") {
        "ITEM"
    } else if l.contains("sentinel") || l.contains("enemy") {
        "NPC"
    } else if l.contains("house") || l.contains("cottage") || l.contains("tower") || l.contains("portal") || l.contains("arch") {
        "ARCH"
    } else {
        "OBJ"
    }
}

fn scan_prefabs_dir() -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let dir = PathBuf::from("assets/prefabs");
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("lprefab") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    out.push((stem.to_string(), p));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn scan_materials_dir() -> Vec<(String, PathBuf, [f32; 4])> {
    let mut out = Vec::new();
    let dir = PathBuf::from("assets/materials");
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("lmat") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    let color = MaterialDocument::load_from_file(&p)
                        .map(|m| m.base_color)
                        .unwrap_or([0.56, 0.72, 0.96, 1.0]);
                    out.push((stem.to_string(), p, color));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn scan_glb_models_dir() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let dir = PathBuf::from("assets/models");
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext.eq_ignore_ascii_case("glb") || ext.eq_ignore_ascii_case("gltf") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    out.push((stem.to_string(), p.to_string_lossy().replace('\\', "/")));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn rgba_to_color32(c: [f32; 4]) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(
        (c[0].clamp(0.0, 1.0) * 255.0) as u8,
        (c[1].clamp(0.0, 1.0) * 255.0) as u8,
        (c[2].clamp(0.0, 1.0) * 255.0) as u8,
        (c[3].clamp(0.0, 1.0) * 255.0) as u8,
    )
}

fn draw_ui_widget_visual(
    painter: &egui::Painter,
    rect: egui::Rect,
    widget: &UiWidget,
    selected: bool,
    live_stats: Option<(u32, u32)>,
) {
    let bg = rgba_to_color32(widget.bg_color);
    let fg = rgba_to_color32(widget.text_color);

    match &widget.kind {
        UiWidgetKind::Panel => {
            painter.rect_filled(rect, 6.0, bg);
            painter.rect_stroke(rect, 6.0, egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(60)));
        }
        UiWidgetKind::Label { text, font_size } => {
            painter.rect_filled(rect, 5.0, bg);
            let rendered = if let Some((score, collected)) = live_stats {
                text.replace("{score}", &score.to_string())
                    .replace("{collected}", &collected.to_string())
            } else {
                text.replace("{score}", "125").replace("{collected}", "5")
            };
            let scaled_font = (*font_size * (rect.height() / 34.0)).clamp(9.0, 28.0);
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                rendered,
                egui::FontId::proportional(scaled_font),
                fg,
            );
        }
        UiWidgetKind::Button { label, .. } => {
            painter.rect_filled(rect, 8.0, bg);
            painter.rect_stroke(rect, 8.0, egui::Stroke::new(1.5_f32, egui::Color32::from_white_alpha(120)));
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional((rect.height() * 0.40).clamp(9.0, 22.0)),
                fg,
            );
        }
        UiWidgetKind::ProgressBar { label, value, max_value, fill_color } => {
            painter.rect_filled(rect, 6.0, bg);
            let ratio = (*value / max_value.max(1.0)).clamp(0.0, 1.0);
            let inner = rect.shrink(3.0);
            let fill_rect = egui::Rect::from_min_size(inner.min, egui::vec2(inner.width() * ratio, inner.height()));
            painter.rect_filled(fill_rect, 4.0, rgba_to_color32(*fill_color));
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                format!("{label} {:.0}/{:.0}", value, max_value),
                egui::FontId::proportional((rect.height() * 0.48).clamp(8.5, 18.0)),
                fg,
            );
        }
        UiWidgetKind::TouchJoystick { .. } => {
            let r = (rect.width().min(rect.height()) * 0.48).max(12.0);
            painter.circle_filled(rect.center(), r, bg);
            painter.circle_stroke(rect.center(), r, egui::Stroke::new(2.0_f32, egui::Color32::from_white_alpha(150)));
            painter.circle_filled(rect.center(), r * 0.38, egui::Color32::from_white_alpha(145));
        }
        UiWidgetKind::TouchButton { label, .. } => {
            let r = (rect.width().min(rect.height()) * 0.48).max(12.0);
            painter.circle_filled(rect.center(), r, bg);
            painter.circle_stroke(rect.center(), r, egui::Stroke::new(2.0_f32, egui::Color32::from_white_alpha(170)));
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional((r * 0.38).clamp(8.0, 18.0)),
                fg,
            );
        }
    }

    if selected {
        painter.rect_stroke(
            rect.expand(2.0),
            6.0,
            egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(56, 189, 248)),
        );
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

        if self.anim_playing {
            self.anim_crossfade.advance(&self.skinned_rig, dt, self.anim_speed);
            self.anim_time = self.anim_crossfade.current_time;
        }
        if self.cinematic_playing {
            if ctx.input(|i| i.key_pressed(egui::Key::Space)) {
                self.cinematic_playing = false;
                self.cinematic_subtitle = None;
            } else if let Some(track) = &self.world.cinematic_track {
                self.cinematic_time += dt;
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
                        self.cinematic_subtitle = None;
                    }
                } else {
                    self.cinematic_playing = false;
                }
            } else {
                self.cinematic_playing = false;
            }
        }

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

        if !ctx.wants_keyboard_input() && !self.command_palette_open && self.session.play_state == EditorPlayState::Editing {
            let mut want_dup = false;
            let mut want_del = false;
            let mut want_focus = false;
            ctx.input(|i| {
                if i.modifiers.ctrl && i.key_pressed(egui::Key::Z) {
                    self.session.undo_stack.undo(&mut self.world);
                }
                if i.modifiers.ctrl && i.key_pressed(egui::Key::Y) {
                    self.session.undo_stack.redo(&mut self.world);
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

fn load_recent_projects() -> Vec<(String, String)> {
    if let Ok(raw) = std::fs::read_to_string(".luro/recent_projects.json") {
        if let Ok(list) = serde_json::from_str::<Vec<(String, String)>>(&raw) {
            if !list.is_empty() {
                return list;
            }
        }
    }
    vec![
        (
            "Luro Chronicles — Nivel 1 (Valle)".into(),
            "examples/luro_chronicles/scenes/level1_valley.lscene".into(),
        ),
        (
            "Luro Chronicles — Nivel 2 (Ciudadela Boss)".into(),
            "examples/luro_chronicles/scenes/level2_citadel.lscene".into(),
        ),
        (
            "Aventura RPG 3D (Demo)".into(),
            "examples/adventure_3d/scenes/main.lscene".into(),
        ),
        (
            "Plataformas 2D (Demo)".into(),
            "examples/platformer_2d/scenes/main.lscene".into(),
        ),
    ]
}

fn record_recent_project(list: &mut Vec<(String, String)>, name: &str, path: &str) {
    list.retain(|(_, p)| p != path);
    list.insert(0, (name.to_string(), path.to_string()));
    list.truncate(12);
    let _ = std::fs::create_dir_all(".luro");
    if let Ok(json) = serde_json::to_string_pretty(list) {
        let _ = std::fs::write(".luro/recent_projects.json", json);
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
