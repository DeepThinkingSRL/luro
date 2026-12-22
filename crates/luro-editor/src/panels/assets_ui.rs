//! Content Browser, UI Canvas Designer, Luau Editor, Profiler, Vault, Project Hub, Exporter & Console.

use crate::*;

impl LuroEditorApp {
    pub(crate) fn ui_assets(&mut self, ui: &mut egui::Ui, render_state: Option<&eframe::egui_wgpu::RenderState>) {
        let is_2d = self.world.mode == SceneMode::D2;
        // --- Unreal-5 / 2D Studio Content Drawer Top Toolbar ---
        ui.horizontal_wrapped(|ui| {
            if !is_2d && ui.selectable_label(self.library_open,"Biblioteca 3D").clicked() {
                self.library_open=!self.library_open;
                self.personal_models=self.vault.model_ids();
                self.asset_filter.clear();
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.asset_filter)
                    .desired_width(145.0)
                    .hint_text(if is_2d { "Filtrar sprites 2D..." } else { "Filtrar assets..." }),
            );
            if !is_2d && self.library_open {
                for (id,title) in [("personajes","Personajes"),("campamento","Campamento"),("naturaleza","Naturaleza"),("fantasia","Fantasía"),("tecnologia","Tecnología"),("personal","Mis modelos")] {
                    if ui.selectable_label(self.library_category==id,title).clicked(){
                        self.library_category=id.into();
                        self.asset_filter.clear();
                        self.personal_models=self.vault.model_ids();
                    }
                }
                return;
            }
            if !is_2d {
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
            if ui
                .small_button("Refrescar")
                .on_hover_text("Refrescar sprites, prefabs, materiales y modelos del proyecto actual")
                .clicked()
            {
                self.sprite_thumbnails.clear();
                for (_, uri) in &self.saved_glb_models {
                    self.renderer.invalidate_model(uri);
                    if let Some((_, id)) = self.asset_thumbnails.remove(uri) {
                        if let Some(rs) = render_state {
                            rs.renderer.write().free_texture(&id);
                        }
                    }
                }
                self.refresh_project_assets();
            }
            let proj_lbl = project_root_for_scene(&self.scene_path)
                .to_string_lossy()
                .replace('\\', "/");
            ui.label(
                egui::RichText::new(if is_2d {
                    format!("Proyecto 2D: {proj_lbl}/assets/sprites/  (clic en cualquier sprite para añadirlo a la escena)")
                } else {
                    "Arrastra tarjetas al Viewport o suelta .glb / .hdr / .lmat / .lprefab / .lscene desde Windows".to_string()
                })
                .size(10.5)
                .color(egui::Color32::from_rgb(138, 152, 176)),
            );
        });
        ui.add_space(6.0);

        let filter = self.asset_filter.trim().to_lowercase();
        let card_w = 96.0_f32;
        let card_h = 104.0_f32;

        // Preload real PNG sprite thumbnails for 2D mode
        if is_2d {
            let sprites_snapshot = self.project_sprites.clone();
            for (name, path) in sprites_snapshot {
                if !self.sprite_thumbnails.contains_key(&path) {
                    if let Ok(img) = image::open(&path) {
                        let thumb = img.thumbnail(128, 128).to_rgba8();
                        let size = [thumb.width() as usize, thumb.height() as usize];
                        let color_img = egui::ColorImage::from_rgba_unmultiplied(size, thumb.as_raw());
                        let handle = ui.ctx().load_texture(
                            format!("sprite_thumb_{name}_{path}"),
                            color_img,
                            egui::TextureOptions::LINEAR,
                        );
                        self.sprite_thumbnails.insert(path, handle);
                    }
                }
            }
        }

        // Pre-warm GPU 3D thumbnails once (only needed in 3D mode!)
        let builtins: &[(&str, &str, &str, f32, bool, Option<&str>, [f32; 4], egui::Color32, &str)] = &[
            ("Héroe", "Hero", "builtin://hero", 0.85, false, None, [1.0, 1.0, 1.0, 1.0], egui::Color32::from_rgb(56, 189, 248), "RIG"),
            ("Palmera", "Palm", "builtin://desert_palm", 0.0, false, None, [1.0; 4], egui::Color32::from_rgb(52, 211, 153), "PROP"),
            ("Pradera", "Meadow", "builtin://meadow", 0.0, false, None, [1.0; 4], egui::Color32::from_rgb(52, 211, 153), "PROP"),
            ("Basalto", "Basalt", "builtin://basalt", 0.0, false, None, [1.0; 4], egui::Color32::from_rgb(52, 211, 153), "PROP"),
            ("Cumbre", "Summit", "builtin://summit", 0.0, false, None, [1.0; 4], egui::Color32::from_rgb(52, 211, 153), "PROP"),
            ("Obelisco", "Spire", "builtin://spire", 0.0, false, None, [1.0; 4], egui::Color32::from_rgb(52, 211, 153), "PROP"),
            ("Anillo", "HaloGate", "builtin://halo_gate", 0.0, false, None, [1.0; 4], egui::Color32::from_rgb(52, 211, 153), "PROP"),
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
        if !is_2d && self.library_open {
            if let Some(rs)=render_state {
                let category=self.library_category.clone();
                for asset in luro_render::library::ASSETS.iter().filter(|a|
                    (filter.is_empty() && a.category==category) || (!filter.is_empty() && a.matches(&filter))) {
                    let tid=self.ensure_asset_thumbnail(rs,asset.uri,asset.uri,[1.;4]);
                    thumb_ids.insert(asset.uri.into(),tid);
                }
            }
        } else if !is_2d {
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

        if !is_2d && self.library_open {
            if self.library_category=="personal" {
                ui.horizontal_wrapped(|ui| {
                    ui.menu_button("Guardar modelo del proyecto",|ui|{
                        for (name,path) in self.saved_glb_models.clone(){
                            if path.ends_with(".glb") && ui.button(&name).clicked(){
                                match self.vault.store_model(&name,std::path::Path::new(&path)){
                                    Ok(_) => self.personal_models=self.vault.model_ids(),
                                    Err(e)=>self.toast(e),
                                }
                                ui.close_menu();
                            }
                        }
                    });
                    for id in self.personal_models.clone(){
                        if id.to_lowercase().contains(&filter) && ui.button(format!("+ {id}")).on_hover_text("Copiar a assets/models del proyecto").clicked(){
                            match self.vault.install_model(&id,&project_root_for_scene(&self.scene_path)){
                                Ok(_)=>{self.refresh_project_assets();self.toast("Modelo disponible en Assets");}
                                Err(e)=>self.toast(e)
                            }
                        }
                    }
                });
                return;
            }
            ui.weak("Clic para usar el personaje o colocar un objeto. Arrastra un personaje para añadir un actor independiente.");
            egui::ScrollArea::horizontal().id_salt("shared_assets").show(ui,|ui|{
                ui.horizontal(|ui|{
                    for asset in luro_render::library::ASSETS {
                        if (filter.is_empty() && self.library_category!=asset.category) || (!filter.is_empty() && !asset.matches(&filter)) {continue;}
                        let character=asset.character();
                        let color=if character{egui::Color32::from_rgb(103,223,205)}else{egui::Color32::from_rgb(246,188,91)};
                        let badge=if character{"12 CLIPS"}else{"GLB"};
                        let resp=draw_card(ui,asset.name,badge,color,thumb_ids.get(asset.uri).copied(),badge)
                            .on_hover_text(format!("{} · {}",asset.uri,asset.keywords));
                        if self.session.play_state!=EditorPlayState::Editing {continue;}
                        if resp.clicked(){
                            if character {
                                match self.switch_character(asset.uri) {
                                    Ok(())=>self.toast(format!("{} · Ctrl+S para guardar",asset.name)),
                                    Err(e)=>self.toast(e)
                                }
                            } else { self.spawn_asset(asset.name,asset.uri,[1.;4],0.,false,None); }
                        }
                        if resp.drag_started(){
                            self.dragging_asset=Some(DragAssetPayload::Builtin{name:asset.name.into(),mesh_uri:asset.uri.into(),
                                color:[1.;4],y_offset:if character{0.85}else{0.},dynamic:false,tag:None});
                        }
                    }
                });
            });
            return;
        }

        // Unified horizontal/wrapped Content Drawer Grid (strictly 2D sprites in 2D mode, 3D assets in 3D mode!)
        egui::ScrollArea::horizontal().id_salt("gpu_content_drawer").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;

                // 0. Project-local 2D Sprites (PNG/WebP/JPG) when editing a 2D project
                if is_2d {
                    let sprites = self.project_sprites.clone();
                    for (name, path) in sprites {
                        if !filter.is_empty() && !name.to_lowercase().contains(&filter) {
                            continue;
                        }
                        let thumb = self.sprite_thumbnails.get(&path).map(|h| h.id());
                        let resp = draw_card(ui, &name, "PNG 2D", egui::Color32::from_rgb(52, 211, 153), thumb, "2D");
                        if resp.clicked() {
                            self.spawn_sprite_2d(&name, &path);
                        }
                    }
                    let blank_resp = draw_card(ui, "Sprite Vacío", "2D", egui::Color32::from_rgb(99, 102, 241), None, "+2D");
                    if blank_resp.clicked() {
                        self.spawn_sprite_2d("Sprite2D", "");
                    }
                }

                // 1. Project-local Prefabs (.lprefab)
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

                if !is_2d {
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

                    // 3. Built-in 3D Studio Assets (with real GPU 3D thumbnails!)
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
                }
            });
        });
    }

    pub(crate) fn ui_designer(&mut self, ui: &mut egui::Ui) {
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
                        let prefix = if vis { "[ON]" } else { "[OFF]" };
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
                            if ui.small_button("Eliminar Widget").clicked() {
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

    pub(crate) fn ui_luau_editor(&mut self, ui: &mut egui::Ui) {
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

    pub(crate) fn ui_profiler_qa(&mut self, ui: &mut egui::Ui) {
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

    pub(crate) fn ui_vault(&mut self, ui: &mut egui::Ui) {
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

    pub(crate) fn draw_project_hub_modal(&mut self, ctx: &egui::Context) {
        if !self.show_project_hub {
            return;
        }
        let mut open = self.show_project_hub;
        egui::Window::new("Luro   /   Proyectos")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([840.0, 530.0])
            .vscroll(true)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                let mut load_path = None;
                let demos = [
                    ("sanctuary", "Santuario de las Nubes", "Aventura  /  Blender"),
                    ("oasis", "Oasis", "Aventura  /  Desierto"),
                    ("neon", "Neón", "FPS  /  Arena"),
                ];
                if std::path::Path::new("examples/world3d").is_dir() {
                    ui.label(egui::RichText::new("EXPLORAR EN 3D").size(11.0).strong()
                        .color(egui::Color32::from_rgb(97, 208, 198)));
                    ui.add_space(5.0);
                    ui.columns(3, |cols| {
                        for (col, (folder, title, genre)) in cols.iter_mut().zip(demos) {
                            let root = format!("examples/world3d/{folder}");
                            let key = format!("{root}/preview.png");
                            let mut clicked = false;
                            if !self.sprite_thumbnails.contains_key(&key) {
                                if let Ok(img) = image::open(&key) {
                                    let img = img.thumbnail(512, 288).to_rgba8();
                                    let size = [img.width() as usize, img.height() as usize];
                                    let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                                    let handle = ctx.load_texture(&key, color, egui::TextureOptions::LINEAR);
                                    self.sprite_thumbnails.insert(key.clone(), handle);
                                }
                            }
                            if let Some(tex) = self.sprite_thumbnails.get(&key) {
                                let w = col.available_width();
                                let image = egui::Image::new((tex.id(), egui::vec2(w, w * 0.5625)))
                                    .rounding(7.0).sense(egui::Sense::click());
                                clicked = col.add(image).on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text("Abrir en el visor 3D").clicked();
                            }
                            if col.link(egui::RichText::new(title).strong()).clicked() || clicked {
                                load_path = Some((title.to_string(), format!("{root}/scenes/main.lscene")));
                            }
                            col.weak(genre);
                        }
                    });
                    ui.add_space(8.0);
                    ui.separator();
                }
                ui.add_space(8.0);
                ui.columns(2, |cols| {
                    // Left column: Recent projects & playable demos
                    cols[0].strong("Recientes y ejemplos");
                    cols[0].add_space(4.0);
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
                                if let Some(dir) = ccg_project_dir_for_scene(&path) {
                                    self.rules_studio.load_catalog_path(&format!("{dir}/rules/catalog.json"));
                                }
                                record_recent_project(&mut self.recent_projects, &name, &path);
                                self.show_project_hub = false;
                                self.toast(format!("Proyecto abierto: {name}"));
                            }
                            Err(e) => self.toast(format!("No se pudo abrir '{path}': {e}")),
                        }
                    }

                    // Right column: Visual New Project Creator
                    cols[1].strong("Crear un proyecto");
                    cols[1].add_space(6.0);
                    cols[1].horizontal(|ui| {
                        ui.label("Nombre:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.hub_new_project_name)
                                .desired_width(f32::INFINITY),
                        );
                    });
                    cols[1].add_space(6.0);
                    let templates = [
                        ("Proyecto 2D en Blanco", "Escena 2D completamente limpia (cámara ortográfica + sprites)"),
                        ("Plataformas 2D", "Sprite Sheet GPU animado, colisiones y monedas"),
                        ("Dungeon Top-Down 2D", "Exploración cenital 2D con muros sólidos y combate"),
                        ("Aventura RPG 3D", "Valle 3D, NPC Tienda, Cristales, Enemigos A* y Portales"),
                        ("Ciudadela Boss 3D", "Arena del Titán de Obsidiana + Intro Cinemática BossReveal"),
                        ("Arena Shooter FPS 3D", "Combate de plasma iluminado, pilares neon y oleadas"),
                        ("3D desde una descripción", "Combina bosque, oasis, nieve o neón con aventura o FPS."),
                    ];
                    let selected = &mut self.hub_new_project_template;
                    egui::ComboBox::from_id_salt("hub_templates")
                        .width(cols[1].available_width())
                        .selected_text(templates[*selected].0)
                        .show_ui(&mut cols[1], |ui| {
                            for (idx, (title, _)) in templates.iter().enumerate() {
                                ui.selectable_value(selected, idx, *title);
                            }
                        });
                    cols[1].weak(templates[*selected].1);
                    if *selected == 6 {
                        cols[1].add(egui::TextEdit::multiline(&mut self.hub_brief)
                            .desired_rows(2).desired_width(f32::INFINITY)
                            .hint_text("Ej. FPS en una arena de neón"));
                        cols[1].horizontal(|ui| {
                            ui.label("Semilla");
                            ui.add(egui::DragValue::new(&mut self.hub_seed));
                            let plan = luro_ai::world3d::World3d::from_prompt(&self.hub_brief);
                            ui.weak(format!("{}  /  {:?}", plan.style.label(), plan.gameplay));
                            if plan.gameplay == luro_ai::world3d::Gameplay::Adventure {
                                egui::ComboBox::from_id_salt("start_character").selected_text(&self.hub_character)
                                    .width(90.0).show_ui(ui,|ui|{
                                        ui.selectable_value(&mut self.hub_character,"Clásico".into(),"Clásico");
                                        for a in luro_render::library::ASSETS.iter().filter(|a|a.character()) {
                                            ui.selectable_value(&mut self.hub_character,a.name.into(),a.name);
                                        }
                                    });
                            }
                        });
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
                        let dirs = std::fs::create_dir_all("projects")
                            .and_then(|_| std::fs::create_dir(&proj_dir))
                            .and_then(|_| std::fs::create_dir(&scenes_dir))
                            .and_then(|_| std::fs::create_dir_all(proj_dir.join("assets/sprites")))
                            .and_then(|_| std::fs::create_dir_all(proj_dir.join("assets/models")));
                        if let Err(e) = dirs {
                            self.toast(format!("No se pudo crear projects/{slug}. {e}"));
                            return;
                        }
                        let mut doc = match self.hub_new_project_template {
                            6 => {
                                let mut plan = luro_ai::world3d::World3d::from_prompt(&self.hub_brief);
                                plan.seed = self.hub_seed;
                                let mut scene = plan.build(proj_name);
                                if let Some(actor) = luro_render::library::ASSETS.iter().find(|a|
                                    a.character() && a.name==self.hub_character && plan.gameplay==luro_ai::world3d::Gameplay::Adventure) {
                                    if let Err(err) = scene.set_character(actor.uri, Some(3.1)) {
                                        self.toast(err);
                                        return;
                                    }
                                }
                                scene
                            }
                            0 => {
                                let mut d = SceneDocument::default_starter(SceneMode::D2);
                                d.name = proj_name.to_string();
                                d
                            }
                            1 => procedural::generate_2d_scene(proj_name, true),
                            2 => procedural::generate_2d_scene(proj_name, false),
                            4 => procedural::generate_boss_citadel_scene(proj_name, "template://adventure3d"),
                            5 => procedural::generate_fps_arena_scene(proj_name, 77),
                            _ => procedural::generate_3d_adventure_scene(proj_name, 42),
                        };
                        let manifest = luro_core::ProjectManifest::new(proj_name, doc.mode);
                        doc.asset_root = Some(proj_dir.clone());
                        if let Err(e) = manifest.save_to_file(proj_dir.join("luro.toml")) {
                            self.toast(format!("Error creando luro.toml: {e}"));
                            return;
                        }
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
        self.show_project_hub &= open;
    }

    pub(crate) fn ui_export(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for &target in ExportTarget::all() {
                if ui.button(target.display_name()).clicked() {
                    let doc = self.world.to_scene_document();
                    let cwd = std::env::current_dir().ok();
                    match cook_and_export(&doc, target, "dist", cwd.as_deref()) {
                        Ok(report) => {
                            self.export_status = format!(
                                "[OK] {} -> {} ({} KB | {} chunks | {} | SHA {})",
                                target.folder_name(),
                                report.output_dir.display(),
                                (report.lpak_bytes / 1024).max(1),
                                report.chunks_packed,
                                target.texture_compression(),
                                &report.bundle_sha256[..12],
                            );
                            self.log(format!("[Cooker] {}", self.export_status));
                            self.toast(format!("Exportado {}", target.display_name()));
                            self.last_cook_report = Some(report);
                        }
                        Err(e) => {
                            self.export_status = format!("[Error] Error al exportar: {e}");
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
                ui.colored_label(egui::Color32::from_rgb(251, 191, 36), format!("[WARN] {w}"));
            }
        }
    }

    pub(crate) fn ui_console(&mut self, ui: &mut egui::Ui) {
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

    pub(crate) fn ui_ai_settings(&mut self, ui: &mut egui::Ui) {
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
