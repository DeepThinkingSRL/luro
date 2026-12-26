//! Collapsible Hierarchy Tree, AI Copilot Studio & Component Inspector.

use crate::*;

impl LuroEditorApp {
    pub(crate) fn draw_hierarchy_subtree(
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

    pub(crate) fn ui_hierarchy(&mut self, ui: &mut egui::Ui) {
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
                if ui.button("Cámara (Unity Camera)").clicked() {
                    self.spawn_scene_camera();
                    ui.close_menu();
                }
                ui.separator();
                if self.world.mode == SceneMode::D2 {
                    if ui.button("Sprite 2D").clicked() {
                        self.spawn_sprite_2d("Sprite2D", "");
                        ui.close_menu();
                    }
                    if ui.button("Efecto de Partículas 2D").clicked() {
                        let before = self.world.to_scene_document();
                        let mut bp = EntityBlueprint::new(format!("Particles_{}", self.world.entity_count() + 1));
                        bp.transform = Transform3D::from_xyz(self.camera.target.x, self.camera.target.y, 0.7);
                        bp.particle_emitter = Some(ParticleEmitterComponent::sparks());
                        let id = bp.uuid;
                        self.world.spawn_blueprint(&bp);
                        self.world.propagate_transforms();
                        let after = self.world.to_scene_document();
                        self.session.select_single(Some(id));
                        self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                            label: "Create 2D Particles".into(),
                            before,
                            after,
                        });
                        ui.close_menu();
                    }
                } else {
                for &(lbl, name, uri, y, dyn_rb, tag) in &[
                    ("Cubo 3D", "Cube", "builtin://cube", 0.5, false, None),
                    ("Esfera 3D", "Sphere", "builtin://sphere", 0.5, false, None),
                    ("Luz Puntual", "PointLight", "point_light", 2.8, false, None),
                    ("Casa", "Cottage", "builtin://house", 0.0, false, None),
                    ("Palmera", "Palm", "builtin://desert_palm", 0.0, false, None),
                    ("Pradera", "Meadow", "builtin://meadow", 0.0, false, None),
                    ("Basalto", "Basalt", "builtin://basalt", 0.0, false, None),
                    ("Cumbre", "Summit", "builtin://summit", 0.0, false, None),
                    ("Obelisco", "Spire", "builtin://spire", 0.0, false, None),
                    ("Anillo", "HaloGate", "builtin://halo_gate", 0.0, false, None),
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
                "Soltar aquí para mover a Raíz",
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

    pub(crate) fn ui_ai_copilot(&mut self, ui: &mut egui::Ui) {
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

        // 2. Compact 1-Row Categorized Quick Actions (2D-aware vs 3D-aware!)
        if self.world.mode == SceneMode::D2 {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Acciones 2D:").size(11.0).color(egui::Color32::from_rgb(52, 211, 153)));
                if ui.small_button("+ Sprite 2D").clicked() {
                    self.spawn_sprite_2d("Sprite2D", "");
                }
                if ui.small_button("Encuadrar 2D").clicked() {
                    self.fit_fixed_2d_camera();
                }
                if ui.small_button("Abrir UI Canvas").clicked() {
                    self.focus_or_open_tab(EditorTab::UiDesigner);
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(self.live_ai.is_none() && self.session.play_state == EditorPlayState::Editing, |ui| {
                    ui.menu_button("Nuevo 3D", |ui| {
                        ui.label("Previsualizar en la escena actual");
                        for (label, style) in [("Bosque", "bosque"), ("Oasis", "oasis"), ("Alpes", "nieve"), ("Neón", "neón")] {
                            ui.horizontal(|ui| {
                                ui.set_min_width(180.0);
                                for (button, mode) in [("Aventura", "de aventura"), ("FPS", "FPS")] {
                                    if ui.button(format!("{label} · {button}")).clicked() {
                                        self.preview_prompt(format!("Crea un juego 3D {mode} en {style}"), true);
                                        ui.close_menu();
                                    }
                                }
                            });
                        }
                    });
                });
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
        }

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

    pub(crate) fn ui_inspector(&mut self, ui: &mut egui::Ui) {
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
        let current_name = self.world.ecs.get::<&Name>(entity).map(|n| n.0.clone()).unwrap_or_default();
        let referenced = luro_editor::cinema_edit::is_referenced(&self.world, &current_name);
        let mut rename_commit: Option<String> = None;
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
                        if referenced {
                            if self.cinema_ui.rename.as_ref().map(|r| r.0) != Some(sel_uuid) {
                                self.cinema_ui.rename = Some((sel_uuid, name.0.clone()));
                            }
                            if let Some((_, buf)) = self.cinema_ui.rename.as_mut() {
                                let resp = ui
                                    .add(egui::TextEdit::singleline(buf).desired_width(f32::INFINITY))
                                    .on_hover_text(luro_editor::cinema_i18n::tr("cinema.rename.hint"));
                                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                    rename_commit = Some(buf.clone());
                                }
                            }
                        } else {
                            ui.add(egui::TextEdit::singleline(&mut name.0).desired_width(f32::INFINITY));
                        }
                    });
                    if referenced {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .small_button(luro_editor::cinema_i18n::tr("cinema.rename.apply"))
                                .on_hover_text(luro_editor::cinema_i18n::tr("cinema.rename.hint"))
                                .clicked()
                            {
                                rename_commit = self.cinema_ui.rename.as_ref().map(|r| r.1.clone());
                            }
                        });
                    }
                }
                if let Some(new) = rename_commit.take() {
                    self.commit_cinema_rename(sel_uuid, &current_name, &new);
                } else if !referenced {
                    self.guard_live_rename(entity, &current_name);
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

            let mut cam_preview_clicked = false;
            let mut cam_align_clicked = false;
            let mut cam_make_active = false;
            if let Ok(mut cam) = self.world.ecs.get::<&mut luro_core::CameraComponent>(entity) {
                ui.add_space(6.0);
                card_frame.show(ui, |ui| {
                    egui::CollapsingHeader::new(egui::RichText::new("Cámara (CameraComponent)").strong())
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let was_active = cam.active;
                                if ui.checkbox(&mut cam.active, "Cámara Principal (Activa)").changed() && cam.active && !was_active {
                                    cam_make_active = true;
                                }
                                if cam.active {
                                    ui.label(egui::RichText::new("★ ACTIVA").small().strong().color(egui::Color32::from_rgb(245, 206, 98)));
                                }
                            });
                            let mut is_persp = matches!(cam.projection, luro_core::CameraProjection::Perspective { .. });
                            ui.horizontal(|ui| {
                                ui.label("Proyección:");
                                if ui.selectable_label(is_persp, "Perspectiva").clicked() && !is_persp {
                                    cam.projection = luro_core::CameraProjection::Perspective { fov_degrees: 45.0 };
                                    is_persp = true;
                                }
                                if ui.selectable_label(!is_persp, "Ortográfica").clicked() && is_persp {
                                    cam.projection = luro_core::CameraProjection::Orthographic { vertical_size: 10.0 };
                                }
                            });
                            match &mut cam.projection {
                                luro_core::CameraProjection::Perspective { fov_degrees } => {
                                    ui.add(egui::Slider::new(fov_degrees, 20.0..=100.0).text("FOV (°)"));
                                }
                                luro_core::CameraProjection::Orthographic { vertical_size } => {
                                    ui.add(egui::Slider::new(vertical_size, 2.0..=30.0).text("Tamaño Orto"));
                                }
                            }
                            ui.horizontal(|ui| {
                                ui.label("Clipping:");
                                ui.add(egui::DragValue::new(&mut cam.near).speed(0.02).range(0.01..=10.0).prefix("Near "));
                                ui.add(egui::DragValue::new(&mut cam.far).speed(5.0).range(10.0..=5000.0).prefix("Far "));
                            });
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if ui
                                    .button("Mirar desde Cámara")
                                    .on_hover_text("Mueve la vista del Editor a la posición y ángulo exacto de esta cámara")
                                    .clicked()
                                {
                                    cam_preview_clicked = true;
                                }
                                if ui
                                    .button("Alinear a Vista Actual")
                                    .on_hover_text("Copia la posición y ángulo actual de tu Viewport a esta cámara")
                                    .clicked()
                                {
                                    cam_align_clicked = true;
                                }
                            });
                        });
                });
            }
            if cam_make_active {
                self.set_active_scene_camera(sel_uuid);
                self.toast("Cámara establecida como Cámara Principal (Play Mode)");
            }
            if cam_preview_clicked {
                let cam_snap = match (
                    self.world.ecs.get::<&Transform3D>(entity),
                    self.world.ecs.get::<&luro_core::CameraComponent>(entity),
                ) {
                    (Ok(tr), Ok(cam)) => Some((*tr, (*cam).clone())),
                    _ => None,
                };
                if let Some((tr, cam)) = cam_snap {
                    let fwd = (tr.rotation * -Vec3::Z).normalize_or_zero();
                    let dist = if fwd.y < -0.05 {
                        ((0.40 - tr.position.y) / fwd.y).clamp(4.0, 28.0)
                    } else {
                        12.0
                    };
                    self.camera.position = tr.position;
                    self.camera.target = tr.position + fwd * dist;
                    if let luro_core::CameraProjection::Perspective { fov_degrees } = cam.projection {
                        self.camera.fov_degrees = fov_degrees;
                    }
                    self.toast("Vista alineada a MainCamera");
                }
            }
            if cam_align_clicked {
                let before_t = self.world.ecs.get::<&Transform3D>(entity).ok().map(|t| *t);
                let dir = (self.camera.target - self.camera.position).normalize_or_zero();
                if dir.length_squared() > 0.001 {
                    let yaw = (-dir.x).atan2(-dir.z);
                    let pitch = dir.y.clamp(-0.99, 0.99).asin();
                    let new_rot = Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0);
                    let mut after_t = before_t.unwrap_or_default();
                    after_t.position = self.camera.position;
                    after_t.rotation = new_rot;
                    if let Ok(mut tr) = self.world.ecs.get::<&mut Transform3D>(entity) {
                        *tr = after_t;
                    }
                    if let Ok(mut cam) = self.world.ecs.get::<&mut luro_core::CameraComponent>(entity) {
                        if let luro_core::CameraProjection::Perspective { fov_degrees } = &mut cam.projection {
                            *fov_degrees = self.camera.fov_degrees;
                        }
                    }
                    if let Some(bt) = before_t {
                        self.session.undo_stack.push(EditorCommand::SetTransform {
                            entity_uuid: sel_uuid,
                            before: bt,
                            after: after_t,
                        });
                    }
                    self.world.propagate_transforms();
                    self.toast("Cámara alineada a tu vista actual (Ctrl+S para guardar)");
                }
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

            // --- Live Luau / Blueprints Variable Debugger + Gamepad Telemetry ---
            {
                let live_entries = self.scripts.entity_state_entries(sel_uuid);
                let first_script_uri = self
                    .world
                    .ecs
                    .get::<&ScriptList>(entity)
                    .ok()
                    .and_then(|sl| sl.0.first().map(|s| s.script_uri.clone()));
                if !live_entries.is_empty()
                    || (self.session.play_state != EditorPlayState::Editing && first_script_uri.is_some())
                {
                    ui.add_space(6.0);
                    card_frame.show(ui, |ui| {
                        egui::CollapsingHeader::new(
                            egui::RichText::new(format!(
                                "Live Debugger Luau ({} vars)",
                                live_entries.iter().map(|(_, m)| m.len()).sum::<usize>()
                            ))
                            .strong()
                            .color(egui::Color32::from_rgb(56, 189, 248)),
                        )
                        .default_open(true)
                        .show(ui, |ui| {
                            if live_entries.is_empty() {
                                ui.label(
                                    egui::RichText::new("Sin variables get_state/set_state aún en esta entidad.")
                                        .size(10.5)
                                        .color(egui::Color32::from_rgb(140, 154, 176)),
                                );
                            }
                            let mut updates: Vec<(String, String, String)> = Vec::new();
                            let mut removals: Vec<(String, String)> = Vec::new();
                            for (uri, vars) in &live_entries {
                                ui.label(egui::RichText::new(uri).monospace().size(10.5).color(egui::Color32::from_rgb(148, 163, 184)));
                                for (k, v) in vars {
                                    let mut edit_val = v.clone();
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(format!("{k}:")).monospace().size(11.0));
                                        if ui.add(egui::TextEdit::singleline(&mut edit_val).desired_width(120.0)).changed() {
                                            updates.push((uri.clone(), k.clone(), edit_val));
                                        }
                                        if ui.small_button("x").on_hover_text("Eliminar variable").clicked() {
                                            removals.push((uri.clone(), k.clone()));
                                        }
                                    });
                                }
                            }
                            for (uri, k, v) in updates {
                                self.scripts.set_entity_state_var(sel_uuid, uri, k, v);
                            }
                            for (uri, k) in removals {
                                self.scripts.remove_entity_state_var(sel_uuid, &uri, &k);
                            }
                            if let Some(target_uri) = first_script_uri {
                                ui.separator();
                                ui.horizontal(|ui| {
                                    ui.add(egui::TextEdit::singleline(&mut self.debug_var_key).desired_width(82.0).hint_text("clave"));
                                    ui.add(egui::TextEdit::singleline(&mut self.debug_var_val).desired_width(82.0).hint_text("valor"));
                                    if ui.small_button("+ Inyectar").clicked() && !self.debug_var_key.trim().is_empty() {
                                        let k = self.debug_var_key.trim().to_string();
                                        let v = self.debug_var_val.trim().to_string();
                                        self.scripts.set_entity_state_var(sel_uuid, target_uri, k, v);
                                        self.debug_var_key.clear();
                                        self.debug_var_val.clear();
                                    }
                                });
                            }
                            if self.gamepad.last_telemetry.connected_count > 0 {
                                ui.separator();
                                ui.colored_label(
                                    egui::Color32::from_rgb(74, 222, 128),
                                    format!(
                                        "Gamepad HW activo: {} mando(s) | Stick ({:.2}, {:.2})",
                                        self.gamepad.last_telemetry.connected_count,
                                        self.gamepad.last_telemetry.left_stick[0],
                                        self.gamepad.last_telemetry.left_stick[1],
                                    ),
                                );
                            }
                        });
                    });
                }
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
                    if self.world.ecs.get::<&luro_core::CameraComponent>(entity).is_err()
                        && ui.button("Cámara (CameraComponent)").clicked()
                    {
                        add_action = Some(7);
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
                    7 => {
                        let _ = self.world.ecs.insert_one(
                            entity,
                            luro_core::CameraComponent {
                                active: false,
                                projection: luro_core::CameraProjection::Perspective { fov_degrees: 45.0 },
                                near: 0.1,
                                far: 500.0,
                            },
                        );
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

}
