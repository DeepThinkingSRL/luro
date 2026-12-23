//! Live 2D/3D wgpu Viewport, Gizmos, Sims Free-Drag, Sculpt/Foliage Brushes & Play Mode HUD.

use crate::*;

impl LuroEditorApp {
    // --- Tab Content Renderers ---

    pub(crate) fn ui_viewport(&mut self, ui: &mut egui::Ui, render_state: Option<&eframe::egui_wgpu::RenderState>) {
        // Play-In-Editor CCG Mode: when a CCG project (with `rules/catalog.json`) is playing,
        // the Editor Viewport runs the exact same live 3D PBR Card Game runtime as standalone `luro-ccg`!
        if self.session.play_state != EditorPlayState::Editing {
            if let Some(ccg_dir) = self.pending_ccg_play_dir.take() {
                if let Some(rs) = render_state {
                    let edited_scene = Some(self.world.to_scene_document());
                    let expected_cat = format!("{}/rules/catalog.json", ccg_dir.to_string_lossy().replace('\\', "/"));
                    let cat_override = if self.rules_studio.catalog_path.replace('\\', "/") == expected_cat {
                        Some(self.rules_studio.catalog.clone())
                    } else {
                        None
                    };
                    self.ccg_play_runtime = Some(
                        luro_editor::ccg_runtime::LuroCcgApp::new_embedded_in_editor(
                            rs,
                            ccg_dir,
                            edited_scene,
                            cat_override,
                        ),
                    );
                } else {
                    self.pending_ccg_play_dir = Some(ccg_dir);
                }
            }
            if let Some(ccg) = &mut self.ccg_play_runtime {
                ccg.update_in_viewport(
                    ui,
                    render_state,
                    self.session.play_state == EditorPlayState::Paused,
                );
                return;
            }
        }

        let avail = ui.available_size();
        let ppp = ui.ctx().pixels_per_point();
        let px_w = (avail.x * ppp).round().max(64.0) as u32;
        let px_h = (avail.y * ppp).round().max(64.0) as u32;
        self.camera.aspect_ratio = (px_w as f32) / (px_h.max(1) as f32);
        if self.needs_initial_2d_fit && self.world.mode == SceneMode::D2 {
            self.fit_fixed_2d_camera();
            self.needs_initial_2d_fit = false;
        }
        if self.session.play_state == EditorPlayState::Playing && luro_stdlib::is_fixed_camera_2d(&self.world) {
            let target_w = 8.0 * (16.0 / 9.0);
            self.camera.ortho_size = (target_w / self.camera.aspect_ratio.max(0.25)).max(8.0);
        }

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
                    self.toast(format!("Shader GPU compilado en vivo: {uri}"));
                }
                Err(e) => {
                    self.shader_validation_status = format!("Error Shader GPU ({uri}): {e}");
                    self.toast(format!("Error Shader GPU ({uri}): {e}"));
                }
            }
        }
        if let Some(preset) = self.pending_hdri_preset.take() {
            self.renderer.set_hdri_preset(&rs.device, &rs.queue, preset);
            self.hdri_preset = preset;
        }
        if let Some(path) = self.pending_hdri_file.take() {
            match self.renderer.load_hdri_file(&rs.device, &rs.queue, &path) {
                Ok(()) => self.toast(format!("Skybox HDRI cargado: {}", path.file_name().unwrap_or_default().to_string_lossy())),
                Err(e) => self.toast(format!("Error cargando HDRI: {e}")),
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

        if let Some(camera) = self.film_preview() {
            self.draw_film(ui, rs, camera);
            return;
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
                let ring_col = self.sculpt_brush.ring_color();
                self.hover_terrain_hit.map(|p| (p, self.sculpt_radius, ring_col))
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
                    post_process: self.world.post_process,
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

            // Draw Unity-Style 3D Cinema Camera Icon + Near/Far View Frustum Pyramid for every CameraComponent!
            let mut selected_cam_info: Option<(String, Transform3D, luro_core::CameraComponent)> = None;
            let mut clicked_cam_uuid: Option<uuid::Uuid> = None;
            if self.session.play_state == EditorPlayState::Editing && self.world.mode == SceneMode::D3 {
                let vp_mat = self.camera.view_projection();
                let proj_pt = |w: Vec3| -> Option<egui::Pos2> {
                    let clip = vp_mat * glam::Vec4::new(w.x, w.y, w.z, 1.0);
                    if clip.w <= 0.05 {
                        return None;
                    }
                    let ndc = clip.truncate() / clip.w;
                    Some(egui::pos2(
                        rect.min.x + (ndc.x * 0.5 + 0.5) * rect.width(),
                        rect.min.y + (0.5 - ndc.y * 0.5) * rect.height(),
                    ))
                };
                let cam_painter = ui.painter().with_clip_rect(rect);
                let click_pos = if response.clicked_by(egui::PointerButton::Primary) {
                    response.interact_pointer_pos()
                } else {
                    None
                };

                let cam_list: Vec<(uuid::Uuid, String, Transform3D, luro_core::CameraComponent)> = self
                    .world
                    .ecs
                    .query::<(&luro_core::StableId, &Name, &Transform3D, &luro_core::CameraComponent)>()
                    .iter()
                    .map(|(_, (sid, name, tr, cam))| (sid.0, name.0.clone(), *tr, cam.clone()))
                    .collect();

                for (cid, cname, tr, cam) in cam_list {
                    let is_sel = self.session.is_selected(cid);
                    if is_sel && selected_cam_info.is_none() {
                        selected_cam_info = Some((cname.clone(), tr, cam.clone()));
                    }
                    let col = if is_sel {
                        egui::Color32::from_rgb(56, 224, 255)
                    } else if cam.active {
                        egui::Color32::from_rgb(245, 206, 98)
                    } else {
                        egui::Color32::from_rgb(175, 188, 212)
                    };
                    let fwd = (tr.rotation * -Vec3::Z).normalize_or_zero();
                    let right = (tr.rotation * Vec3::X).normalize_or_zero();
                    let up = (tr.rotation * Vec3::Y).normalize_or_zero();
                    let fov_rad = match cam.projection {
                        luro_core::CameraProjection::Perspective { fov_degrees } => {
                            fov_degrees.clamp(15.0, 120.0).to_radians()
                        }
                        luro_core::CameraProjection::Orthographic { .. } => 45.0_f32.to_radians(),
                    };
                    let near_len = 0.65_f32;
                    let frustum_len = if is_sel { 5.2 } else { 2.8 };
                    let near_hh = (fov_rad * 0.5).tan() * near_len;
                    let near_hw = near_hh * 1.777;
                    let far_hh = (fov_rad * 0.5).tan() * frustum_len;
                    let far_hw = far_hh * 1.777;
                    let near_c = tr.position + fwd * near_len;
                    let far_c = tr.position + fwd * frustum_len;
                    let near_corners = [
                        near_c - right * near_hw + up * near_hh,
                        near_c + right * near_hw + up * near_hh,
                        near_c + right * near_hw - up * near_hh,
                        near_c - right * near_hw - up * near_hh,
                    ];
                    let far_corners = [
                        far_c - right * far_hw + up * far_hh,
                        far_c + right * far_hw + up * far_hh,
                        far_c + right * far_hw - up * far_hh,
                        far_c - right * far_hw - up * far_hh,
                    ];
                    if let Some(p_orig) = proj_pt(tr.position) {
                        let p_near: Vec<Option<egui::Pos2>> = near_corners.iter().map(|&c| proj_pt(c)).collect();
                        let p_far: Vec<Option<egui::Pos2>> = far_corners.iter().map(|&c| proj_pt(c)).collect();
                        let ray_stroke = egui::Stroke::new(
                            if is_sel { 1.8_f32 } else { 1.15_f32 },
                            egui::Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), if is_sel { 225 } else { 145 }),
                        );
                        for i in 0..4 {
                            if let (Some(a), Some(b)) = (p_near[i], p_far[i]) {
                                cam_painter.line_segment([a, b], ray_stroke);
                            } else if let Some(b) = p_far[i] {
                                cam_painter.line_segment([p_orig, b], ray_stroke);
                            }
                            if let (Some(a), Some(b)) = (p_near[i], p_near[(i + 1) % 4]) {
                                cam_painter.line_segment([a, b], ray_stroke);
                            }
                            if let (Some(a), Some(b)) = (p_far[i], p_far[(i + 1) % 4]) {
                                cam_painter.line_segment([a, b], ray_stroke);
                            }
                        }
                        // Up-orientation triangle above the far frustum plane (Unity / Blender style)
                        if let Some(up_tip) = proj_pt(far_c + up * (far_hh * 1.32)) {
                            if let (Some(tl), Some(tr_p)) = (p_far[0], p_far[1]) {
                                cam_painter.line_segment([tl, up_tip], ray_stroke);
                                cam_painter.line_segment([tr_p, up_tip], ray_stroke);
                            }
                        }
                        // Classic Unity Cinema Camera Icon (body + 2 reels + flared lens!)
                        let icon_bg = egui::Color32::from_rgba_unmultiplied(18, 22, 34, 232);
                        let body = egui::Rect::from_center_size(p_orig + egui::vec2(-2.0, 2.0), egui::vec2(20.0, 13.0));
                        cam_painter.rect_filled(body, 3.0, icon_bg);
                        cam_painter.rect_stroke(body, 3.0, egui::Stroke::new(1.7_f32, col));
                        // Two film reels sitting on top of the camera body
                        let reel_l = egui::pos2(body.min.x + 5.5, body.min.y - 3.8);
                        let reel_r = egui::pos2(body.max.x - 5.5, body.min.y - 3.8);
                        cam_painter.circle_filled(reel_l, 4.2, icon_bg);
                        cam_painter.circle_stroke(reel_l, 4.2, egui::Stroke::new(1.5_f32, col));
                        cam_painter.circle_filled(reel_r, 4.2, icon_bg);
                        cam_painter.circle_stroke(reel_r, 4.2, egui::Stroke::new(1.5_f32, col));
                        // Trapezoidal lens barrel on the right side
                        let lens = vec![
                            egui::pos2(body.max.x, body.center().y - 3.0),
                            egui::pos2(body.max.x + 7.5, body.center().y - 6.0),
                            egui::pos2(body.max.x + 7.5, body.center().y + 6.0),
                            egui::pos2(body.max.x, body.center().y + 3.0),
                        ];
                        cam_painter.add(egui::Shape::convex_polygon(
                            lens,
                            icon_bg,
                            egui::Stroke::new(1.6_f32, col),
                        ));
                        let label = if cam.active {
                            format!("★ {cname}")
                        } else {
                            cname.clone()
                        };
                        cam_painter.text(
                            p_orig + egui::vec2(0.0, -17.0),
                            egui::Align2::CENTER_CENTER,
                            label,
                            egui::FontId::proportional(11.0),
                            col,
                        );
                        let hit_r = egui::Rect::from_center_size(p_orig, egui::vec2(38.0, 30.0));
                        if click_pos.is_some_and(|cp| hit_r.contains(cp)) {
                            clicked_cam_uuid = Some(cid);
                            selected_cam_info = Some((cname, tr, cam));
                        }
                    }
                }
                if let Some(cid) = clicked_cam_uuid {
                    self.session.select_single(Some(cid));
                }
            }

            // Unity-Style Live GPU "Camera Preview" PiP in the bottom-right corner whenever a Camera is selected!
            let mut cam_preview_rect: Option<egui::Rect> = None;
            if let Some((cname, tr, cam)) = selected_cam_info {
                let preview_w = (rect.width() * 0.28).clamp(220.0, 320.0);
                let preview_h = (preview_w * 9.0 / 16.0).round();
                let header_h = 22.0;
                let pip_total = egui::vec2(preview_w + 6.0, preview_h + header_h + 6.0);
                let pip_rect = egui::Rect::from_min_size(
                    egui::pos2(rect.max.x - pip_total.x - 14.0, rect.max.y - pip_total.y - 14.0),
                    pip_total,
                );
                cam_preview_rect = Some(pip_rect);

                let mut prev_cam = ViewportCamera::default();
                let fwd = (tr.rotation * -Vec3::Z).normalize_or_zero();
                let up_vec = (tr.rotation * Vec3::Y).normalize_or_zero();
                let dist = if fwd.y < -0.05 {
                    ((0.40 - tr.position.y) / fwd.y).clamp(4.0, 28.0)
                } else {
                    12.0
                };
                prev_cam.position = tr.position;
                prev_cam.target = tr.position + fwd * dist;
                prev_cam.up = if up_vec.length_squared() > 0.01 { up_vec } else { Vec3::Y };
                prev_cam.near = cam.near.clamp(0.01, 50.0);
                prev_cam.far = cam.far.max(prev_cam.near + 1.0);
                prev_cam.aspect_ratio = 16.0 / 9.0;
                let proj_tag = match cam.projection {
                    luro_core::CameraProjection::Perspective { fov_degrees } => {
                        prev_cam.fov_degrees = fov_degrees.clamp(15.0, 120.0);
                        format!("{:.0}°", prev_cam.fov_degrees)
                    }
                    luro_core::CameraProjection::Orthographic { vertical_size } => {
                        prev_cam.ortho_size = vertical_size.clamp(2.0, 40.0);
                        format!("Orto {:.0}", prev_cam.ortho_size)
                    }
                };

                self.ensure_camera_preview_target(rs, 352, 198);
                if let Some(ptarget) = &self.camera_preview_target {
                    let _ = self.renderer.render_to_view(
                        &rs.device,
                        &rs.queue,
                        &ptarget.view,
                        ptarget.width,
                        ptarget.height,
                        &self.world,
                        &prev_cam,
                        RenderOverlayOptions {
                            show_grid: false,
                            show_colliders: false,
                            enable_shadows: self.enable_shadows,
                            enable_bloom: self.enable_bloom,
                            enable_particles: self.enable_particles,
                            selected_entity: None,
                            multi_selected: Vec::new(),
                            msaa_4x: false,
                            graphics_quality: self.graphics_quality,
                            post_process: self.world.post_process,
                            clear_color: [0.06, 0.08, 0.14, 1.0],
                            ..RenderOverlayOptions::default()
                        },
                    );

                    let pp = ui.painter().with_clip_rect(rect);
                    pp.rect_filled(
                        pip_rect.translate(egui::vec2(3.0, 4.0)),
                        8.0,
                        egui::Color32::from_rgba_unmultiplied(0, 0, 0, 165),
                    );
                    pp.rect_filled(
                        pip_rect,
                        8.0,
                        egui::Color32::from_rgba_unmultiplied(14, 18, 28, 242),
                    );
                    let border_col = if cam.active {
                        egui::Color32::from_rgb(235, 192, 84)
                    } else {
                        egui::Color32::from_rgb(56, 189, 248)
                    };
                    pp.rect_stroke(pip_rect, 8.0, egui::Stroke::new(1.8_f32, border_col));
                    let title = if cam.active {
                        format!("Camera Preview · {cname} ({proj_tag})  ★")
                    } else {
                        format!("Camera Preview · {cname} ({proj_tag})")
                    };
                    pp.text(
                        egui::pos2(pip_rect.min.x + 10.0, pip_rect.min.y + header_h * 0.5 + 1.0),
                        egui::Align2::LEFT_CENTER,
                        title,
                        egui::FontId::proportional(11.0),
                        border_col,
                    );
                    let img_r = egui::Rect::from_min_size(
                        egui::pos2(pip_rect.min.x + 3.0, pip_rect.min.y + header_h + 3.0),
                        egui::vec2(preview_w, preview_h),
                    );
                    pp.image(
                        ptarget.egui_id,
                        img_r,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                    pp.rect_stroke(
                        img_r,
                        4.0,
                        egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 35)),
                    );
                }
            }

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
                            || cam_preview_rect.is_some_and(|cr| cr.contains(p))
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
                                    self.toast(format!("Seleccionadas {count} entidad(es) (arrastra cualquiera juntas o Ctrl+D)"));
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

                    if !pointer_in_hud && clicked_cam_uuid.is_none() && response.clicked_by(egui::PointerButton::Primary) {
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

                    if self.world.mode == SceneMode::D2 {
                        ui.strong(egui::RichText::new("VISTA 2D").size(10.5).color(egui::Color32::from_rgb(52, 211, 153)));
                        if ui.small_button("Encuadrar").on_hover_text("Centra y ajusta la cámara 2D al lienzo 16:9").clicked() {
                            self.fit_fixed_2d_camera();
                        }
                        if toggle_chip(ui, self.show_grid, "Grid", "Cuadrícula 2D") {
                            self.show_grid = !self.show_grid;
                        }
                        if toggle_chip(ui, self.show_colliders, "Col", "Colisionadores 2D") {
                            self.show_colliders = !self.show_colliders;
                        }
                        if toggle_chip(ui, self.mobile_touch_preview, "Touch", "Previsualizar Controles Táctiles") {
                            self.mobile_touch_preview = !self.mobile_touch_preview;
                        }
                    } else {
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
                        if let Some(browser) = &mut self.lan_browser {
                            self.lan_hosts = browser.poll();
                        }
                        if let Some(net) = &self.net_session {
                            ui.label(egui::RichText::new(format!("Activo: {}", net.status_summary())).color(egui::Color32::from_rgb(74, 222, 128)));
                            if ui.button("Desconectar Co-Op").clicked() {
                                if let Some(s) = self.net_session.take() {
                                    s.disconnect();
                                }
                                for (_, uid) in self.coop_avatars.drain() {
                                    let _ = self.world.despawn_by_uuid(uid);
                                }
                                for uid in self.coop_projectiles.drain(..) {
                                    let _ = self.world.despawn_by_uuid(uid);
                                }
                                self.toast("Sesión Co-Op cerrada");
                                ui.close_menu();
                            }
                        } else {
                            if ui.button("Host Co-Op (puerto 7777 + LAN Beacon)").clicked() {
                                match NetSession::host("0.0.0.0:7777", "EditorHost", &self.world.scene_name) {
                                    Ok(s) => {
                                        let st = s.status_summary();
                                        self.net_session = Some(s);
                                        self.toast(format!("Co-Op iniciado: {st} (visible automáticamente en LAN)"));
                                    }
                                    Err(e) => self.toast(format!("Error iniciando Host Co-Op: {e}")),
                                }
                                ui.close_menu();
                            }
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("PARTIDAS LAN").size(10.0).color(egui::Color32::from_rgb(148, 163, 184)));
                                if ui.small_button("Buscar LAN").clicked() {
                                    if let Some(browser) = &self.lan_browser {
                                        browser.scan_now();
                                    }
                                }
                            });
                            if self.lan_hosts.is_empty() {
                                ui.label(
                                    egui::RichText::new("Sin partidas LAN detectadas (pulsa Buscar LAN)")
                                        .size(10.0)
                                        .color(egui::Color32::from_rgb(120, 134, 156)),
                                );
                            } else {
                                let hosts = self.lan_hosts.clone();
                                for h in hosts {
                                    ui.horizontal(|ui| {
                                        ui.label(format!("{} | {} ({} jug.)", h.host_name, h.scene_name, h.player_count));
                                        if ui.small_button("Unirse").clicked() {
                                            match NetSession::join(&h.connect_addr, "EditorAlly") {
                                                Ok(s) => {
                                                    self.coop_join_addr = h.connect_addr.clone();
                                                    self.net_session = Some(s);
                                                    self.toast(format!("Conectando a {} ({})...", h.host_name, h.connect_addr));
                                                }
                                                Err(e) => self.toast(format!("Error conectando LAN: {e}")),
                                            }
                                            ui.close_menu();
                                        }
                                    });
                                }
                            }
                            ui.separator();
                            ui.label("Conexión directa (IP:Puerto):");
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
                    if self.world.mode == SceneMode::D3 {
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
                            if ui.small_button("Dorado").clicked() {
                                self.world.post_process = PostProcessSettings::golden_hour();
                            }
                            if ui.small_button("Cine").clicked() {
                                self.world.post_process = PostProcessSettings::cinematic_ue5();
                            }
                            if ui.small_button("Fantasia").clicked() {
                                self.world.post_process = PostProcessSettings::vibrant_fantasy();
                            }
                            if ui.small_button("Noir").clicked() {
                                self.world.post_process = PostProcessSettings::noir_moody();
                            }
                            if ui.small_button("Neon").clicked() {
                                self.world.post_process = PostProcessSettings::cyber_neon();
                            }
                        });
                        ui.add(egui::Slider::new(&mut self.world.post_process.exposure, 0.4..=2.2).text("Exposición"));
                        ui.add(egui::Slider::new(&mut self.world.post_process.bloom_intensity, 0.0..=1.8).text("Bloom"));
                        ui.add(egui::Slider::new(&mut self.world.post_process.ssao_strength, 0.0..=1.5).text("SSAO"));
                        ui.add(egui::Slider::new(&mut self.world.post_process.saturation, 0.0..=1.8).text("Saturación"));
                        ui.add(egui::Slider::new(&mut self.world.post_process.contrast, 0.7..=1.5).text("Contraste"));
                        ui.add(egui::Slider::new(&mut self.world.post_process.vignette, 0.0..=0.9).text("Viñeta"));
                        ui.add(egui::Slider::new(&mut self.world.post_process.chromatic_aberration, 0.0..=0.015).text("Aberración Crom."));
                        ui.add(egui::Slider::new(&mut self.world.post_process.dof_strength, 0.0..=1.2).text("DOF Bokeh"));
                        if self.world.post_process.dof_strength > 0.01 {
                            ui.add(egui::Slider::new(&mut self.world.post_process.dof_focus_distance, 2.0..=60.0).text("DOF Foco (m)"));
                            ui.add(egui::Slider::new(&mut self.world.post_process.dof_focus_range, 2.0..=30.0).text("DOF Rango (m)"));
                        }
                        ui.add(egui::Slider::new(&mut self.world.post_process.fog_scale, 0.0..=2.5).text("Niebla"));
                    });
                    }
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
                        self.toast(format!("Vista: {}", preset.label()));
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
                        } else if self.world.mode == SceneMode::D2 {
                            "Modo 2D | Arrastra sprites | Rueda: Zoom | RMB: Mover cámara | W/E/R: Transform".into()
                        } else {
                            "Arrastra objeto (Sims) | Vacio: Marquee | RMB+WASD: Volar | F: Enfocar | Ctrl+K: Comandos".into()
                        }
                    }
                    EditorPlayState::Playing => {
                        if luro_stdlib::is_fixed_camera_2d(&self.world) {
                            "JUGANDO 2D | W/S o ↑/↓ Apuntar Cañón | Espacio / F / Clic: Disparar | E: Reiniciar".into()
                        } else {
                            format!("WASD · F Atacar · R Nova {:.0} · Z Rayo {:.0} · X Escudo {:.0}",self.world.cooldowns[0].ceil(),self.world.cooldowns[1].ceil(),self.world.cooldowns[2].ceil())
                        }
                    }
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

                // Target Lock-On 3D Diamond Reticle (`Tab`)
                if let Some((lock_pos, lock_name)) = self.stdlib.locked_target_world_pos(&self.world) {
                    if let Some((nx, ny)) = self.camera.world_to_screen_norm(lock_pos + Vec3::Y * 1.1, self.world.mode) {
                        if (0.0..=1.0).contains(&nx) && (0.0..=1.0).contains(&ny) {
                            let cx = rect.min.x + nx * rect.width();
                            let cy = rect.min.y + ny * rect.height();
                            let pulse = 15.0 + (self.stdlib.elapsed * 6.0).sin() * 2.5;
                            let gold = egui::Color32::from_rgb(250, 204, 21);
                            let pts = vec![
                                egui::pos2(cx, cy - pulse),
                                egui::pos2(cx + pulse, cy),
                                egui::pos2(cx, cy + pulse),
                                egui::pos2(cx - pulse, cy),
                                egui::pos2(cx, cy - pulse),
                            ];
                            ui.painter().add(egui::Shape::line(pts, egui::Stroke::new(2.2_f32, gold)));
                            ui.painter().circle_filled(egui::pos2(cx, cy), 3.0, gold);
                            ui.painter().text(
                                egui::pos2(cx, cy - pulse - 10.0),
                                egui::Align2::CENTER_CENTER,
                                format!("LOCK: {lock_name}"),
                                egui::FontId::proportional(11.0),
                                gold,
                            );
                        }
                    }
                }

                // Active Melee Combo x1..x3 & Shield Block Combat Pill
                if self.stdlib.melee_combo_step >= 2 || self.stdlib.player_blocking {
                    let pill_txt = if self.stdlib.player_blocking {
                        if self.stdlib.parry_window_timer > 0.0 {
                            "PARRY LISTO!".to_string()
                        } else {
                            "ESCUDO ACTIVO (-70% DMG)".to_string()
                        }
                    } else if self.stdlib.melee_combo_step >= 3 {
                        "COMBO x3 · FINISHER (1.75x)".to_string()
                    } else {
                        "COMBO x2 (1.25x)".to_string()
                    };
                    let pill_col = if self.stdlib.player_blocking {
                        egui::Color32::from_rgb(56, 189, 248)
                    } else {
                        egui::Color32::from_rgb(250, 204, 21)
                    };
                    let pill_rect = egui::Rect::from_center_size(
                        egui::pos2(rect.center().x, rect.max.y - 68.0),
                        egui::vec2(230.0, 24.0),
                    );
                    ui.painter().rect_filled(pill_rect, 6.0, egui::Color32::from_rgba_unmultiplied(12, 18, 30, 215));
                    ui.painter().rect_stroke(pill_rect, 6.0, egui::Stroke::new(1.5_f32, pill_col));
                    ui.painter().text(
                        pill_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        pill_txt,
                        egui::FontId::proportional(12.0),
                        pill_col,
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
                    format!("IA terminó ({done}/{total} pasos) — Acepta o Revierte en el Copiloto")
                } else {
                    format!("IA construyendo en vivo ({done}/{total}): {}", live.steps[done].label)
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

    pub(crate) fn is_ground_or_terrain(&self, uuid: uuid::Uuid) -> bool {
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

    pub(crate) fn estimate_entity_footprint(&self, uuid: uuid::Uuid) -> f32 {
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

    pub(crate) fn check_placement_clear(&self, moving_uuid: uuid::Uuid, candidate_pos: Vec3, radius: f32) -> bool {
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

    pub(crate) fn reparent_entity(&mut self, child_uuid: uuid::Uuid, new_parent: Option<uuid::Uuid>) {
        if new_parent == Some(child_uuid) {
            return;
        }
        // Prevent cycles: walk ancestors of `new_parent`
        if let Some(mut cur) = new_parent {
            for _ in 0..64 {
                if cur == child_uuid {
                    self.toast("No se puede asignar un hijo como padre de sí mismo");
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
            self.toast("Entidad anidada como hija (Ctrl+Z disponible)");
        } else {
            self.toast("Entidad movida a la raíz");
        }
    }

}
