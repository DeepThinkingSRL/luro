//! Top Toolbar, Command Palette (Ctrl+K) & Play/Pause/Co-Op/Hub Controls.

use crate::*;

impl LuroEditorApp {
    pub(crate) fn draw_command_palette(&mut self, ctx: &egui::Context) {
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
                let mut want_open_eternum = false;

                egui::ScrollArea::vertical().max_height(285.0).show(ui, |ui| {
                    let actions: &[(&str, &str, u8)] = &[
                        ("Abrir Escena Eternum (CCG 3D)", "abrir eternum cartas arena", 41),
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
                                41 => want_open_eternum = true,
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
                if want_open_eternum {
                    if let Ok(doc) = SceneDocument::load_from_file(ETERNUM_SCENE_PATH) {
                        self.scene_path = ETERNUM_SCENE_PATH.to_string();
                        self.load_scene_doc(doc, "Eternum: Arena 3D (CCG)");
                        self.rules_studio.load_catalog_path(ETERNUM_CATALOG_PATH);
                        self.toast("Eternum Arena 3D cargada");
                    }
                }
            });

        if close_now {
            self.command_palette_open = false;
            self.command_palette_query.clear();
        }
    }

    pub(crate) fn draw_top_bar(&mut self, ctx: &egui::Context) {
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

                    let (mode_txt, mode_bg) = match self.world.mode {
                        SceneMode::D2 => ("2D", egui::Color32::from_rgb(22, 138, 108)),
                        SceneMode::D3 => ("3D", egui::Color32::from_rgb(82, 74, 178)),
                    };
                    egui::Frame::none()
                        .fill(mode_bg)
                        .rounding(4.0)
                        .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                        .show(ui, |ui| {
                            ui.strong(egui::RichText::new(mode_txt).color(egui::Color32::WHITE).size(10.5));
                        });

                    ui.add_space(4.0);
                    if ui
                        .small_button(egui::RichText::new("Proyectos").strong().color(egui::Color32::from_rgb(125, 211, 252)))
                        .on_hover_text("Abrir una demo, retomar un proyecto o crear desde una descripción")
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
                        if ui.button("Nueva Escena 2D (En Blanco)").clicked() {
                            let doc = SceneDocument::default_starter(SceneMode::D2);
                            self.scene_path = "scenes/main_2d.lscene".to_string();
                            self.load_scene_doc(doc, "Escena 2D Limpia");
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
                            ("Eternum: Arena 3D (CCG · 60 Cartas)", ETERNUM_SCENE_PATH),
                            ("Picapiedras Egg Defense (2D · MCP)", "examples/picapiedras_egg_defense/scenes/main.lscene"),
                            ("Chronicles: Nivel 1 (Valle)", "examples/luro_chronicles/scenes/level1_valley.lscene"),
                            ("Chronicles: Nivel 2 (Ciudadela Boss)", "examples/luro_chronicles/scenes/level2_citadel.lscene"),
                            ("Aventura 3D (Ejemplo)", "examples/adventure_3d/scenes/main.lscene"),
                            ("Plataformas 2D (Ejemplo)", "examples/platformer_2d/scenes/main.lscene"),
                        ] {
                            if ui.button(lbl).clicked() {
                                if let Ok(doc) = SceneDocument::load_from_file(path) {
                                    self.scene_path = path.to_string();
                                    self.load_scene_doc(doc, lbl);
                                    if let Some(dir) = ccg_project_dir_for_scene(path) {
                                        self.rules_studio.load_catalog_path(&format!("{dir}/rules/catalog.json"));
                                    }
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
                        if ui.button("2D Studio (Limpio 2D)").clicked() {
                            self.dock_state = ai_studio_2d_dock_state();
                            ui.close_menu();
                        }
                        if ui.button("AI Studio 3D (Por Defecto)").clicked() {
                            self.dock_state = ai_studio_dock_state();
                            ui.close_menu();
                        }
                        if ui.button("Unreal 5 Clásico").clicked() {
                            self.dock_state = default_dock_state();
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
                            EditorTab::RulesStudio,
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
                                self.tilemap_mode = false;
                                self.pre_play_camera = Some(self.camera.clone());
                                self.sync_terrain_document();
                                self.world.cinematic_cursor = None;
                                self.cinematic_playing = false;
                                self.session.enter_play_mode(&self.world);
                                if let Some(ccg_dir) = ccg_project_dir_for_scene(&self.scene_path) {
                                    self.ccg_play_runtime = None;
                                    self.pending_ccg_play_dir = Some(PathBuf::from(&ccg_dir));
                                    self.toast("Modo Juego CCG 3D activo en el Viewport (pulsa Stop para volver a editar)");
                                } else {
                                    if luro_stdlib::is_fixed_camera_2d(&self.world) {
                                        self.fit_fixed_2d_camera();
                                    }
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
                                    if luro_stdlib::is_fixed_camera_2d(&self.world) {
                                        self.toast("Modo Juego 2D: W/S o ↑/↓ Apuntar Cañón | Espacio/F/Clic Disparar | E Reiniciar");
                                    } else {
                                        self.toast("Modo Juego: WASD Mover | Shift Correr | Espacio Saltar | F Atacar | R Nova | Z Rayo | X Escudo");
                                    }
                                }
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
                        self.ccg_play_runtime = None;
                        self.pending_ccg_play_dir = None;
                        if let Some(restored) = self.session.stop_play_mode() {
                            self.world = restored;
                            self.terrain = EditableTerrain::from_data(self.world.terrain_data.as_ref(), 64);
                            self.terrain_dirty = true;
                            if let Some(cam) = self.pre_play_camera.take() {
                                self.camera = cam;
                            }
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
                        self.dock_state = if self.world.mode == SceneMode::D2 {
                            ai_studio_2d_dock_state()
                        } else {
                            ai_studio_dock_state()
                        };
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
                        let (mcp_txt, mcp_col) = if self.live_link.active {
                            ("MCP: ON", egui::Color32::from_rgb(56, 189, 248))
                        } else {
                            ("MCP: OFF", egui::Color32::from_rgb(120, 134, 156))
                        };
                        ui.add(
                            egui::Button::new(egui::RichText::new(mcp_txt).size(10.5).strong().color(mcp_col))
                                .fill(egui::Color32::from_rgb(16, 22, 34)),
                        )
                        .on_hover_text("Puente Live-Link MCP en 127.0.0.1:7799 para conectar Antigravity / Claude / ChatGPT");
                    });
                });

                if self.sculpt_mode {
                    ui.add_space(3.0);
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(egui::RichText::new("Terreno:").color(egui::Color32::from_rgb(251, 191, 36)));
                        ui.selectable_value(&mut self.sculpt_brush, TerrainBrush::Raise, "Elevar");
                        ui.selectable_value(&mut self.sculpt_brush, TerrainBrush::Lower, "Bajar");
                        ui.selectable_value(&mut self.sculpt_brush, TerrainBrush::Smooth, "Suavizar");
                        ui.selectable_value(&mut self.sculpt_brush, TerrainBrush::Flatten, "Aplanar");
                        ui.separator();
                        ui.strong(egui::RichText::new("Pintar:").color(egui::Color32::from_rgb(56, 189, 248)));
                        ui.selectable_value(&mut self.sculpt_brush, TerrainBrush::PaintGrass, "Pasto");
                        ui.selectable_value(&mut self.sculpt_brush, TerrainBrush::PaintDirt, "Camino");
                        ui.selectable_value(&mut self.sculpt_brush, TerrainBrush::PaintStone, "Piedra");
                        ui.selectable_value(&mut self.sculpt_brush, TerrainBrush::PaintSnow, "Nieve");
                        ui.separator();
                        ui.add(egui::Slider::new(&mut self.sculpt_radius, 1.5..=14.0).text("Radio"));
                        ui.add(egui::Slider::new(&mut self.sculpt_strength, 0.03..=0.5).text("Fuerza"));
                        if ui.small_button("Limpiar Pintura").clicked() {
                            self.terrain.clear_splats();
                            self.terrain_dirty = true;
                        }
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

    pub(crate) fn paint_tile_2d_at(&mut self, world_x: f32, world_y: f32, erase: bool) {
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

    pub(crate) fn ensure_asset_thumbnail(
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

    pub(crate) fn paint_foliage_at(&mut self, center: Vec3) {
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

}
