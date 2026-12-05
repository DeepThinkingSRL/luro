//! Luro Engine Pro Visual Editor — AAA `wgpu` PBR/Shadows/Bloom Viewport + Draggable 3D Gizmos
//! + Unreal Fly Camera + Live Terrain Sculptor + Luau Editor + Profiler/AI QA + AI Copilot.

use eframe::egui;
use glam::{EulerRot, Quat, Vec3};
use luro_ai::{
    run_qa_audit, AiProvider, AiSceneAgent, OllamaProvider, OpenAiCompatibleProvider, QaReport,
    TerrainAiOp,
};
use luro_audio::{AudioEngine, ProceduralSfxPreset};
use luro_core::{
    AiBudgetMode, ColliderShape, EntityBlueprint, LightComponent, LightKind, LuroWorld,
    MeshComponent, Name, RigidBodyKind, SceneDocument, SceneMode, ScriptAttachment, ScriptList,
    SpriteComponent, Tag, Transform3D,
};
use luro_editor::{EditorCommand, EditorPlayState, EditorSession, GizmoMode};
use luro_input::{InputMap, InputSource, InputState};
use luro_physics::PhysicsWorld;
use luro_render::{
    EditableTerrain, FrameStats, GizmoAxis, RenderDebugMode, RenderOverlayOptions, TerrainBrush,
    ViewportCamera, WgpuSceneRenderer,
};
use luro_runtime::{pack_scene_to_lpak, LuroRuntime};
use luro_scripting::{SandboxPolicy, ScriptHost};
use luro_stdlib::{procedural, CapabilityMode, StdlibRuntimeState};
use luro_vault::{AssetKind, AssetManifest, AssetOrigin, VaultIndex, VaultQuery};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BottomTab {
    Assets,
    LuauEditor,
    ProfilerQa,
    Vault,
    Export,
    Console,
    AiSettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RightTab {
    AiCopilot,
    Inspector,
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

struct ViewportTarget {
    width: u32,
    height: u32,
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    egui_id: egui::TextureId,
}

struct LuroEditorApp {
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

    // Graphics & Viewport options
    show_grid: bool,
    show_colliders: bool,
    enable_shadows: bool,
    enable_bloom: bool,
    enable_particles: bool,
    debug_mode: RenderDebugMode,
    mobile_touch_preview: bool,
    fly_speed: f32,

    // Interactive Gizmo & Terrain Sculptor state
    active_gizmo_axis: GizmoAxis,
    gizmo_drag_start_transform: Option<Transform3D>,
    sculpt_mode: bool,
    sculpt_brush: TerrainBrush,
    sculpt_radius: f32,
    sculpt_strength: f32,

    // Editor UI state
    scene_path: String,
    import_glb_path: String,
    hierarchy_filter: String,
    right_tab: RightTab,
    bottom_tab: BottomTab,
    last_frame: Instant,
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
    export_status: String,

    // AI Copilot Chat
    chat_history: Vec<ChatEntry>,
    chat_input: String,
    ai_budget: AiBudgetMode,
    provider_choice: ProviderChoice,
    ollama_url: String,
    ollama_model: String,
    byok_url: String,
    byok_model: String,
    byok_key: String,
    vault_search: String,
}

fn apply_luro_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = egui::Color32::from_rgb(18, 22, 30);
    visuals.panel_fill = egui::Color32::from_rgb(20, 24, 34);
    visuals.faint_bg_color = egui::Color32::from_rgb(27, 32, 45);
    visuals.extreme_bg_color = egui::Color32::from_rgb(13, 16, 23);
    visuals.code_bg_color = egui::Color32::from_rgb(14, 18, 26);

    visuals.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(26, 31, 43);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(212, 220, 234));
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(6.0);

    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(35, 42, 58);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(228, 234, 244));
    visuals.widgets.inactive.rounding = egui::Rounding::same(6.0);

    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(46, 56, 78);
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(56, 189, 248));
    visuals.widgets.hovered.rounding = egui::Rounding::same(6.0);

    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(20, 118, 178);
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(125, 211, 252));
    visuals.widgets.active.rounding = egui::Rounding::same(6.0);

    visuals.selection.bg_fill = egui::Color32::from_rgba_unmultiplied(56, 189, 248, 72);
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(56, 189, 248));

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(7.0, 6.0);
    style.spacing.button_padding = egui::vec2(9.0, 5.0);
    style.spacing.window_margin = egui::Margin::same(8.0);
    ctx.set_style(style);
}

impl LuroEditorApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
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

        let terrain = EditableTerrain::default_valley(48, 48.0);
        let starter_scene = procedural::generate_3d_adventure_scene("LuroValley3D", 42);
        let mut active_world = LuroWorld::from_scene(&starter_scene);
        let mut active_camera = ViewportCamera::default();

        let vault = VaultIndex::load_or_init(".luro/vault")
            .unwrap_or_else(|_| VaultIndex::with_stdlib());

        let mut logs = vec![
            format!(
                "[Luro] Pro Engine v{} initialized — PCF Soft Shadows + PBR Normal Maps + HDR Bloom + Water + VFX",
                env!("CARGO_PKG_VERSION")
            ),
            "[Controls] RMB + WASD/QE: Unreal Fly Camera | LMB Drag Gizmo: Move/Rotate/Scale | W/E/R: Gizmo | Ctrl+D: Duplicate | Ctrl+Z: Undo".into(),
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
        let welcome_chat = vec![ChatEntry {
            is_user: false,
            text: "¡Bienvenido a Luro Pro! Puedo modificar tu mundo 3D/2D en vivo (con Ctrl+Z atómico y 0 tokens gracias al Luro Vault):\n• \"crea 3 montañas y un lago de agua\"\n• \"agrega un bosque de 10 árboles y una aldea de 3 casas\"\n• \"pon noche neon y agrega una luz dorada\"\n• \"agrega 3 enemigos patrullando y 5 cristales\"\n• \"haz al jugador más rápido 16\"".into(),
            badge: Some("⚡ Shadows + Bloom + Vault Activos".into()),
        }];

        let default_luau = "--!strict\n-- Script Luau sandboxed en vivo para la entidad seleccionada\nfunction on_update(dt: number)\n    -- Mueve suavemente la entidad en círculo o responde a input\n    move(math.cos(pos_x + dt) * 0.5 * dt, 0.0, 0.0)\nend\n".to_string();

        Self {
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
            show_grid: false,
            show_colliders: false,
            enable_shadows: true,
            enable_bloom: true,
            enable_particles: true,
            debug_mode: RenderDebugMode::LitPbr,
            mobile_touch_preview: false,
            fly_speed: 14.0,
            active_gizmo_axis: GizmoAxis::None,
            gizmo_drag_start_transform: None,
            sculpt_mode: false,
            sculpt_brush: TerrainBrush::Raise,
            sculpt_radius: 5.5,
            sculpt_strength: 0.14,
            scene_path,
            import_glb_path: "assets/models/custom.glb".into(),
            hierarchy_filter: String::new(),
            right_tab: RightTab::AiCopilot,
            bottom_tab: BottomTab::Assets,
            last_frame: Instant::now(),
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
            export_status: String::new(),
            chat_history: welcome_chat,
            chat_input: String::new(),
            ai_budget: AiBudgetMode::ZeroCostLocal,
            provider_choice: ProviderChoice::NoneOffline,
            ollama_url: "http://localhost:11434/api/generate".into(),
            ollama_model: "qwen2.5-coder:7b".into(),
            byok_url: "https://api.openai.com/v1".into(),
            byok_model: "gpt-4o-mini".into(),
            byok_key: String::new(),
            vault_search: String::new(),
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
        self.terrain_dirty = true;
        self.physics.reset(doc.mode);
        self.stdlib.reset();
        self.log(format!(
            "[Scene] Loaded {} ({:?}, {} entities)",
            label,
            doc.mode,
            self.world.entity_count()
        ));
    }

    fn ensure_viewport_target(
        &mut self,
        render_state: &eframe::egui_wgpu::RenderState,
        width: u32,
        height: u32,
    ) {
        let w = width.clamp(64, 4096);
        let h = height.clamp(64, 4096);
        let needs_new = match &self.viewport_target {
            Some(t) => t.width != w || t.height != h,
            None => true,
        };
        if !needs_new {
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

        self.viewport_target = Some(ViewportTarget {
            width: w,
            height: h,
            _texture: texture,
            view,
            egui_id,
        });
    }

    fn sync_keyboard_input(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        self.input.begin_frame();
        ctx.input(|i| {
            self.input.set_source(
                InputSource::Key("W".into()),
                i.key_down(egui::Key::W) || i.key_down(egui::Key::ArrowUp),
            );
            self.input.set_source(
                InputSource::Key("S".into()),
                i.key_down(egui::Key::S) || i.key_down(egui::Key::ArrowDown),
            );
            self.input.set_source(
                InputSource::Key("A".into()),
                i.key_down(egui::Key::A) || i.key_down(egui::Key::ArrowLeft),
            );
            self.input.set_source(
                InputSource::Key("D".into()),
                i.key_down(egui::Key::D) || i.key_down(egui::Key::ArrowRight),
            );
            self.input.set_source(InputSource::Key("Space".into()), i.key_down(egui::Key::Space));
            self.input.set_source(InputSource::Key("Shift".into()), i.modifiers.shift);
        });
    }

    fn step_play_mode(&mut self, dt: f32) {
        let terrain_ref = &self.terrain;
        self.stdlib
            .tick_with_ground(&mut self.world, &self.input, dt, |x, z| {
                terrain_ref.sample_height(x, z)
            });

        for ev in &self.stdlib.events_emitted {
            match ev.as_str() {
                "sfx:jump" => self.audio.play_procedural(ProceduralSfxPreset::Jump, 0.45),
                "sfx:coin" => self.audio.play_procedural(ProceduralSfxPreset::CoinPickup, 0.55),
                _ => {}
            }
        }
        self.physics.step(&mut self.world, dt);
        let report = self.scripts.tick_custom_scripts(&mut self.world, &self.input, dt);
        for msg in report.logs {
            self.log(format!("[Luau] {msg}"));
        }
        for err in report.errors {
            self.log(format!("[Luau Error] {err}"));
        }
        self.world.propagate_transforms();

        // Smooth camera follow on Player
        for (_e, (tag, t)) in self.world.ecs.query::<(&Tag, &Transform3D)>().iter() {
            if tag.0 == "Player" {
                match self.world.mode {
                    SceneMode::D3 => {
                        let desired_target = t.position + Vec3::new(0.0, 1.0, 0.0);
                        let desired_pos = t.position + Vec3::new(0.0, 5.4, 9.6);
                        let smooth = 1.0 - (-dt * 8.5).exp();
                        self.camera.target = self.camera.target.lerp(desired_target, smooth);
                        self.camera.position = self.camera.position.lerp(desired_pos, smooth);
                    }
                    SceneMode::D2 => {
                        let smooth = 1.0 - (-dt * 9.0).exp();
                        self.camera.target.x += (t.position.x - self.camera.target.x) * smooth;
                        self.camera.target.y += (t.position.y - self.camera.target.y) * smooth;
                    }
                }
                break;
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
        self.chat_history.push(ChatEntry {
            is_user: true,
            text: prompt.clone(),
            badge: None,
        });

        let before_snapshot = self.world.to_scene_document();
        let provider = self.active_provider();
        let agent = AiSceneAgent::new(self.ai_budget);
        let reply = agent.execute_prompt(
            &prompt,
            &mut self.world,
            self.session.selected_entity,
            &mut self.vault,
            provider.as_deref(),
        );

        // Apply any terrain sculpting operations returned by the AI Copilot!
        for op in &reply.terrain_ops {
            match *op {
                TerrainAiOp::RaiseHill { x, z, radius, strength } => {
                    self.terrain.sculpt(x, z, radius, strength, TerrainBrush::Raise);
                    self.terrain_dirty = true;
                }
                TerrainAiOp::CarveValley { x, z, radius, strength } => {
                    self.terrain.sculpt(x, z, radius, strength, TerrainBrush::Lower);
                    self.terrain_dirty = true;
                }
                TerrainAiOp::FlattenAll => {
                    for h in &mut self.terrain.heights {
                        *h = 0.0;
                    }
                    self.terrain_dirty = true;
                }
            }
        }

        if let Some(new_scene) = reply.replaced_scene {
            let mut rt = LuroRuntime::from_scene(&new_scene, 60);
            let _ = rt.run_headless_smoke_test(60);
            let name = new_scene.name.clone();
            self.load_scene_doc(new_scene, &name);
        } else if !reply.actions_taken.is_empty() {
            let after_snapshot = self.world.to_scene_document();
            self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                label: prompt.clone(),
                before: before_snapshot,
                after: after_snapshot,
            });
        }

        if let Some(id) = reply.focus_entity {
            self.session.selected_entity = Some(id);
        }

        let badge = if reply.tokens_used == 0 {
            format!("⚡ 0 tokens · ~{} ahorrados · Ctrl+Z listo", reply.tokens_saved)
        } else {
            format!("🤖 {} tokens · Promovido al Vault", reply.tokens_used)
        };

        self.log(format!("[AI Copilot] {}", reply.message));
        self.toast(format!("IA ejecutó {} acción(es) (Ctrl+Z para deshacer)", reply.actions_taken.len().max(1)));
        self.audio.play_procedural(ProceduralSfxPreset::UiClick, 0.35);

        self.chat_history.push(ChatEntry {
            is_user: false,
            text: reply.message,
            badge: Some(badge),
        });
    }

    fn duplicate_selected(&mut self) {
        let Some(sel) = self.session.selected_entity else { return };
        let doc = self.world.to_scene_document();
        if let Some(mut bp) = doc.entities.into_iter().find(|e| e.uuid == sel) {
            let before = self.world.to_scene_document();
            bp.uuid = uuid::Uuid::new_v4();
            bp.name = format!("{}_Copy", bp.name);
            bp.transform.position += Vec3::new(1.5, 0.0, 0.0);
            let new_id = bp.uuid;
            self.world.spawn_blueprint(&bp);
            self.world.propagate_transforms();
            let after = self.world.to_scene_document();
            self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                label: "Duplicate".into(),
                before,
                after,
            });
            self.session.selected_entity = Some(new_id);
            self.toast("Entidad duplicada (Ctrl+D)");
        }
    }

    fn spawn_asset(&mut self, name: &str, mesh_uri: &str, color: [f32; 4], y_offset: f32, dynamic: bool, tag: Option<&str>) {
        let before = self.world.to_scene_document();
        let mut bp = EntityBlueprint::new(format!("{}_{}", name, self.world.entity_count() + 1));
        bp.tag = tag.map(ToString::to_string);
        let ground_y = if self.world.mode == SceneMode::D3 {
            self.terrain.sample_height(self.camera.target.x, self.camera.target.z)
        } else {
            0.0
        };
        bp.transform = Transform3D::from_xyz(self.camera.target.x, ground_y + y_offset, self.camera.target.z);

        if mesh_uri == "sprite2d" {
            bp.transform = Transform3D::from_xyz(self.camera.target.x, self.camera.target.y, 0.2);
            bp.sprite = Some(SpriteComponent {
                texture_path: "assets/sprites/player.png".into(),
                color,
                sorting_layer: 1,
                flip_x: false,
                flip_y: false,
            });
        } else if mesh_uri == "point_light" {
            bp.light = Some(LightComponent {
                kind: LightKind::Point,
                color: [color[0], color[1], color[2]],
                intensity: 3.0,
                shadows: false,
            });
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
        self.session.undo_stack.push(EditorCommand::SceneSnapshot {
            label: format!("Spawn {name}"),
            before,
            after,
        });
        self.session.selected_entity = Some(uuid);
        self.audio.play_procedural(ProceduralSfxPreset::UiClick, 0.25);
        self.toast(format!("Añadido: {name}"));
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
        let name = self
            .world
            .ecs
            .get::<&Name>(entity)
            .map(|n| n.0.clone())
            .unwrap_or_else(|_| "CustomPrefab".into());
        let slug: String = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let id = format!("vault.user.{slug}");

        let manifest = AssetManifest {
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
            summary: format!("Prefab '{name}' promovido desde Luro Editor (reutilizable a 0 tokens)."),
            capabilities: vec![slug.clone(), "prefab".into()],
            tags: vec![slug, "prefab".into(), "user".into()],
            entry: format!("prefabs/{id}.lprefab"),
            parameters: BTreeMap::new(),
        };
        self.vault.register(manifest);
        self.toast(format!("Guardado en Luro Vault: {id}"));
    }

    fn draw_top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("luro_toolbar")
            .frame(
                egui::Frame::none()
                    .fill(egui::Color32::from_rgb(15, 19, 27))
                    .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(34, 42, 60))),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    egui::Frame::none()
                        .fill(egui::Color32::from_rgb(14, 116, 144))
                        .rounding(6.0)
                        .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                        .show(ui, |ui| {
                            ui.strong(egui::RichText::new("✦ LURO PRO").color(egui::Color32::WHITE).size(13.0));
                        });

                    ui.separator();

                    if ui.button("🌍 3D").clicked() {
                        let doc = procedural::generate_3d_adventure_scene("LuroValley3D", 42);
                        self.load_scene_doc(doc, "Stylized 3D Valley");
                        self.toast("Mundo 3D AAA cargado");
                    }
                    if ui.button("🎮 2D").clicked() {
                        let doc = procedural::generate_2d_scene("LuroPlatformer2D", true);
                        self.load_scene_doc(doc, "2D Platformer");
                        self.toast("Nivel 2D cargado");
                    }
                    if ui.button("💾 Guardar").clicked() {
                        let doc = self.world.to_scene_document();
                        if let Some(parent) = PathBuf::from(&self.scene_path).parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        match doc.save_to_file(&self.scene_path) {
                            Ok(()) => self.toast(format!("Guardado: {}", self.scene_path)),
                            Err(e) => self.log(format!("[Scene Error] {e}")),
                        }
                    }

                    ui.separator();

                    // Play / Pause / Stop
                    let is_playing = self.session.play_state == EditorPlayState::Playing;
                    let play_btn = if is_playing {
                        egui::Button::new(egui::RichText::new("⏸ Pausar").strong().color(egui::Color32::WHITE))
                            .fill(egui::Color32::from_rgb(217, 119, 6))
                    } else {
                        egui::Button::new(egui::RichText::new("▶ Jugar").strong().color(egui::Color32::WHITE))
                            .fill(egui::Color32::from_rgb(16, 155, 98))
                    };
                    if ui.add(play_btn).clicked() {
                        match self.session.play_state {
                            EditorPlayState::Editing => {
                                self.sculpt_mode = false;
                                self.session.enter_play_mode(&self.world);
                                self.physics.reset(self.world.mode);
                                self.stdlib.reset();
                                self.audio.play_procedural(ProceduralSfxPreset::UiClick, 0.35);
                                self.toast("Modo Juego: WASD Mover · Shift Correr · Espacio Saltar");
                            }
                            EditorPlayState::Playing => self.session.play_state = EditorPlayState::Paused,
                            EditorPlayState::Paused => self.session.play_state = EditorPlayState::Playing,
                        }
                    }
                    if ui
                        .add_enabled(
                            self.session.play_state != EditorPlayState::Editing,
                            egui::Button::new(egui::RichText::new("⏹ Detener").color(egui::Color32::WHITE))
                                .fill(egui::Color32::from_rgb(185, 45, 55)),
                        )
                        .clicked()
                    {
                        if let Some(restored) = self.session.stop_play_mode() {
                            self.world = restored;
                            self.physics.reset(self.world.mode);
                            self.stdlib.reset();
                            self.toast("Escena restaurada");
                        }
                    }

                    ui.separator();

                    // Gizmo & Sculpt Mode buttons
                    if ui.selectable_label(!self.sculpt_mode && self.session.gizmo_mode == GizmoMode::Translate, "✥ Mover (W)").clicked() {
                        self.sculpt_mode = false;
                        self.session.gizmo_mode = GizmoMode::Translate;
                    }
                    if ui.selectable_label(!self.sculpt_mode && self.session.gizmo_mode == GizmoMode::Rotate, "↻ Rotar (E)").clicked() {
                        self.sculpt_mode = false;
                        self.session.gizmo_mode = GizmoMode::Rotate;
                    }
                    if ui.selectable_label(!self.sculpt_mode && self.session.gizmo_mode == GizmoMode::Scale, "⤢ Escala (R)").clicked() {
                        self.sculpt_mode = false;
                        self.session.gizmo_mode = GizmoMode::Scale;
                    }
                    let sculpt_btn = egui::Button::new("🏔 Esculpir")
                        .fill(if self.sculpt_mode { egui::Color32::from_rgb(180, 100, 22) } else { egui::Color32::from_rgb(35, 42, 58) });
                    if ui.add(sculpt_btn).clicked() {
                        self.sculpt_mode = !self.sculpt_mode;
                        if self.sculpt_mode {
                            self.toast("Modo Esculpido activo: Clic Izquierdo y arrastra sobre el terreno");
                        }
                    }

                    ui.separator();
                    // Render Quality & Debug Toggles
                    ui.checkbox(&mut self.enable_shadows, "Sombras");
                    ui.checkbox(&mut self.enable_bloom, "Bloom");
                    ui.checkbox(&mut self.show_grid, "Grid");
                    ui.checkbox(&mut self.mobile_touch_preview, "Móvil");

                    egui::ComboBox::from_id_salt("debug_view")
                        .width(80.0)
                        .selected_text(match self.debug_mode {
                            RenderDebugMode::LitPbr => "Lit PBR",
                            RenderDebugMode::Unlit => "Unlit",
                            RenderDebugMode::Normals => "Normals",
                            RenderDebugMode::Shadows => "Shadows",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.debug_mode, RenderDebugMode::LitPbr, "Lit PBR");
                            ui.selectable_value(&mut self.debug_mode, RenderDebugMode::Unlit, "Unlit");
                            ui.selectable_value(&mut self.debug_mode, RenderDebugMode::Normals, "Normals");
                            ui.selectable_value(&mut self.debug_mode, RenderDebugMode::Shadows, "Shadows");
                        });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.colored_label(
                            egui::Color32::from_rgb(110, 231, 183),
                            format!("{:.0} FPS ({:.1}ms)", self.fps_smooth, self.frame_ms_smooth),
                        );
                    });
                });

                // Live Terrain Sculpting sub-bar when active!
                if self.sculpt_mode {
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.strong(egui::RichText::new("🏔 Brocha de Terreno:").color(egui::Color32::from_rgb(251, 191, 36)));
                        ui.selectable_value(&mut self.sculpt_brush, TerrainBrush::Raise, "⬆ Elevar");
                        ui.selectable_value(&mut self.sculpt_brush, TerrainBrush::Lower, "⬇ Bajar");
                        ui.selectable_value(&mut self.sculpt_brush, TerrainBrush::Smooth, "〰 Suavizar");
                        ui.selectable_value(&mut self.sculpt_brush, TerrainBrush::Flatten, "▬ Aplanar");
                        ui.add(egui::Slider::new(&mut self.sculpt_radius, 1.5..=14.0).text("Radio"));
                        ui.add(egui::Slider::new(&mut self.sculpt_strength, 0.03..=0.5).text("Fuerza"));
                        if ui.small_button("Reset Valle").clicked() {
                            self.terrain = EditableTerrain::default_valley(48, 48.0);
                            self.terrain_dirty = true;
                        }
                    });
                }
            });
    }

    fn draw_hierarchy_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("luro_hierarchy")
            .default_width(220.0)
            .frame(
                egui::Frame::none()
                    .fill(egui::Color32::from_rgb(20, 24, 34))
                    .inner_margin(egui::Margin::same(10.0))
                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(34, 41, 56))),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(egui::RichText::new("JERARQUÍA").size(12.0).color(egui::Color32::from_rgb(148, 163, 184)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!("{:?} · {}", self.world.mode, self.world.entity_count()))
                                .size(11.5)
                                .color(egui::Color32::from_rgb(56, 189, 248)),
                        );
                    });
                });
                ui.add_space(4.0);
                ui.add(egui::TextEdit::singleline(&mut self.hierarchy_filter).hint_text("🔍 Filtrar..."));
                ui.add_space(6.0);

                let filter = self.hierarchy_filter.to_lowercase();
                let entities = self.world.list_entities();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (uuid, name, parent) in entities {
                        if !filter.is_empty() && !name.to_lowercase().contains(&filter) {
                            continue;
                        }
                        let icon = if name.contains("Player") || name.contains("Hero") {
                            "🛡"
                        } else if name.contains("Light") || name.contains("Sun") {
                            "💡"
                        } else if name.contains("Water") || name.contains("Lagoon") {
                            "🌊"
                        } else if name.contains("Tree") || name.contains("Pine") {
                            "🌲"
                        } else if name.contains("Crystal") || name.contains("Coin") || name.contains("Chest") {
                            "💎"
                        } else if name.contains("Sentinel") || name.contains("Enemy") {
                            "👾"
                        } else if name.contains("House") || name.contains("Cottage") || name.contains("Tower") || name.contains("Portal") {
                            "🏰"
                        } else if name.contains("Terrain") || name.contains("Ground") {
                            "⛰"
                        } else {
                            "▪"
                        };
                        let indent = if parent.is_some() { "  └ " } else { "" };
                        let selected = self.session.selected_entity == Some(uuid);
                        if ui.selectable_label(selected, format!("{indent}{icon} {name}")).clicked() {
                            self.session.selected_entity = Some(uuid);
                            self.right_tab = RightTab::Inspector;
                        }
                    }
                });

                if let Some(sel) = self.session.selected_entity {
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.small_button("🎯 F").on_hover_text("Enfocar (F)").clicked() {
                            if let Some(e) = self.world.entity_by_uuid(sel) {
                                if let Ok(t) = self.world.ecs.get::<&Transform3D>(e) {
                                    self.camera.target = t.position;
                                    self.camera.position = t.position + Vec3::new(0.0, 4.0, 7.0);
                                }
                            }
                        }
                        if ui.small_button("📋 Dup").on_hover_text("Duplicar (Ctrl+D)").clicked() {
                            self.duplicate_selected();
                        }
                        if ui.small_button("🗑 Del").clicked() {
                            let before = self.world.to_scene_document();
                            self.world.despawn_by_uuid(sel);
                            let after = self.world.to_scene_document();
                            self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                                label: "Delete".into(),
                                before,
                                after,
                            });
                            self.session.selected_entity = None;
                        }
                    });
                }
            });
    }

    fn draw_right_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("luro_right_panel")
            .default_width(340.0)
            .min_width(285.0)
            .frame(
                egui::Frame::none()
                    .fill(egui::Color32::from_rgb(20, 24, 34))
                    .inner_margin(egui::Margin::same(10.0))
                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(34, 41, 56))),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.right_tab, RightTab::AiCopilot, "✨ Copiloto IA");
                    ui.selectable_value(&mut self.right_tab, RightTab::Inspector, "⚙ Inspector");
                });
                ui.separator();

                match self.right_tab {
                    RightTab::AiCopilot => self.draw_ai_copilot_panel(ui),
                    RightTab::Inspector => self.draw_inspector_contents(ui),
                }
            });
    }

    fn draw_ai_copilot_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let presets = [
                ("🏔 +Montañas", "Crea 3 montañas en el terreno"),
                ("🌊 +Lago", "Agrega un lago de agua"),
                ("🌲 +Bosque", "Agrega un bosque de 8 arboles y 4 rocas"),
                ("🌙 Noche Neon", "Cambia el ambiente a noche neon y agrega una luz cyan"),
                ("🌅 Atardecer", "Cambia el ambiente a atardecer"),
                ("🏰 +Aldea", "Agrega una aldea de 3 casas y una torre"),
                ("👾 +Enemigos", "Agrega 3 enemigos patrullando"),
            ];
            for (label, prompt) in presets {
                if ui.small_button(label).clicked() {
                    self.send_ai_chat(prompt.to_string());
                }
            }
        });

        ui.add_space(6.0);

        let chat_height = (ui.available_height() - 102.0).max(120.0);
        egui::ScrollArea::vertical()
            .max_height(chat_height)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for entry in &self.chat_history {
                    let (bg, title, title_col) = if entry.is_user {
                        (egui::Color32::from_rgb(26, 48, 74), "Tú", egui::Color32::from_rgb(125, 211, 252))
                    } else {
                        (egui::Color32::from_rgb(28, 33, 46), "✦ Luro IA", egui::Color32::from_rgb(110, 231, 183))
                    };

                    egui::Frame::none()
                        .fill(bg)
                        .rounding(8.0)
                        .inner_margin(egui::Margin::same(9.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.strong(egui::RichText::new(title).size(12.0).color(title_col));
                                if let Some(badge) = &entry.badge {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.label(egui::RichText::new(badge).size(10.0).color(egui::Color32::from_rgb(167, 243, 208)));
                                    });
                                }
                            });
                            ui.add_space(2.0);
                            ui.label(egui::RichText::new(&entry.text).size(12.5));
                        });
                    ui.add_space(6.0);
                }
            });

        ui.separator();

        let edit_resp = ui.add(
            egui::TextEdit::multiline(&mut self.chat_input)
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .hint_text("Pide cambios en el proyecto: 'crea 2 montañas, agrega agua y pon noche neon'..."),
        );

        let enter_send = edit_resp.has_focus()
            && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);

        ui.horizontal(|ui| {
            let send_btn = egui::Button::new(egui::RichText::new("🚀 Ejecutar en Proyecto").strong().color(egui::Color32::WHITE))
                .fill(egui::Color32::from_rgb(14, 132, 196));
            if ui.add(send_btn).clicked() || enter_send {
                let text = std::mem::take(&mut self.chat_input);
                self.send_ai_chat(text);
            }
            if ui.small_button("🧪 QA").on_hover_text("Auditar escena con AI QA").clicked() {
                self.last_qa = Some(run_qa_audit(&self.world));
                self.bottom_tab = BottomTab::ProfilerQa;
            }
        });
    }

    fn draw_inspector_contents(&mut self, ui: &mut egui::Ui) {
        let Some(sel_uuid) = self.session.selected_entity else {
            ui.label("Selecciona un objeto en el Viewport 3D/2D o en Jerarquía para editar sus propiedades.");
            return;
        };
        let Some(entity) = self.world.entity_by_uuid(sel_uuid) else {
            self.session.selected_entity = None;
            return;
        };

        egui::ScrollArea::vertical().show(ui, |ui| {
            if let Ok(mut name) = self.world.ecs.get::<&mut Name>(entity) {
                ui.horizontal(|ui| {
                    ui.label("Nombre:");
                    ui.text_edit_singleline(&mut name.0);
                });
            }

            ui.add_space(5.0);
            egui::CollapsingHeader::new("Transform")
                .default_open(true)
                .show(ui, |ui| {
                    let mut changed = false;
                    let mut before_t = Transform3D::default();
                    let mut after_t = Transform3D::default();

                    if let Ok(mut t) = self.world.ecs.get::<&mut Transform3D>(entity) {
                        before_t = *t;
                        ui.horizontal(|ui| {
                            ui.label("Pos");
                            changed |= ui.add(egui::DragValue::new(&mut t.position.x).speed(0.1).prefix("X:")).changed();
                            changed |= ui.add(egui::DragValue::new(&mut t.position.y).speed(0.1).prefix("Y:")).changed();
                            changed |= ui.add(egui::DragValue::new(&mut t.position.z).speed(0.1).prefix("Z:")).changed();
                        });

                        let (mut rx, mut ry, mut rz) = t.rotation.to_euler(EulerRot::XYZ);
                        let (mut dx, mut dy, mut dz) = (rx.to_degrees(), ry.to_degrees(), rz.to_degrees());
                        let mut rot_c = false;
                        ui.horizontal(|ui| {
                            ui.label("Rot");
                            rot_c |= ui.add(egui::DragValue::new(&mut dx).speed(1.0).prefix("X:")).changed();
                            rot_c |= ui.add(egui::DragValue::new(&mut dy).speed(1.0).prefix("Y:")).changed();
                            rot_c |= ui.add(egui::DragValue::new(&mut dz).speed(1.0).prefix("Z:")).changed();
                        });
                        if rot_c {
                            rx = dx.to_radians();
                            ry = dy.to_radians();
                            rz = dz.to_radians();
                            t.rotation = Quat::from_euler(EulerRot::XYZ, rx, ry, rz);
                            changed = true;
                        }

                        ui.horizontal(|ui| {
                            ui.label("Scl");
                            changed |= ui.add(egui::DragValue::new(&mut t.scale.x).speed(0.05).prefix("X:")).changed();
                            changed |= ui.add(egui::DragValue::new(&mut t.scale.y).speed(0.05).prefix("Y:")).changed();
                            changed |= ui.add(egui::DragValue::new(&mut t.scale.z).speed(0.05).prefix("Z:")).changed();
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

            if let Ok(mut mesh) = self.world.ecs.get::<&mut MeshComponent>(entity) {
                egui::CollapsingHeader::new("Modelo 3D & Material PBR")
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Mesh:");
                            ui.text_edit_singleline(&mut mesh.mesh_uri);
                        });
                        let current_mat = mesh.material_uri.clone().unwrap_or_else(|| "(Auto)".into());
                        egui::ComboBox::from_label("Textura PBR")
                            .selected_text(current_mat)
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(mesh.material_uri.is_none(), "(Auto)").clicked() {
                                    mesh.material_uri = None;
                                }
                                for m in ["tex://grass", "tex://stone", "tex://wood", "tex://metal", "tex://crystal"] {
                                    if ui.selectable_label(mesh.material_uri.as_deref() == Some(m), m).clicked() {
                                        mesh.material_uri = Some(m.to_string());
                                    }
                                }
                            });
                        ui.horizontal(|ui| {
                            ui.label("Tint:");
                            ui.color_edit_button_rgba_unmultiplied(&mut mesh.base_color);
                        });
                        ui.add(egui::Slider::new(&mut mesh.metallic, 0.0..=1.0).text("Metallic"));
                        ui.add(egui::Slider::new(&mut mesh.roughness, 0.05..=1.0).text("Roughness"));
                        ui.checkbox(&mut mesh.cast_shadows, "Proyectar Sombras");
                    });
            }

            if let Ok(mut light) = self.world.ecs.get::<&mut LightComponent>(entity) {
                egui::CollapsingHeader::new("Iluminación")
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Color:");
                            ui.color_edit_button_rgb(&mut light.color);
                        });
                        ui.add(egui::Slider::new(&mut light.intensity, 0.0..=8.0).text("Intensidad"));
                    });
            }

            if let Ok(mut sprite) = self.world.ecs.get::<&mut SpriteComponent>(entity) {
                egui::CollapsingHeader::new("Sprite 2D")
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Textura:");
                            ui.text_edit_singleline(&mut sprite.texture_path);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Tint:");
                            ui.color_edit_button_rgba_unmultiplied(&mut sprite.color);
                        });
                        ui.checkbox(&mut sprite.flip_x, "Flip X");
                        ui.checkbox(&mut sprite.flip_y, "Flip Y");
                    });
            }

            if let Ok(mut rb) = self.world.ecs.get::<&mut RigidBodyKind>(entity) {
                egui::CollapsingHeader::new("Física Rapier")
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut *rb, RigidBodyKind::Static, "Static");
                            ui.selectable_value(&mut *rb, RigidBodyKind::Dynamic, "Dynamic");
                            ui.selectable_value(&mut *rb, RigidBodyKind::Kinematic, "Kinematic");
                        });
                    });
            }

            if let Ok(mut scripts) = self.world.ecs.get::<&mut ScriptList>(entity) {
                egui::CollapsingHeader::new(format!("Scripts ({})", scripts.0.len()))
                    .default_open(true)
                    .show(ui, |ui| {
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
            }

            ui.add_space(8.0);
            if ui.button("⭐ Promover al Luro Vault (0 tokens)").clicked() {
                self.promote_selected_to_vault();
            }
        });
    }

    fn draw_bottom_dock(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("luro_bottom_dock")
            .resizable(true)
            .default_height(185.0)
            .frame(
                egui::Frame::none()
                    .fill(egui::Color32::from_rgb(17, 21, 30))
                    .inner_margin(egui::Margin::same(9.0))
                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(34, 41, 56))),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.bottom_tab, BottomTab::Assets, "🎨 Assets 3D/2D");
                    ui.selectable_value(&mut self.bottom_tab, BottomTab::LuauEditor, "📜 Editor Luau");
                    ui.selectable_value(&mut self.bottom_tab, BottomTab::ProfilerQa, "📊 Profiler & AI QA");
                    ui.selectable_value(&mut self.bottom_tab, BottomTab::Vault, "📦 Luro Vault");
                    ui.selectable_value(&mut self.bottom_tab, BottomTab::Export, "🚢 Exportar (Steam/Móvil)");
                    ui.selectable_value(&mut self.bottom_tab, BottomTab::Console, format!("🖥 Consola ({})", self.console_logs.len()));
                    ui.selectable_value(&mut self.bottom_tab, BottomTab::AiSettings, "🔌 IA Config");
                });
                ui.separator();

                match self.bottom_tab {
                    BottomTab::Assets => self.draw_asset_palette_tab(ui),
                    BottomTab::LuauEditor => self.draw_luau_editor_tab(ui),
                    BottomTab::ProfilerQa => self.draw_profiler_qa_tab(ui),
                    BottomTab::Vault => self.draw_vault_tab(ui),
                    BottomTab::Export => self.draw_export_tab(ui),
                    BottomTab::Console => self.draw_console_tab(ui),
                    BottomTab::AiSettings => self.draw_ai_settings_tab(ui),
                }
            });
    }

    fn draw_asset_palette_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Importar .glb/.gltf:");
            ui.text_edit_singleline(&mut self.import_glb_path);
            if ui.small_button("➕ Colocar Modelo").clicked() {
                let p = self.import_glb_path.clone();
                self.spawn_asset("GltfModel", &p, [1.0, 1.0, 1.0, 1.0], 0.0, false, None);
            }
        });
        ui.add_space(4.0);
        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal(|ui| {
                let cards: &[(&str, &str, &str, f32, bool, Option<&str>)] = &[
                    ("🛡 Héroe", "Hero", "builtin://hero", 0.85, false, None),
                    ("🌲 Pino", "PineTree", "builtin://pine_tree", 0.0, false, None),
                    ("🏠 Casa", "Cottage", "builtin://house", 0.0, false, None),
                    ("🗼 Torre", "WatchTower", "builtin://tower", 0.0, false, None),
                    ("🏛 Portal", "RuinPortal", "builtin://ruin_arch", 0.0, false, None),
                    ("🌊 Agua", "WaterLagoon", "builtin://water", 0.12, false, None),
                    ("💡 Luz", "PointLight", "point_light", 2.8, false, None),
                    ("💎 Cristal", "Crystal", "builtin://crystal", 0.45, false, Some("Collectible")),
                    ("👾 Centinela", "Sentinel", "builtin://sentinel", 1.25, false, Some("Enemy")),
                    ("🧰 Cofre", "Chest", "builtin://chest", 0.0, false, Some("Collectible")),
                    ("🪨 Roca", "Boulder", "builtin://rock", 0.0, false, None),
                    ("📦 Caja", "WoodCrate", "builtin://crate_wood", 1.2, true, None),
                    ("🖼 Sprite 2D", "Sprite2D", "sprite2d", 0.0, false, None),
                ];

                for &(label, name, uri, y, dynamic, tag) in cards {
                    let btn = egui::Button::new(egui::RichText::new(label).size(12.5))
                        .min_size(egui::vec2(96.0, 52.0));
                    if ui.add(btn).clicked() {
                        let col = if uri == "point_light" { [1.0, 0.78, 0.35, 1.0] } else { [1.0, 1.0, 1.0, 1.0] };
                        self.spawn_asset(name, uri, col, y, dynamic, tag);
                    }
                }
            });
        });
    }

    fn draw_luau_editor_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Script URI:");
            ui.text_edit_singleline(&mut self.luau_script_name);
            if ui.button("✅ Validar, Registrar y Adjuntar").clicked() {
                match self.scripts.register_script(&self.luau_script_name, &self.luau_code) {
                    Ok(()) => {
                        let name = self.luau_script_name.clone();
                        self.attach_script_to_selected(&name);
                        self.luau_status = format!("✅ '{}' compilado y validado en sandbox (--!strict OK)", name);
                    }
                    Err(e) => {
                        self.luau_status = format!("❌ {e}");
                    }
                }
            }
            if !self.luau_status.is_empty() {
                ui.label(&self.luau_status);
            }
        });
        egui::ScrollArea::vertical().max_height(105.0).show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut self.luau_code)
                    .code_editor()
                    .desired_width(f32::INFINITY)
                    .desired_rows(4),
            );
        });
    }

    fn draw_profiler_qa_tab(&mut self, ui: &mut egui::Ui) {
        ui.columns(2, |cols| {
            // Left: Real-time Frame Time Sparkline Graph
            cols[0].horizontal(|ui| {
                ui.strong("Frame Time (ms):");
                ui.colored_label(
                    egui::Color32::from_rgb(110, 231, 183),
                    format!(
                        "{:.1}ms ({:.0} FPS) | Draw Calls: {} | Entidades: {}",
                        self.frame_ms_smooth, self.fps_smooth, self.last_stats.draw_calls, self.world.entity_count()
                    ),
                );
            });
            let graph_size = egui::vec2(cols[0].available_width(), 92.0);
            let (rect, _) = cols[0].allocate_exact_size(graph_size, egui::Sense::hover());
            let painter = cols[0].painter();
            painter.rect_filled(rect, 6.0, egui::Color32::from_rgb(12, 16, 24));
            let target_y = rect.max.y - (16.6 / 33.3) * rect.height();
            painter.line_segment(
                [egui::pos2(rect.min.x, target_y), egui::pos2(rect.max.x, target_y)],
                egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(56, 189, 248, 90)),
            );
            let count = self.frame_history_ms.len().max(2);
            let step_x = rect.width() / (count - 1) as f32;
            let points: Vec<egui::Pos2> = self
                .frame_history_ms
                .iter()
                .enumerate()
                .map(|(i, &ms)| {
                    let norm = (ms / 33.3).clamp(0.0, 1.0);
                    egui::pos2(rect.min.x + i as f32 * step_x, rect.max.y - norm * rect.height())
                })
                .collect();
            painter.add(egui::Shape::line(
                points,
                egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(52, 211, 153)),
            ));

            // Right: AI QA Playtester Audit
            cols[1].horizontal(|ui| {
                ui.strong("AI QA Playtester (Steam + Móvil)");
                if ui.small_button("🧪 Auditar Escena").clicked() {
                    self.last_qa = Some(run_qa_audit(&self.world));
                }
            });
            if let Some(qa) = &self.last_qa {
                cols[1].colored_label(
                    egui::Color32::from_rgb(110, 231, 183),
                    format!(
                        "Calificación: {} ({}/100) · Móvil Ready: {}",
                        qa.grade,
                        qa.score,
                        if qa.mobile_ready { "SÍ" } else { "Optimizar" }
                    ),
                );
                egui::ScrollArea::vertical().max_height(75.0).show(&mut cols[1], |ui| {
                    for s in &qa.strengths {
                        ui.label(egui::RichText::new(format!("✅ {s}")).size(11.5));
                    }
                    for issue in &qa.issues {
                        ui.colored_label(
                            egui::Color32::from_rgb(251, 191, 36),
                            format!("[{}] {} → {}", issue.severity, issue.message, issue.suggestion),
                        );
                    }
                });
            } else {
                cols[1].label("Pulsa 'Auditar Escena' para verificar jugabilidad, iluminación, física y presupuesto de FPS móvil.");
            }
        });
    }

    fn draw_export_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let targets = [
                ("🖥 Exportar Steam (Windows)", "steam-windows"),
                ("🐧 Exportar Steam (Linux/Deck)", "steam-linux"),
                ("🍎 Exportar Steam (macOS)", "steam-macos"),
                ("🤖 Exportar Android (APK/AAB)", "android"),
                ("📱 Exportar iOS (Metal/Xcode)", "ios"),
            ];
            for (label, target) in targets {
                if ui.button(label).clicked() {
                    let doc = self.world.to_scene_document();
                    let dir = PathBuf::from("dist").join(target);
                    let _ = std::fs::create_dir_all(&dir);
                    match pack_scene_to_lpak(&doc, dir.join("game.lpak")) {
                        Ok(sha) => {
                            if target.starts_with("steam") {
                                let _ = std::fs::write(dir.join("steam_appid.txt"), "480\n");
                                let _ = std::fs::create_dir_all(dir.join("workshop_mods"));
                            } else if target == "android" {
                                let _ = std::fs::create_dir_all(dir.join("app/src/main/assets"));
                                let _ = std::fs::copy(dir.join("game.lpak"), dir.join("app/src/main/assets/game.lpak"));
                            }
                            self.export_status = format!("✅ Exportado dist/{target}/game.lpak (SHA-256: {})", &sha[..16]);
                            self.toast(format!("Build {target} generado en dist/{target}"));
                        }
                        Err(e) => self.export_status = format!("❌ Error: {e}"),
                    }
                }
            }
        });
        if !self.export_status.is_empty() {
            ui.add_space(6.0);
            ui.colored_label(egui::Color32::from_rgb(110, 231, 183), &self.export_status);
        }
    }

    fn draw_vault_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Buscar:");
            ui.text_edit_singleline(&mut self.vault_search);
            ui.colored_label(
                egui::Color32::from_rgb(110, 231, 183),
                format!(
                    "{} items · {} reuses · ~{} tokens ahorrados",
                    self.vault.len(),
                    self.vault.stats.total_reuses,
                    self.vault.stats.estimated_tokens_saved
                ),
            );
        });
        let entries: Vec<AssetManifest> = if self.vault_search.trim().is_empty() {
            self.vault.all_entries().into_iter().cloned().collect()
        } else {
            self.vault
                .search(&VaultQuery::from_text(&self.vault_search))
                .into_iter()
                .map(|m| m.manifest)
                .collect()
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

    fn draw_console_tab(&self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
            for line in &self.console_logs {
                let color = if line.contains("Error") {
                    egui::Color32::from_rgb(252, 129, 129)
                } else if line.contains("AI Copilot") || line.contains("Vault") {
                    egui::Color32::from_rgb(110, 231, 183)
                } else {
                    egui::Color32::from_rgb(203, 213, 225)
                };
                ui.colored_label(color, egui::RichText::new(line).monospace().size(12.0));
            }
        });
    }

    fn draw_ai_settings_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Presupuesto:");
            ui.selectable_value(&mut self.ai_budget, AiBudgetMode::ZeroCostLocal, "$0 Solo Local/Vault");
            ui.selectable_value(&mut self.ai_budget, AiBudgetMode::Balanced, "Balanceado");
            ui.selectable_value(&mut self.ai_budget, AiBudgetMode::MaxCreative, "Máx. Creativo");
            ui.separator();
            ui.label("Proveedor:");
            ui.selectable_value(&mut self.provider_choice, ProviderChoice::NoneOffline, "Offline ($0)");
            ui.selectable_value(&mut self.provider_choice, ProviderChoice::OllamaLocal, "Ollama Local");
            ui.selectable_value(&mut self.provider_choice, ProviderChoice::ByokOpenAi, "API BYOK");
        });
        match self.provider_choice {
            ProviderChoice::NoneOffline => {
                ui.label("Modo offline $0: Copiloto IA + Luro Vault + World Dressing + Esculpido IA funcionan al instante sin gastar API.");
            }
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
        }
    }
}

impl eframe::App for LuroEditorApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().clamp(0.0001, 0.05);
        self.last_frame = now;
        let ms = dt * 1000.0;
        self.fps_smooth = self.fps_smooth * 0.90 + (1.0 / dt) * 0.10;
        self.frame_ms_smooth = self.frame_ms_smooth * 0.90 + ms * 0.10;
        self.frame_history_ms.push_back(ms);
        if self.frame_history_ms.len() > 110 {
            self.frame_history_ms.pop_front();
        }

        // Standard Pro Editor Hotkeys (W/E/R gizmos, F focus, Ctrl+D duplicate, Ctrl+Z/Y undo/redo, Del)
        if !ctx.wants_keyboard_input() && self.session.play_state == EditorPlayState::Editing {
            let mut want_dup = false;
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
                if !i.pointer.secondary_down() {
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
                    if i.key_pressed(egui::Key::F) {
                        want_focus = true;
                    }
                }
                if i.key_pressed(egui::Key::Delete) {
                    if let Some(sel) = self.session.selected_entity.take() {
                        let before = self.world.to_scene_document();
                        self.world.despawn_by_uuid(sel);
                        let after = self.world.to_scene_document();
                        self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                            label: "Delete".into(),
                            before,
                            after,
                        });
                    }
                }
            });
            if want_dup {
                self.duplicate_selected();
            }
            if want_focus {
                if let Some(sel) = self.session.selected_entity {
                    if let Some(e) = self.world.entity_by_uuid(sel) {
                        if let Ok(t) = self.world.ecs.get::<&Transform3D>(e) {
                            self.camera.target = t.position;
                            self.camera.position = t.position + Vec3::new(0.0, 4.0, 7.5);
                        }
                    }
                }
            }
        }

        if self.session.play_state == EditorPlayState::Playing {
            self.sync_keyboard_input(ctx);
            self.step_play_mode(dt);
        }

        self.draw_top_bar(ctx);
        self.draw_hierarchy_panel(ctx);
        self.draw_right_panel(ctx);
        self.draw_bottom_dock(ctx);

        // Central AAA GPU Viewport
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(egui::Color32::from_rgb(12, 16, 22)))
            .show(ctx, |ui| {
                let avail = ui.available_size();
                let ppp = ctx.pixels_per_point();
                let px_w = (avail.x * ppp).round().max(64.0) as u32;
                let px_h = (avail.y * ppp).round().max(64.0) as u32;
                self.camera.aspect_ratio = (px_w as f32) / (px_h.max(1) as f32);

                if let Some(render_state) = frame.wgpu_render_state() {
                    if self.terrain_dirty {
                        self.renderer.upload_mesh(
                            &render_state.device,
                            "procedural://terrain",
                            &self.terrain.build_mesh(),
                        );
                        self.terrain_dirty = false;
                    }

                    self.ensure_viewport_target(render_state, px_w, px_h);
                    if let Some(target) = &self.viewport_target {
                        self.last_stats = self.renderer.render_to_view(
                            &render_state.device,
                            &render_state.queue,
                            &target.view,
                            target.width,
                            target.height,
                            &self.world,
                            &self.camera,
                            RenderOverlayOptions {
                                show_grid: self.show_grid,
                                show_colliders: self.show_colliders,
                                enable_shadows: self.enable_shadows,
                                enable_bloom: self.enable_bloom,
                                enable_particles: self.enable_particles,
                                debug_mode: self.debug_mode,
                                active_gizmo_axis: self.active_gizmo_axis,
                                selected_entity: if self.session.play_state == EditorPlayState::Editing && !self.sculpt_mode {
                                    self.session.selected_entity
                                } else {
                                    None
                                },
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

                        // Viewport Zoom + Unreal-style Fly Camera (RMB + WASD/QE)
                        if response.hovered() {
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
                                    if !ctx.wants_keyboard_input() && self.session.play_state == EditorPlayState::Editing {
                                        let (mut fwd, mut rgt, mut up, mut boost) = (0.0, 0.0, 0.0, 1.0);
                                        ctx.input(|i| {
                                            if i.key_down(egui::Key::W) { fwd += 1.0; }
                                            if i.key_down(egui::Key::S) { fwd -= 1.0; }
                                            if i.key_down(egui::Key::D) { rgt += 1.0; }
                                            if i.key_down(egui::Key::A) { rgt -= 1.0; }
                                            if i.key_down(egui::Key::E) { up += 1.0; }
                                            if i.key_down(egui::Key::Q) { up -= 1.0; }
                                            if i.modifiers.shift { boost = 2.2; }
                                        });
                                        if fwd != 0.0 || rgt != 0.0 || up != 0.0 {
                                            self.camera.fly_move(fwd, rgt, up, self.fly_speed * boost, dt);
                                        }
                                    }
                                }
                                SceneMode::D2 => self.camera.pan(delta.x, delta.y, SceneMode::D2),
                            }
                        } else if response.dragged_by(egui::PointerButton::Middle) {
                            let delta = response.drag_delta();
                            self.camera.pan(delta.x, delta.y, self.world.mode);
                        }

                        // Live Terrain Sculpting OR Draggable 3D Gizmos OR Entity Picking
                        if self.session.play_state == EditorPlayState::Editing {
                            if self.sculpt_mode && self.world.mode == SceneMode::D3 {
                                if response.dragged_by(egui::PointerButton::Primary)
                                    || response.clicked_by(egui::PointerButton::Primary)
                                {
                                    if let Some(pos) = response.interact_pointer_pos() {
                                        let nx = (pos.x - rect.min.x) / rect.width().max(1.0);
                                        let ny = (pos.y - rect.min.y) / rect.height().max(1.0);
                                        let (origin, dir) = self.camera.screen_to_ray(nx, ny, SceneMode::D3);
                                        if let Some(hit) = self.camera.ray_plane_y(origin, dir, 0.0) {
                                            self.terrain.sculpt(
                                                hit.x,
                                                hit.z,
                                                self.sculpt_radius,
                                                self.sculpt_strength,
                                                self.sculpt_brush,
                                            );
                                            self.terrain_dirty = true;
                                        }
                                    }
                                }
                            } else {
                                // Check gizmo axis hit on drag start
                                if response.drag_started_by(egui::PointerButton::Primary) {
                                    if let (Some(sel), Some(pos)) = (self.session.selected_entity, response.interact_pointer_pos()) {
                                        if let Some(e) = self.world.entity_by_uuid(sel) {
                                            if let Ok(t) = self.world.ecs.get::<&Transform3D>(e) {
                                                let nx = (pos.x - rect.min.x) / rect.width().max(1.0);
                                                let ny = (pos.y - rect.min.y) / rect.height().max(1.0);
                                                let (ro, rd) = self.camera.screen_to_ray(nx, ny, self.world.mode);
                                                let axis = self.camera.pick_gizmo_axis(ro, rd, t.position, 2.0);
                                                self.active_gizmo_axis = axis;
                                                if axis != GizmoAxis::None {
                                                    self.gizmo_drag_start_transform = Some(*t);
                                                }
                                            }
                                        }
                                    }
                                }

                                // Dragging selected entity along active X/Y/Z Gizmo axis!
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

                                // Commit Undo entry when Gizmo drag finishes
                                if response.drag_stopped_by(egui::PointerButton::Primary) {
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

                                // Regular click selection
                                if response.clicked_by(egui::PointerButton::Primary) {
                                    if let Some(pos) = response.interact_pointer_pos() {
                                        let nx = (pos.x - rect.min.x) / rect.width().max(1.0);
                                        let ny = (pos.y - rect.min.y) / rect.height().max(1.0);
                                        let (origin, dir) = self.camera.screen_to_ray(nx, ny, self.world.mode);
                                        let picked = self.world.pick_entity_ray(origin, dir);
                                        self.session.selected_entity = picked;
                                        if picked.is_some() {
                                            self.right_tab = RightTab::Inspector;
                                        }
                                    }
                                }
                            }
                        }

                        // Viewport Top-Left Status Pill
                        let pill_rect = egui::Rect::from_min_size(rect.min + egui::vec2(12.0, 12.0), egui::vec2(385.0, 26.0));
                        ui.painter().rect_filled(pill_rect, 6.0, egui::Color32::from_rgba_unmultiplied(12, 16, 26, 200));
                        let mode_label = if self.sculpt_mode {
                            "🏔 ESCULPIENDO TERRENO · Clic Izq: Esculpir · Clic Der: Cámara"
                        } else {
                            match self.session.play_state {
                                EditorPlayState::Editing => "EDITOR · RMB+WASD: Volar · Arrastra flechas XYZ: Mover · W/E/R",
                                EditorPlayState::Playing => "▶ JUGANDO · WASD Mover · Shift Correr · Espacio Saltar",
                                EditorPlayState::Paused => "⏸ PAUSADO",
                            }
                        };
                        ui.painter().text(
                            pill_rect.left_center() + egui::vec2(10.0, 0.0),
                            egui::Align2::LEFT_CENTER,
                            mode_label,
                            egui::FontId::proportional(11.5),
                            egui::Color32::from_rgb(226, 232, 240),
                        );

                        // Play Mode Score HUD
                        if self.session.play_state == EditorPlayState::Playing {
                            let score_rect = egui::Rect::from_min_size(egui::pos2(rect.max.x - 165.0, rect.min.y + 12.0), egui::vec2(153.0, 32.0));
                            ui.painter().rect_filled(score_rect, 8.0, egui::Color32::from_rgba_unmultiplied(16, 155, 98, 225));
                            ui.painter().text(
                                score_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                format!("💎 Puntos: {}", self.stdlib.score),
                                egui::FontId::proportional(14.0),
                                egui::Color32::WHITE,
                            );
                        }

                        // Toast notification
                        if let Some((msg, at)) = &self.toast_msg {
                            if at.elapsed().as_secs_f32() < 3.5 {
                                let toast_rect = egui::Rect::from_center_size(egui::pos2(rect.center().x, rect.max.y - 26.0), egui::vec2(420.0, 28.0));
                                ui.painter().rect_filled(toast_rect, 14.0, egui::Color32::from_rgba_unmultiplied(14, 116, 144, 232));
                                ui.painter().text(toast_rect.center(), egui::Align2::CENTER_CENTER, msg, egui::FontId::proportional(12.5), egui::Color32::WHITE);
                            }
                        }

                        // Mobile Touch Emulator Overlay
                        if self.mobile_touch_preview {
                            let pad_center = egui::pos2(rect.min.x + 85.0, rect.max.y - 85.0);
                            ui.painter().circle_stroke(pad_center, 52.0_f32, egui::Stroke::new(2.0_f32, egui::Color32::from_white_alpha(150)));
                            ui.painter().circle_filled(pad_center, 20.0_f32, egui::Color32::from_white_alpha(115));
                            let jump_center = egui::pos2(rect.max.x - 85.0, rect.max.y - 85.0);
                            ui.painter().circle_filled(jump_center, 34.0_f32, egui::Color32::from_rgba_unmultiplied(16, 185, 129, 175));
                            ui.painter().text(jump_center, egui::Align2::CENTER_CENTER, "JUMP", egui::FontId::proportional(13.0), egui::Color32::WHITE);
                        }
                    }
                }
            });

        ctx.request_repaint();
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Luro Engine Pro — 2D/3D PBR Editor & AI Copilot")
            .with_inner_size([1500.0, 920.0])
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
