//! Luro Engine Visual Editor — Native `eframe`/`egui` + `wgpu` 2D/3D Viewport.
//!
//! Features:
//! - Live 2D & 3D PBR `wgpu` viewport rendered offscreen into an `egui` texture (60+ FPS)
//! - Unity-style Hierarchy, Component Inspector, Undo/Redo, and Play/Pause/Stop snapshots
//! - Orbit/Pan/Zoom camera + Click-to-Select raycast picking + XYZ Axis Gizmo + Collider wireframes
//! - Built-in Luro Vault Browser (0-token local reuse) + Promote-to-Vault
//! - AI Studio (Resolve-Before-Generate) + Zero-to-100 AI Director + Mobile Touch Emulator

use eframe::egui;
use glam::{EulerRot, Quat, Vec3};
use luro_ai::{
    AiDirector, AiProvider, GenerationRequest, OllamaProvider, OpenAiCompatibleProvider,
    ResolutionOutcome, ResolveBeforeGenerate,
};
use luro_audio::{AudioEngine, ProceduralSfxPreset};
use luro_core::{
    AiBudgetMode, ColliderShape, EntityBlueprint, LightComponent, LightKind, LuroWorld,
    MeshComponent, Name, RigidBodyKind, SceneDocument, SceneMode, ScriptAttachment, ScriptList,
    SpriteComponent, Tag, Transform3D,
};
use luro_editor::{EditorPlayState, EditorSession, GizmoMode};
use luro_input::{InputMap, InputSource, InputState};
use luro_physics::PhysicsWorld;
use luro_render::{FrameStats, RenderOverlayOptions, ViewportCamera, WgpuSceneRenderer};
use luro_runtime::{pack_scene_to_lpak, LuroRuntime};
use luro_scripting::{SandboxPolicy, ScriptHost};
use luro_stdlib::{procedural, CapabilityMode, StdlibRuntimeState};
use luro_vault::{AssetKind, AssetManifest, AssetOrigin, VaultIndex, VaultQuery};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BottomTab {
    Vault,
    AiStudio,
    ZeroToHundred,
    Console,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProviderChoice {
    NoneOffline,
    OllamaLocal,
    ByokOpenAi,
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
    physics: PhysicsWorld,
    stdlib: StdlibRuntimeState,
    scripts: ScriptHost,
    input: InputState,
    audio: AudioEngine,
    vault: VaultIndex,

    // Editor toggles & state
    show_grid: bool,
    show_colliders: bool,
    mobile_touch_preview: bool,
    scene_path: String,
    hierarchy_filter: String,
    bottom_tab: BottomTab,
    last_frame: Instant,
    fps_smooth: f32,
    last_stats: FrameStats,
    console_logs: Vec<String>,

    // Vault & AI Studio UI state
    vault_search: String,
    ai_budget: AiBudgetMode,
    provider_choice: ProviderChoice,
    ollama_url: String,
    ollama_model: String,
    byok_url: String,
    byok_model: String,
    byok_key: String,
    ai_prompt: String,
    z2h_prompt: String,
    last_z2h_summary: String,
    export_status: String,
}

impl LuroEditorApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let render_state = cc
            .wgpu_render_state
            .as_ref()
            .expect("eframe must run with wgpu backend");

        let renderer = WgpuSceneRenderer::new(
            &render_state.device,
            &render_state.queue,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );

        let starter_scene = procedural::generate_3d_adventure_scene("LuroStarter3D", 42);
        let world = LuroWorld::from_scene(&starter_scene);

        let vault = VaultIndex::load_or_init(".luro/vault")
            .unwrap_or_else(|_| VaultIndex::with_stdlib());

        let mut logs = vec![
            format!(
                "[Engine] Luro Engine v{} initialized (wgpu + egui + Rapier + piccolo)",
                env!("CARGO_PKG_VERSION")
            ),
            format!(
                "[Vault] Local Luro Vault loaded: {} reusable capabilities (0 AI tokens).",
                vault.len()
            ),
            "[Controls] RMB Drag: Orbit | MMB Drag: Pan | Wheel: Zoom | LMB: Select | Play: WASD + Space".into(),
        ];

        // Allow passing a `.lscene` path as CLI arg to open directly
        let mut scene_path = "scenes/main.lscene".to_string();
        let mut active_world = world;
        let mut active_camera = ViewportCamera::default();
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
        Self {
            world: active_world,
            session: EditorSession::default(),
            camera: active_camera,
            renderer,
            viewport_target: None,
            physics: PhysicsWorld::new(mode),
            stdlib: StdlibRuntimeState::default(),
            scripts: ScriptHost::new(SandboxPolicy::default()),
            input: InputState::new(InputMap::default_action_map()),
            audio: AudioEngine::new_with_hardware(),
            vault,
            show_grid: true,
            show_colliders: false,
            mobile_touch_preview: false,
            scene_path,
            hierarchy_filter: String::new(),
            bottom_tab: BottomTab::Vault,
            last_frame: Instant::now(),
            fps_smooth: 60.0,
            last_stats: FrameStats::default(),
            console_logs: logs,
            vault_search: String::new(),
            ai_budget: AiBudgetMode::ZeroCostLocal,
            provider_choice: ProviderChoice::NoneOffline,
            ollama_url: "http://localhost:11434/api/generate".into(),
            ollama_model: "qwen2.5-coder:7b".into(),
            byok_url: "https://api.openai.com/v1".into(),
            byok_model: "gpt-4o-mini".into(),
            byok_key: String::new(),
            ai_prompt: "mover personaje en mundo 3d tercera persona".into(),
            z2h_prompt: "Un juego de aventura 3D en ruinas neon con monedas coleccionables y enemigos patrullando para Steam y moviles".into(),
            last_z2h_summary: String::new(),
            export_status: String::new(),
        }
    }

    fn log(&mut self, msg: impl Into<String>) {
        self.console_logs.push(msg.into());
        if self.console_logs.len() > 150 {
            self.console_logs.remove(0);
        }
    }

    fn load_scene_doc(&mut self, doc: SceneDocument, label: &str) {
        self.session = EditorSession::default();
        self.camera = match doc.mode {
            SceneMode::D2 => ViewportCamera::default_2d(),
            SceneMode::D3 => ViewportCamera::default(),
        };
        self.world = LuroWorld::from_scene(&doc);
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
            self.input.set_source(
                InputSource::Key("Space".into()),
                i.key_down(egui::Key::Space),
            );
        });
    }

    fn step_play_mode(&mut self, dt: f32) {
        self.stdlib.tick(&mut self.world, &self.input, dt);
        for ev in &self.stdlib.events_emitted {
            match ev.as_str() {
                "sfx:jump" => self.audio.play_procedural(ProceduralSfxPreset::Jump, 0.45),
                "sfx:coin" => self.audio.play_procedural(ProceduralSfxPreset::CoinPickup, 0.55),
                _ => {}
            }
        }
        self.physics.step(&mut self.world, dt);
        let report = self
            .scripts
            .tick_custom_scripts(&mut self.world, &self.input, dt);
        for msg in report.logs {
            self.log(format!("[Luau] {msg}"));
        }
        for err in report.errors {
            self.log(format!("[Luau Error] {err}"));
        }
        self.world.propagate_transforms();

        // Smooth camera follow on Player during Play Mode
        for (_e, (tag, t)) in self.world.ecs.query::<(&Tag, &Transform3D)>().iter() {
            if tag.0 == "Player" {
                match self.world.mode {
                    SceneMode::D3 => {
                        let desired_target = t.position + Vec3::new(0.0, 0.8, 0.0);
                        let desired_pos = t.position + Vec3::new(0.0, 4.8, 8.2);
                        self.camera.target = self.camera.target.lerp(desired_target, (dt * 6.0).min(1.0));
                        self.camera.position = self.camera.position.lerp(desired_pos, (dt * 4.5).min(1.0));
                    }
                    SceneMode::D2 => {
                        self.camera.target.x = self.camera.target.x + (t.position.x - self.camera.target.x) * (dt * 6.0).min(1.0);
                        self.camera.target.y = self.camera.target.y + (t.position.y - self.camera.target.y) * (dt * 6.0).min(1.0);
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

    fn spawn_primitive(&mut self, name: &str, mesh_uri: &str, color: [f32; 4], dynamic: bool) {
        let mut bp = EntityBlueprint::new(name);
        bp.transform = Transform3D::from_xyz(0.0, 2.0, 0.0);
        if mesh_uri == "sprite2d" {
            bp.transform = Transform3D::from_xyz(0.0, 0.0, 0.2);
            bp.sprite = Some(SpriteComponent {
                texture_path: "assets/sprites/player.png".into(),
                color,
                sorting_layer: 1,
                flip_x: false,
                flip_y: false,
            });
        } else {
            bp.mesh = Some(MeshComponent::primitive(mesh_uri, color));
            if dynamic {
                bp.rigid_body = Some(RigidBodyKind::Dynamic);
                bp.collider = Some(ColliderShape::Box {
                    half_extents: [0.5, 0.5, 0.5],
                });
            }
        }
        let uuid = bp.uuid;
        self.world.spawn_blueprint(&bp);
        self.world.propagate_transforms();
        self.session.selected_entity = Some(uuid);
        self.log(format!("[Editor] Spawned '{name}' ({mesh_uri})"));
    }

    fn attach_script_to_selected(&mut self, asset_id: &str) {
        let Some(selected_uuid) = self.session.selected_entity else {
            self.log("[Vault] Select an entity in Hierarchy first to attach a script.");
            return;
        };
        let Some(entity) = self.world.entity_by_uuid(selected_uuid) else {
            return;
        };
        let mut params = BTreeMap::new();
        if let Some(manifest) = self.vault.get(asset_id) {
            for (k, spec) in &manifest.parameters {
                params.insert(k.clone(), spec.default_value.clone());
            }
        }
        let mut attached = false;
        if let Ok(mut scripts) = self.world.ecs.get::<&mut ScriptList>(entity) {
            if !scripts.0.iter().any(|s| s.script_uri == asset_id) {
                scripts.0.push(ScriptAttachment {
                    script_uri: asset_id.to_string(),
                    params,
                });
                attached = true;
            }
        }
        if attached {
            self.vault.record_reuse(750);
            self.log(format!(
                "[Vault] Attached '{asset_id}' to selected entity (0 AI tokens)."
            ));
        }
    }

    fn promote_selected_to_vault(&mut self) {
        let Some(selected_uuid) = self.session.selected_entity else {
            return;
        };
        let Some(entity) = self.world.entity_by_uuid(selected_uuid) else {
            return;
        };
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
            summary: format!("Prefab '{name}' promoted from Luro Editor for 0-token reuse."),
            capabilities: vec![slug.clone(), "prefab".into()],
            tags: vec![slug, "prefab".into(), "user".into()],
            entry: format!("prefabs/{id}.lprefab"),
            parameters: BTreeMap::new(),
        };
        self.vault.register(manifest);
        self.log(format!(
            "[Vault] Promoted '{name}' as '{id}' to persistent local Luro Vault!"
        ));
    }

    fn draw_top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("luro_toolbar").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(egui::RichText::new("LURO ENGINE").color(egui::Color32::from_rgb(95, 200, 255)));
                ui.separator();

                if ui.button("New 3D").clicked() {
                    let doc = procedural::generate_3d_adventure_scene("Luro3D", 42);
                    self.load_scene_doc(doc, "Procedural 3D Adventure");
                }
                if ui.button("New 2D").clicked() {
                    let doc = procedural::generate_2d_scene("Luro2D", true);
                    self.load_scene_doc(doc, "2D Platformer");
                }
                if ui.button("Save .lscene").clicked() {
                    let doc = self.world.to_scene_document();
                    if let Some(parent) = PathBuf::from(&self.scene_path).parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    match doc.save_to_file(&self.scene_path) {
                        Ok(()) => self.log(format!("[Scene] Saved to '{}'", self.scene_path)),
                        Err(e) => self.log(format!("[Scene Error] {e}")),
                    }
                }
                if ui.button("Pack .lpak").clicked() {
                    let doc = self.world.to_scene_document();
                    let _ = std::fs::create_dir_all("dist");
                    match pack_scene_to_lpak(&doc, "dist/game.lpak") {
                        Ok(sha) => {
                            self.export_status = format!("Exported dist/game.lpak ({})", &sha[..10]);
                            self.log(format!("[Export] Packed dist/game.lpak (SHA-256: {})", &sha[..16]));
                        }
                        Err(e) => self.log(format!("[Export Error] {e}")),
                    }
                }

                ui.separator();

                // Play / Pause / Stop controls
                let is_playing = self.session.play_state == EditorPlayState::Playing;
                let play_btn = if is_playing {
                    egui::Button::new("⏸ Pause").fill(egui::Color32::from_rgb(45, 130, 75))
                } else {
                    egui::Button::new("▶ Play")
                };
                if ui.add(play_btn).clicked() {
                    match self.session.play_state {
                        EditorPlayState::Editing => {
                            self.session.enter_play_mode(&self.world);
                            self.physics.reset(self.world.mode);
                            self.stdlib.reset();
                            self.audio.play_procedural(ProceduralSfxPreset::UiClick, 0.3);
                            self.log("[Runtime] Entered Play Mode (WASD + Space to control Player).");
                        }
                        EditorPlayState::Playing => {
                            self.session.play_state = EditorPlayState::Paused;
                            self.log("[Runtime] Paused.");
                        }
                        EditorPlayState::Paused => {
                            self.session.play_state = EditorPlayState::Playing;
                            self.log("[Runtime] Resumed.");
                        }
                    }
                }
                if ui
                    .add_enabled(self.session.play_state != EditorPlayState::Editing, egui::Button::new("⏹ Stop"))
                    .clicked()
                {
                    if let Some(restored) = self.session.stop_play_mode() {
                        self.world = restored;
                        self.physics.reset(self.world.mode);
                        self.stdlib.reset();
                        self.log("[Runtime] Stopped — scene restored to pre-Play snapshot.");
                    }
                }

                ui.separator();

                ui.selectable_value(&mut self.session.gizmo_mode, GizmoMode::Translate, "Move");
                ui.selectable_value(&mut self.session.gizmo_mode, GizmoMode::Rotate, "Rotate");
                ui.selectable_value(&mut self.session.gizmo_mode, GizmoMode::Scale, "Scale");
                ui.checkbox(&mut self.show_grid, "Grid");
                ui.checkbox(&mut self.show_colliders, "Colliders");
                ui.checkbox(&mut self.mobile_touch_preview, "Mobile Touch");

                ui.separator();
                if ui.button("Undo").clicked() && self.session.undo_stack.undo(&mut self.world) {
                    self.log("[Editor] Undo");
                }
                if ui.button("Redo").clicked() && self.session.undo_stack.redo(&mut self.world) {
                    self.log("[Editor] Redo");
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!(
                        "{:.0} FPS | Draws: {} | Score: {} | Tokens Saved: {}",
                        self.fps_smooth,
                        self.last_stats.draw_calls,
                        self.stdlib.score,
                        self.vault.stats.estimated_tokens_saved
                    ));
                });
            });
        });
    }

    fn draw_hierarchy_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("luro_hierarchy")
            .default_width(230.0)
            .show(ctx, |ui| {
                ui.heading("Scene Hierarchy");
                ui.horizontal(|ui| {
                    ui.label("Mode:");
                    ui.strong(format!("{:?}", self.world.mode));
                    ui.label(format!("({} entities)", self.world.entity_count()));
                });
                ui.text_edit_singleline(&mut self.hierarchy_filter);

                ui.horizontal_wrapped(|ui| {
                    if ui.small_button("+Cube").clicked() {
                        self.spawn_primitive("Cube", "builtin://cube", [0.85, 0.52, 0.25, 1.0], true);
                    }
                    if ui.small_button("+Sphere").clicked() {
                        self.spawn_primitive("Sphere", "builtin://sphere", [0.30, 0.78, 0.95, 1.0], true);
                    }
                    if ui.small_button("+Capsule").clicked() {
                        self.spawn_primitive("Capsule", "builtin://capsule", [0.40, 0.88, 0.55, 1.0], false);
                    }
                    if ui.small_button("+Sprite").clicked() {
                        self.spawn_primitive("Sprite2D", "sprite2d", [1.0, 1.0, 1.0, 1.0], false);
                    }
                    if ui.small_button("+Light").clicked() {
                        let mut bp = EntityBlueprint::new("DirectionalLight");
                        bp.transform = Transform3D::from_xyz(8.0, 15.0, 8.0);
                        bp.light = Some(LightComponent {
                            kind: LightKind::Directional,
                            color: [1.0, 0.96, 0.9],
                            intensity: 2.0,
                            shadows: true,
                        });
                        let id = bp.uuid;
                        self.world.spawn_blueprint(&bp);
                        self.session.selected_entity = Some(id);
                    }
                });

                ui.separator();

                let filter = self.hierarchy_filter.to_lowercase();
                let entities = self.world.list_entities();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (uuid, name, parent) in entities {
                        if !filter.is_empty() && !name.to_lowercase().contains(&filter) {
                            continue;
                        }
                        let prefix = if parent.is_some() { "  └ " } else { "• " };
                        let selected = self.session.selected_entity == Some(uuid);
                        if ui.selectable_label(selected, format!("{prefix}{name}")).clicked() {
                            self.session.selected_entity = Some(uuid);
                        }
                    }
                });

                if let Some(sel) = self.session.selected_entity {
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Delete Selected").clicked() {
                            self.world.despawn_by_uuid(sel);
                            self.session.selected_entity = None;
                            self.log("[Editor] Deleted entity.");
                        }
                    });
                }
            });
    }

    fn draw_inspector_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("luro_inspector")
            .default_width(290.0)
            .show(ctx, |ui| {
                ui.heading("Inspector");
                ui.separator();

                let Some(sel_uuid) = self.session.selected_entity else {
                    ui.label("Select an entity in the Hierarchy or Viewport to inspect and edit its components.");
                    if !self.export_status.is_empty() {
                        ui.separator();
                        ui.colored_label(egui::Color32::LIGHT_GREEN, &self.export_status);
                    }
                    return;
                };

                let Some(entity) = self.world.entity_by_uuid(sel_uuid) else {
                    self.session.selected_entity = None;
                    return;
                };

                egui::ScrollArea::vertical().show(ui, |ui| {
                    // Name
                    if let Ok(mut name) = self.world.ecs.get::<&mut Name>(entity) {
                        ui.horizontal(|ui| {
                            ui.label("Name:");
                            ui.text_edit_singleline(&mut name.0);
                        });
                    }

                    // Transform
                    ui.separator();
                    ui.strong("Transform");
                    let mut transform_changed = false;
                    let mut before_t = Transform3D::default();
                    let mut after_t = Transform3D::default();

                    if let Ok(mut t) = self.world.ecs.get::<&mut Transform3D>(entity) {
                        before_t = *t;
                        ui.horizontal(|ui| {
                            ui.label("Pos:");
                            transform_changed |= ui.add(egui::DragValue::new(&mut t.position.x).speed(0.1).prefix("X:")).changed();
                            transform_changed |= ui.add(egui::DragValue::new(&mut t.position.y).speed(0.1).prefix("Y:")).changed();
                            transform_changed |= ui.add(egui::DragValue::new(&mut t.position.z).speed(0.1).prefix("Z:")).changed();
                        });

                        let (mut rx, mut ry, mut rz) = t.rotation.to_euler(EulerRot::XYZ);
                        let (mut dx, mut dy, mut dz) = (rx.to_degrees(), ry.to_degrees(), rz.to_degrees());
                        let mut rot_changed = false;
                        ui.horizontal(|ui| {
                            ui.label("Rot:");
                            rot_changed |= ui.add(egui::DragValue::new(&mut dx).speed(1.0).prefix("X:")).changed();
                            rot_changed |= ui.add(egui::DragValue::new(&mut dy).speed(1.0).prefix("Y:")).changed();
                            rot_changed |= ui.add(egui::DragValue::new(&mut dz).speed(1.0).prefix("Z:")).changed();
                        });
                        if rot_changed {
                            rx = dx.to_radians();
                            ry = dy.to_radians();
                            rz = dz.to_radians();
                            t.rotation = Quat::from_euler(EulerRot::XYZ, rx, ry, rz);
                            transform_changed = true;
                        }

                        ui.horizontal(|ui| {
                            ui.label("Scl:");
                            transform_changed |= ui.add(egui::DragValue::new(&mut t.scale.x).speed(0.05).prefix("X:")).changed();
                            transform_changed |= ui.add(egui::DragValue::new(&mut t.scale.y).speed(0.05).prefix("Y:")).changed();
                            transform_changed |= ui.add(egui::DragValue::new(&mut t.scale.z).speed(0.05).prefix("Z:")).changed();
                        });
                        after_t = *t;
                    }
                    if transform_changed {
                        self.world.propagate_transforms();
                        self.session.undo_stack.push(luro_editor::EditorCommand::SetTransform {
                            entity_uuid: sel_uuid,
                            before: before_t,
                            after: after_t,
                        });
                    }

                    // Mesh & PBR Material
                    if let Ok(mut mesh) = self.world.ecs.get::<&mut MeshComponent>(entity) {
                        ui.separator();
                        ui.strong("Mesh & PBR Material");
                        ui.horizontal(|ui| {
                            ui.label("Mesh:");
                            ui.text_edit_singleline(&mut mesh.mesh_uri);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Albedo:");
                            ui.color_edit_button_rgba_unmultiplied(&mut mesh.base_color);
                        });
                        ui.add(egui::Slider::new(&mut mesh.metallic, 0.0..=1.0).text("Metallic"));
                        ui.add(egui::Slider::new(&mut mesh.roughness, 0.05..=1.0).text("Roughness"));
                    }

                    // Sprite 2D
                    if let Ok(mut sprite) = self.world.ecs.get::<&mut SpriteComponent>(entity) {
                        ui.separator();
                        ui.strong("Sprite 2D");
                        ui.horizontal(|ui| {
                            ui.label("Texture:");
                            ui.text_edit_singleline(&mut sprite.texture_path);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Tint:");
                            ui.color_edit_button_rgba_unmultiplied(&mut sprite.color);
                        });
                        ui.checkbox(&mut sprite.flip_x, "Flip X");
                        ui.checkbox(&mut sprite.flip_y, "Flip Y");
                    }

                    // RigidBody
                    if let Ok(mut rb) = self.world.ecs.get::<&mut RigidBodyKind>(entity) {
                        ui.separator();
                        ui.strong("Physics RigidBody");
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut *rb, RigidBodyKind::Static, "Static");
                            ui.selectable_value(&mut *rb, RigidBodyKind::Dynamic, "Dynamic");
                            ui.selectable_value(&mut *rb, RigidBodyKind::Kinematic, "Kinematic");
                        });
                    }

                    // Scripts & Inspector-reflected params
                    if let Ok(mut scripts) = self.world.ecs.get::<&mut ScriptList>(entity) {
                        ui.separator();
                        ui.strong(format!("Attached Scripts ({})", scripts.0.len()));
                        for s in &mut scripts.0 {
                            ui.group(|ui| {
                                ui.label(egui::RichText::new(&s.script_uri).monospace());
                                for (k, v) in &mut s.params {
                                    ui.horizontal(|ui| {
                                        ui.label(format!("{k}:"));
                                        ui.text_edit_singleline(v);
                                    });
                                }
                            });
                        }
                    }

                    ui.separator();
                    if ui.button("⭐ Promote Entity to Luro Vault").clicked() {
                        self.promote_selected_to_vault();
                    }
                });
            });
    }

    fn draw_bottom_dock(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("luro_bottom_dock")
            .resizable(true)
            .default_height(215.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.bottom_tab, BottomTab::Vault, "📦 Luro Vault (0 Tokens)");
                    ui.selectable_value(&mut self.bottom_tab, BottomTab::AiStudio, "🤖 AI Studio (RBG)");
                    ui.selectable_value(&mut self.bottom_tab, BottomTab::ZeroToHundred, "🚀 Zero-to-100 Director");
                    ui.selectable_value(&mut self.bottom_tab, BottomTab::Console, format!("🖥 Console ({})", self.console_logs.len()));
                });
                ui.separator();

                match self.bottom_tab {
                    BottomTab::Vault => self.draw_vault_tab(ui),
                    BottomTab::AiStudio => self.draw_ai_studio_tab(ui),
                    BottomTab::ZeroToHundred => self.draw_zero_to_hundred_tab(ui),
                    BottomTab::Console => self.draw_console_tab(ui),
                }
            });
    }

    fn draw_vault_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Search Vault:");
            ui.text_edit_singleline(&mut self.vault_search);
            ui.label(format!(
                "Entries: {} | Reuses: {} | Est. Tokens Saved: {}",
                self.vault.len(),
                self.vault.stats.total_reuses,
                self.vault.stats.estimated_tokens_saved
            ));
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

        let mut attach_id: Option<String> = None;
        let mut export_id: Option<String> = None;

        egui::ScrollArea::vertical().show(ui, |ui| {
            for item in entries {
                ui.horizontal(|ui| {
                    ui.strong(&item.id);
                    ui.label(format!("[{:?} | {:?}]", item.origin, item.mode));
                    ui.label(&item.summary);
                    if ui.small_button("Attach to Selected").clicked() {
                        attach_id = Some(item.id.clone());
                    }
                    if ui.small_button("Export .lpkg").clicked() {
                        export_id = Some(item.id.clone());
                    }
                });
            }
        });

        if let Some(id) = attach_id {
            self.attach_script_to_selected(&id);
        }
        if let Some(id) = export_id {
            let _ = std::fs::create_dir_all("dist");
            let out = format!("dist/{}.lpkg", id.replace('.', "_"));
            match self.vault.export_lpkg(&id, &out) {
                Ok(sha) => self.log(format!("[Vault] Exported {out} (SHA-256: {})", &sha[..16])),
                Err(e) => self.log(format!("[Vault Error] {e}")),
            }
        }
    }

    fn draw_ai_studio_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Budget:");
            ui.selectable_value(&mut self.ai_budget, AiBudgetMode::ZeroCostLocal, "$0 Local-Only");
            ui.selectable_value(&mut self.ai_budget, AiBudgetMode::Balanced, "Balanced");
            ui.selectable_value(&mut self.ai_budget, AiBudgetMode::MaxCreative, "Max Creative");
            ui.separator();
            ui.label("Provider:");
            ui.selectable_value(&mut self.provider_choice, ProviderChoice::NoneOffline, "Offline (Vault/Stdlib)");
            ui.selectable_value(&mut self.provider_choice, ProviderChoice::OllamaLocal, "Ollama Local");
            ui.selectable_value(&mut self.provider_choice, ProviderChoice::ByokOpenAi, "BYOK API");
        });

        match self.provider_choice {
            ProviderChoice::OllamaLocal => {
                ui.horizontal(|ui| {
                    ui.label("Endpoint:");
                    ui.text_edit_singleline(&mut self.ollama_url);
                    ui.label("Model:");
                    ui.text_edit_singleline(&mut self.ollama_model);
                });
            }
            ProviderChoice::ByokOpenAi => {
                ui.horizontal(|ui| {
                    ui.label("Base URL:");
                    ui.text_edit_singleline(&mut self.byok_url);
                    ui.label("Model:");
                    ui.text_edit_singleline(&mut self.byok_model);
                    ui.label("API Key:");
                    ui.add(egui::TextEdit::singleline(&mut self.byok_key).password(true));
                });
            }
            ProviderChoice::NoneOffline => {}
        }

        ui.horizontal(|ui| {
            ui.label("Prompt:");
            ui.text_edit_singleline(&mut self.ai_prompt);
            if ui.button("⚡ Resolve-Before-Generate").clicked() {
                let provider = self.active_provider();
                let rbg = ResolveBeforeGenerate::new(self.ai_budget);
                let req = GenerationRequest {
                    prompt: self.ai_prompt.clone(),
                    scene_mode: self.world.mode,
                    kind: AssetKind::Script,
                    required_capabilities: Vec::new(),
                };
                match rbg.resolve(&mut self.vault, provider.as_deref(), &req) {
                    Ok(outcome) => {
                        match &outcome {
                            ResolutionOutcome::ReusedStdlib { asset_id, tokens_saved, .. } => {
                                self.log(format!(
                                    "[RBG] ⚡ REUSED STDLIB '{asset_id}' — 0 AI tokens used (~{tokens_saved} saved)!"
                                ));
                                self.attach_script_to_selected(asset_id);
                            }
                            ResolutionOutcome::ReusedVault { asset_id, tokens_saved, .. } => {
                                self.log(format!(
                                    "[RBG] ⚡ REUSED VAULT '{asset_id}' — 0 AI tokens used (~{tokens_saved} saved)!"
                                ));
                                self.attach_script_to_selected(asset_id);
                            }
                            ResolutionOutcome::AdaptedAndPromoted { base_asset_id, new_asset_id, tokens_used } => {
                                self.log(format!(
                                    "[RBG] 🔧 ADAPTED '{base_asset_id}' -> '{new_asset_id}' ({tokens_used} tokens) & promoted to Vault!"
                                ));
                                self.attach_script_to_selected(new_asset_id);
                            }
                            ResolutionOutcome::GeneratedAndPromoted { new_asset_id, tokens_used } => {
                                self.log(format!(
                                    "[RBG] ✨ GENERATED ONCE '{new_asset_id}' ({tokens_used} tokens) & promoted to Vault!"
                                ));
                                self.attach_script_to_selected(new_asset_id);
                            }
                        }
                        self.bottom_tab = BottomTab::Console;
                    }
                    Err(e) => {
                        self.log(format!("[RBG] {e}"));
                        self.bottom_tab = BottomTab::Console;
                    }
                }
            }
        });
    }

    fn draw_zero_to_hundred_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Presets:");
            if ui.small_button("3D Neon Ruins Adventure").clicked() {
                self.z2h_prompt = "Un juego de aventura 3D en ruinas neon con monedas coleccionables y enemigos patrullando".into();
            }
            if ui.small_button("2D Platformer Retro").clicked() {
                self.z2h_prompt = "Un juego 2D de plataformas con saltos, monedas y enemigos".into();
            }
            if ui.small_button("3D Desert Arena").clicked() {
                self.z2h_prompt = "Un juego de exploracion 3D en el desierto con pilares y nucleos de energia".into();
            }
        });

        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.z2h_prompt).desired_width(540.0));
            if ui.button("🚀 Generate Playable Game (0 -> 100)").clicked() {
                let provider = self.active_provider();
                let director = AiDirector::new(self.ai_budget);
                let result = director.build_game_from_prompt(
                    &self.z2h_prompt,
                    &mut self.vault,
                    provider.as_deref(),
                );

                // Automatic Headless Smoke Test (60 frames)
                let mut smoke_rt = LuroRuntime::from_scene(&result.scene, 60);
                let smoke_status = match smoke_rt.run_headless_smoke_test(60) {
                    Ok(stats) => format!("Smoke Test PASSED (60 frames, {} entities)", stats.rendered_entities),
                    Err(e) => format!("Smoke Test WARNING: {e}"),
                };

                self.last_z2h_summary = format!(
                    "Built '{}' ({}) | Reuse: {:.0}% | Tokens Used: {} | Tokens Saved: ~{} | {}",
                    result.spec.title,
                    result.spec.genre,
                    result.reuse_percentage,
                    result.total_tokens_used,
                    result.total_tokens_saved,
                    smoke_status
                );
                self.log(format!("[AI Director] {}", self.last_z2h_summary));
                self.load_scene_doc(result.scene, &result.spec.title);
                self.audio.play_procedural(ProceduralSfxPreset::CoinPickup, 0.45);
            }
        });

        if !self.last_z2h_summary.is_empty() {
            ui.colored_label(egui::Color32::from_rgb(130, 235, 165), &self.last_z2h_summary);
        }
    }

    fn draw_console_tab(&self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
            for line in &self.console_logs {
                let color = if line.contains("Error") || line.contains("WARNING") {
                    egui::Color32::from_rgb(255, 120, 120)
                } else if line.contains("REUSED") || line.contains("PASSED") || line.contains("Promoted") {
                    egui::Color32::from_rgb(125, 235, 155)
                } else {
                    egui::Color32::from_gray(215)
                };
                ui.colored_label(color, egui::RichText::new(line).monospace().size(12.0));
            }
        });
    }
}

impl eframe::App for LuroEditorApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().clamp(0.0001, 0.05);
        self.last_frame = now;
        let inst_fps = 1.0 / dt;
        self.fps_smooth = self.fps_smooth * 0.92 + inst_fps * 0.08;

        // Global shortcuts (Ctrl+Z / Ctrl+Y)
        ctx.input(|i| {
            if i.modifiers.ctrl && i.key_pressed(egui::Key::Z) {
                self.session.undo_stack.undo(&mut self.world);
            }
            if i.modifiers.ctrl && i.key_pressed(egui::Key::Y) {
                self.session.undo_stack.redo(&mut self.world);
            }
        });

        if self.session.play_state == EditorPlayState::Playing {
            self.sync_keyboard_input(ctx);
            self.step_play_mode(dt);
        }

        self.draw_top_bar(ctx);
        self.draw_hierarchy_panel(ctx);
        self.draw_inspector_panel(ctx);
        self.draw_bottom_dock(ctx);

        // Central GPU Viewport
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(egui::Color32::from_rgb(18, 22, 30)))
            .show(ctx, |ui| {
                let avail = ui.available_size();
                let ppp = ctx.pixels_per_point();
                let px_w = (avail.x * ppp).round().max(64.0) as u32;
                let px_h = (avail.y * ppp).round().max(64.0) as u32;
                self.camera.aspect_ratio = (px_w as f32) / (px_h.max(1) as f32);

                if let Some(render_state) = frame.wgpu_render_state() {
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
                                selected_entity: if self.session.play_state == EditorPlayState::Editing {
                                    self.session.selected_entity
                                } else {
                                    None
                                },
                                clear_color: [0.09, 0.11, 0.16, 1.0],
                            },
                        );

                        let (rect, response) =
                            ui.allocate_exact_size(avail, egui::Sense::click_and_drag());
                        ui.painter().image(
                            target.egui_id,
                            rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );

                        // Viewport camera & entity picking interactions
                        if response.hovered() {
                            let scroll = ui.input(|i| i.raw_scroll_delta.y);
                            if scroll.abs() > 0.1 {
                                let factor = if scroll > 0.0 { 0.90 } else { 1.11 };
                                self.camera.zoom(factor, self.world.mode);
                            }
                        }

                        if response.dragged_by(egui::PointerButton::Secondary) {
                            let delta = response.drag_delta();
                            match self.world.mode {
                                SceneMode::D3 => self.camera.orbit(delta.x * 0.008, delta.y * 0.008),
                                SceneMode::D2 => self.camera.pan(delta.x, delta.y, SceneMode::D2),
                            }
                        } else if response.dragged_by(egui::PointerButton::Middle) {
                            let delta = response.drag_delta();
                            self.camera.pan(delta.x, delta.y, self.world.mode);
                        } else if response.clicked_by(egui::PointerButton::Primary)
                            && self.session.play_state == EditorPlayState::Editing
                        {
                            if let Some(pos) = response.interact_pointer_pos() {
                                let nx = (pos.x - rect.min.x) / rect.width().max(1.0);
                                let ny = (pos.y - rect.min.y) / rect.height().max(1.0);
                                let (origin, dir) =
                                    self.camera.screen_to_ray(nx, ny, self.world.mode);
                                self.session.selected_entity =
                                    self.world.pick_entity_ray(origin, dir);
                            }
                        }

                        // Optional Mobile Touch Virtual Controls Emulator overlay
                        if self.mobile_touch_preview {
                            let pad_center = egui::pos2(rect.min.x + 85.0, rect.max.y - 85.0);
                            ui.painter().circle_stroke(
                                pad_center,
                                52.0_f32,
                                egui::Stroke::new(2.0_f32, egui::Color32::from_white_alpha(140)),
                            );
                            ui.painter().circle_filled(
                                pad_center,
                                20.0,
                                egui::Color32::from_white_alpha(110),
                            );
                            let jump_center = egui::pos2(rect.max.x - 85.0, rect.max.y - 85.0);
                            ui.painter().circle_filled(
                                jump_center,
                                34.0,
                                egui::Color32::from_rgba_unmultiplied(65, 195, 125, 160),
                            );
                            ui.painter().text(
                                jump_center,
                                egui::Align2::CENTER_CENTER,
                                "JUMP",
                                egui::FontId::proportional(13.0),
                                egui::Color32::WHITE,
                            );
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
            .with_title("Luro Engine — 2D/3D Visual Editor")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 600.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "Luro Engine",
        options,
        Box::new(|cc| Ok(Box::new(LuroEditorApp::new(cc)))),
    )
}
