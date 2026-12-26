//! Visual Blueprints, Live ShaderGraph, Skeletal Animator + Cinematic Sequencer & Multimodal AI.

use crate::*;

impl LuroEditorApp {
    pub(crate) fn ui_behavior_graph(&mut self, ui: &mut egui::Ui) {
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

    pub(crate) fn ui_shader_graph(&mut self, ui: &mut egui::Ui) {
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
            if ui.small_button("Aplicar Shader en Vivo").clicked() {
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

    pub(crate) fn switch_character(&mut self, uri: &str) -> Result<(), String> {
        let resolved = luro_render::model_uri(&self.world, uri);
        let rig = SkinnedAsset::load_character(&resolved)?;
        if rig.action_clip(luro_core::Action::Idle).is_none() || rig.action_clip(luro_core::Action::Walk).is_none() {
            return Err("El GLB necesita Idle y Walk o Run".into());
        }
        self.sync_terrain_document();
        let before = self.world.to_scene_document();
        let mut after = before.clone();
        after.set_character(uri, uri.starts_with("builtin://").then_some(3.1))?;
        self.session.undo_stack.push(EditorCommand::SceneSnapshot {
            label: "Cambiar personaje".into(), before, after: after.clone(),
        });
        self.world = LuroWorld::from_scene(&after);
        self.motion_preview_playing = true;
        Ok(())
    }

    fn player_animator(&mut self, ui: &mut egui::Ui) -> bool {
        let player = self.world.ecs.query::<(&Tag, &MeshComponent, &Transform3D)>()
            .iter().find(|(_, (tag, _, _))| tag.0 == "Player")
            .map(|(_, (_, mesh, t))| (mesh.mesh_uri.clone(), *t));
        let Some((uri, t)) = player else { return false };
        let editing = self.session.play_state == EditorPlayState::Editing;
        let mut change = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Personaje");
            ui.add_enabled_ui(editing, |ui| {
                egui::ComboBox::from_id_salt("character_select").selected_text("Cambiar modelo")
                    .show_ui(ui, |ui| {
                        for a in luro_render::library::all().filter(|a|a.character()) {
                            if ui.selectable_label(uri == a.uri,format!("{} · 12 movimientos",a.name)).clicked() {
                                change=Some(a.uri.into());
                            }
                        }
                        for (name, path) in &self.saved_glb_models {
                            if path.ends_with(".glb") && ui.selectable_label(uri.ends_with(&format!("/{name}.glb")), name).clicked() {
                                change = Some(format!("assets/models/{name}.glb"));
                            }
                        }
                    });
                if ui.button("Encuadrar").clicked() {
                    self.camera.target = t.position;
                    self.camera.position = t.position + (t.rotation * Vec3::new(-1.88, 0.0, 2.55)
                        + Vec3::Y * 0.54) * t.scale.y.abs().max(0.1);
                }
            });
            ui.weak(&uri);
        });
        if let Some(uri) = change {
            match self.switch_character(&uri) {
                Ok(()) => self.toast("Personaje listo · Ctrl+S para guardar"),
                Err(err) => self.toast(err),
            }
            return true;
        }
        if !luro_render::library::get(&uri).is_some_and(|a|a.character()) && !uri.ends_with(".glb") { return false; }
        let key = luro_render::model_uri(&self.world, &uri);
        let Some(result) = self.renderer.player_rig(&key) else {
            ui.weak("Abre el visor 3D para cargar el personaje.");
            return true;
        };
        let rig = match result {
            Ok(rig) => rig,
            Err(e) => { ui.label(format!("Modelo estático · {e}")); return true; }
        };
        let motion = &mut self.world.player_motion;
        let active = rig.action_clip(motion.action).unwrap_or(0);
        let (mut index, mut time) = motion.preview.unwrap_or((active, motion.seconds));
        if index >= rig.clips.len() { index = 0; }
        let clip = &rig.clips[index];
        let end = clip.duration.max(0.01);
        if time > end && (editing || motion.action.looping()) { time %= end; }
        time = time.min(end);
        ui.horizontal_wrapped(|ui| {
            ui.weak(format!("{} huesos   /   {} clips", rig.bones.len(), rig.clips.len()));
            ui.strong(&clip.name);
            if !editing { ui.label("Controlado por el juego"); }
        });
        if !editing {
            ui.add(egui::ProgressBar::new(time / end));
            return true;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(if self.motion_preview_playing {"Pausar"} else {"Reproducir"}).clicked() {
                self.motion_preview_playing = !self.motion_preview_playing;
            }
            ui.add(egui::Slider::new(&mut self.motion_preview_rate, 0.1..=2.0).text("Velocidad"));
            if ui.add(egui::Slider::new(&mut time, 0.0..=end).suffix(" s")).changed() {
                self.motion_preview_playing = false;
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (i, c) in rig.clips.iter().enumerate() {
                if ui.selectable_label(index == i, &c.name).clicked() {
                    index = i;
                    time = 0.0;
                    self.motion_preview_playing = true;
                }
            }
        });
        motion.preview = Some((index, time));
        true
    }

    pub(crate) fn ui_animator(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.movie_tab,false,"Personaje");
            ui.selectable_value(&mut self.movie_tab,true,"Cine y video");
        });
        if self.movie_tab {
            egui::ScrollArea::vertical().show(ui,|ui|self.ui_sequence(ui));
            return;
        }
        if self.world.mode == SceneMode::D3 && self.player_animator(ui) { return; }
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
                ui.strong(format!("Timeline ({:.2}s / {:.2}s)", self.anim_time, dur));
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

    }

    fn ui_sequence(&mut self,ui:&mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Cámara");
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
                        effects: vec![], actors: vec![], cuts: vec![], score: Default::default(), takes: vec![], acting: vec![],
                        secondary: vec![], footing: vec![], lighting: None, terrain: None, strands: vec![], facial: vec![], presence: vec![], garments: vec![],
                        autoplay_on_enter: true,
                        camera_rail: false,
                        lens: None,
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
                    if ui.small_button("Pausar").clicked() {
                        self.cinematic_playing = false;
                        self.cinematic_subtitle = None;
                    }
                } else if ui.small_button("▶ Previsualizar").clicked() {
                    self.cinematic_playing = track.check_takes().is_ok();
                    self.audio.stop_movie();
                    if self.cinematic_time>=dur {self.cinematic_time = 0.0;}
                }
                if ui.button("Salir de la toma").clicked() {
                    self.video.preview = false;
                    self.cinematic_playing=false;
                    self.world.cinematic_cursor=None;
                    self.cinematic_time=0.0;
                    self.cinematic_subtitle=None;
                }
                if ui.add(egui::Slider::new(&mut self.cinematic_time, 0.0..=dur).text("Tiempo (s)")).changed() {
                    self.cinematic_playing = false;
                    self.world.cinematic_cursor = Some(self.cinematic_time);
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
        if self.world.cinematic_track.is_some() {
            self.ui_video_output(ui);
        }
        self.ui_soundtrack(ui);
        let selected=self.session.selected_entity.and_then(|id|self.world.entity_by_uuid(id));
        let mut pose_remove:Option<(String,usize)>=None;
        if let Some(track)=&mut self.world.cinematic_track {
            ui.separator();
            ui.collapsing("Planos",|ui|{
                if let Some(last)=track.keyframes.last() {
                    let end=last.time;
                    let mut duration=end;
                    let lower=track.keyframes.iter().rev().nth(1).map_or(0.,|k|k.time+0.01);
                    if ui.add(egui::DragValue::new(&mut duration).prefix("Fin de la secuencia ").suffix(" s").speed(0.01).range(lower.min(600.)..=600.)).changed(){
                        track.keyframes.last_mut().unwrap().time=duration;
                        for t in &mut track.cuts{if *t==end{*t=duration;}}
                        self.cinematic_time=self.cinematic_time.min(duration);
                    }
                }
                for k in &mut track.keyframes {
                    ui.horizontal_wrapped(|ui|{
                        ui.label(format!("{:.2} s",k.time));
                        if ui.button("Usar vista").clicked(){
                            k.camera_pos=self.camera.position.to_array();
                            k.camera_target=self.camera.target.to_array();
                        }
                        ui.add(egui::DragValue::new(&mut k.fov_degrees).range(10.0..=135.).suffix("°"));
                        let mut cut=track.cuts.contains(&k.time);
                        if ui.checkbox(&mut cut,"Corte").changed(){
                            if cut {track.cuts.push(k.time)} else {track.cuts.retain(|t|*t!=k.time)}
                        }
                    });
                }
            });
            if let Some(entity)=selected {
                if ui.button("Añadir pose del objeto seleccionado").clicked() {
                    if let (Ok(n),Ok(t))=(self.world.ecs.get::<&luro_core::Name>(entity),self.world.ecs.get::<&Transform3D>(entity)) {
                        if !track.actors.iter().any(|a|a.target==n.0) {
                            track.actors.push(luro_core::ActorTrack{target:n.0.clone(),keys:vec![]});
                        }
                        let a=track.actors.iter_mut().find(|a|a.target==n.0).unwrap();
                        let time=self.cinematic_time;
                        a.keys.retain(|k|(k.time-time).abs()>0.0001);
                        a.keys.push(luro_core::ActorKey{time,position:t.position.to_array(),
                            yaw:t.rotation.to_euler(EulerRot::YXZ).0.to_degrees(),clip:String::new(),speed:1.,ease:false});
                        a.keys.sort_by(|a,b|a.time.total_cmp(&b.time));
                    }
                }
            }
            for actor in &mut track.actors {
                ui.collapsing(format!("{} · {} poses",actor.target,actor.keys.len()),|ui|{
                    let mut remove=None;
                    for (idx,k) in actor.keys.iter_mut().enumerate() {
                        ui.horizontal_wrapped(|ui|{
                            ui.label(format!("{:.2} s",k.time));
                            ui.add(egui::TextEdit::singleline(&mut k.clip).hint_text("Run").desired_width(85.));
                            for (v,axis) in k.position.iter_mut().zip(["X ","Y ","Z "]) {
                                ui.add(egui::DragValue::new(v).speed(0.02).prefix(axis));
                            }
                            ui.add(egui::DragValue::new(&mut k.yaw).suffix("°"));
                            ui.add(egui::DragValue::new(&mut k.speed).speed(0.01).range(0.0..=10.0).suffix("x"));
                            ui.checkbox(&mut k.ease,"Suave");
                            if ui.small_button(luro_editor::cinema_i18n::tr("cinema.pose.remove"))
                                .on_hover_text(luro_editor::cinema_i18n::tr("cinema.pose.remove_hint")).clicked(){remove=Some(idx);}
                        });
                    }
                    if let Some(i)=remove{pose_remove=Some((actor.target.clone(),i));}
                });
            }
            let layered:Vec<String>=track.actors.iter()
                .filter(|a|a.keys.is_empty() && luro_core::cinema_refs::has_own_layers(track,&a.target))
                .map(|a|a.target.clone()).collect();
            track.actors.retain(|a|!a.keys.is_empty() || layered.contains(&a.target));
            ui.collapsing(format!("Efectos · {}",track.effects.len()),|ui|{
                use luro_core::FxKind::*;
                let kinds=[(Slash,"Corte"),(Impact,"Impacto"),(Lightning,"Rayo"),(Nova,"Nova"),
                           (Shield,"Escudo"),(Dash,"Estela"),(Charge,"Carga")];
                let end=(track.duration()-0.001).max(0.);
                if ui.add_enabled(end>0. && track.effects.len()<256, egui::Button::new("+ Efecto en el foco de cámara")).clicked(){
                    track.effects.push(luro_core::EffectCue {
                        kind:Impact, time:self.cinematic_time.min(end), duration:0.4,
                        radius:1., origin:self.camera.target.to_array(), target:None, color:[1.,0.52,0.08]
                    });
                    self.world.cinematic_cursor=Some(self.cinematic_time);
                }
                let mut remove=None;
                let mut seek=false;
                for (idx,fx) in track.effects.iter_mut().enumerate(){
                    ui.push_id(idx,|ui|{
                        ui.horizontal_wrapped(|ui|{
                            egui::ComboBox::from_id_salt("fx")
                                .selected_text(kinds.iter().find(|v|v.0==fx.kind).unwrap().1)
                                .show_ui(ui,|ui|{
                                    for (kind,name) in kinds{ui.selectable_value(&mut fx.kind,kind,name);}
                                });
                            ui.add(egui::DragValue::new(&mut fx.time).speed(0.01).range(0.0..=end).prefix("Inicio ").suffix(" s"));
                            ui.add(egui::DragValue::new(&mut fx.duration).speed(0.01).range(0.01..=30.).prefix("Duración ").suffix(" s"));
                            ui.add(egui::DragValue::new(&mut fx.radius).speed(0.02).range(0.01..=100.).prefix("Radio ").suffix(" m"));
                            ui.color_edit_button_rgb(&mut fx.color);
                            if ui.small_button("Ver").clicked(){
                                self.cinematic_playing=false;
                                self.cinematic_time=(fx.time+fx.duration*0.3).min(end);
                                self.world.cinematic_cursor=Some(self.cinematic_time);
                                seek=true;
                            }
                            if ui.small_button("Quitar").clicked(){remove=Some(idx);}
                        });
                        ui.horizontal_wrapped(|ui|{
                            ui.label("Origen");
                            for v in &mut fx.origin{ui.add(egui::DragValue::new(v).speed(0.02));}
                            let mut directed=fx.target.is_some();
                            if ui.checkbox(&mut directed,"Destino").changed(){
                                fx.target=directed.then(||[fx.origin[0],fx.origin[1],fx.origin[2]+1.]);
                            }
                            if let Some(to)=&mut fx.target{
                                for v in to{ui.add(egui::DragValue::new(v).speed(0.02));}
                            }
                        });
                        ui.separator();
                    });
                }
                if let Some(idx)=remove{track.effects.remove(idx);}
                if seek {
                    if let Some(s)=track.sample(self.cinematic_time){
                        self.camera.position=Vec3::from_array(s.camera_pos);
                        self.camera.target=Vec3::from_array(s.camera_target);
                        self.camera.fov_degrees=s.fov_degrees;
                    }
                }
            });

        }
        if let Some((actor,index))=pose_remove {
            if let Err(r)=luro_editor::cinema_edit::remove_pose(&mut self.session,&mut self.world,&actor,index) {
                self.cinema_refused(&r);
            }
        }
        if self.world.cinematic_track.is_some() {
            ui.separator();
            self.ui_cinema_layers(ui);
        }
    }

    pub(crate) fn ui_multimodal_ai(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Backend Multimodal:");
            ui.selectable_value(&mut self.mm_config.backend, MultimodalBackend::ProceduralZeroCost, "Sintetizador PBR ($0)");
            ui.selectable_value(&mut self.mm_config.backend, MultimodalBackend::ComfyUiLocal, "ComfyUI Local");
            ui.selectable_value(&mut self.mm_config.backend, MultimodalBackend::OpenAiImagesByok, "OpenAI Images BYOK");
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
            if ui.button("Generar / Reutilizar PBR").clicked() {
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
                        self.mm_status = format!("[OK] {} -> {} (aplicado a entidad seleccionada)", mat.vault_id, mat.summary);
                        self.toast(if mat.reused_from_vault { "Textura PBR reutilizada del Vault (0 costo)" } else { "Textura PBR generada y guardada en Vault" });
                    }
                    Err(e) => self.mm_status = format!("[Error] {e}"),
                }
            }
        });

        // 2. 3D Asset generator
        ui.horizontal(|ui| {
            ui.strong("Asset 3D / Prefab por Prompt:");
            ui.add(egui::TextEdit::singleline(&mut self.mm_model_prompt).desired_width(280.0));
            if ui.button("Generar y Colocar en Escena").clicked() {
                let (name, uri) = pick_mesh_for_3d_prompt(&self.mm_model_prompt, self.world.mode);
                self.spawn_asset(name, uri, [1.0, 1.0, 1.0, 1.0], 0.0, false, None);
                self.mm_status = format!("[OK] Colocado '{}' ({}) reutilizando geometría estilizada + Vault", name, uri);
            }
        });

        if !self.mm_status.is_empty() {
            ui.colored_label(egui::Color32::from_rgb(110, 231, 183), &self.mm_status);
        }
    }

}
