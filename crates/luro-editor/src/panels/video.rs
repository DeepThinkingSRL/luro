//! Output settings and clean composition preview for the cinematic timeline.
use crate::*;
use luro_render::movie::{self, Framing, VideoFormat};

pub(crate) struct VideoSettings {
    format: VideoFormat,
    framing: Framing,
    resolution: u32,
    fps: u32,
    pub(crate) preview: bool,
    guides: bool,
    portrait_preview: bool,
    pub(crate) status: String,
}

impl Default for VideoSettings {
    fn default() -> Self {
        Self {
            format: VideoFormat::Horizontal,
            framing: Framing::Auto,
            resolution: 720,
            fps: 30,
            preview: false,
            guides: false,
            portrait_preview: false,
            status: String::new(),
        }
    }
}

impl LuroEditorApp {
    pub(crate) fn ui_video_output(&mut self, ui: &mut egui::Ui) {
        let v = &mut self.video;
        let mut export = false;
        let mut changed = false;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Formato de video");
                for (format, label) in [
                    (VideoFormat::Horizontal, "16:9 · YouTube"),
                    (VideoFormat::Vertical, "9:16 · TikTok / Reels"),
                    (VideoFormat::Both, "Ambos"),
                ] {
                    if ui.selectable_label(v.format == format, label).clicked() {
                        v.format = format;
                        v.portrait_preview = format != VideoFormat::Horizontal;
                        v.preview = true;
                        changed = true;
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut v.resolution, 720, "HD");
                ui.selectable_value(&mut v.resolution, 1080, "Full HD");
                ui.separator();
                for fps in [24, 30, 60] {
                    ui.selectable_value(&mut v.fps, fps, format!("{fps} fps"));
                }
            });
            if v.format != VideoFormat::Horizontal {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Cámara vertical");
                    ui.selectable_value(&mut v.framing, Framing::Auto, "Automática")
                        .on_hover_text("Ajusta la apertura por plano según los actores visibles.");
                    ui.selectable_value(&mut v.framing, Framing::Fit, "Todo el ancho")
                        .on_hover_text("Conserva los extremos del plano 16:9 y muestra más arriba y abajo.");
                    ui.selectable_value(&mut v.framing, Framing::Native, "Nativa")
                        .on_hover_text("Respeta el ángulo vertical de la cámara. Ideal para planos diseñados en 9:16.");
                });
            }
            ui.horizontal_wrapped(|ui| {
                changed |= ui.checkbox(&mut v.preview, "Ver encuadre").changed();
                if v.preview {
                    if v.format == VideoFormat::Both {
                        ui.selectable_value(&mut v.portrait_preview, false, "16:9");
                        ui.selectable_value(&mut v.portrait_preview, true, "9:16");
                    }
                    ui.checkbox(&mut v.guides, "Guías").on_hover_text(
                        "Márgenes orientativos para texto y controles de la app. No se exportan.");
                }
            });
            ui.horizontal_wrapped(|ui| {
                let sizes = v.format.sizes(v.resolution).iter()
                    .map(|(w,h)| format!("{w} × {h}")).collect::<Vec<_>>().join("  +  ");
                if self.movie_job.is_some() {
                    ui.spinner();
                    ui.label("Renderizando en segundo plano");
                } else {
                    let label = if v.format == VideoFormat::Both { "Exportar 2 MP4" } else { "Exportar MP4" };
                    export = ui.button(label).on_hover_text("Crea archivos nuevos junto a la escena con FFmpeg.").clicked();
                }
                ui.monospace(sizes);
            });
            if !v.status.is_empty() {
                ui.small(&v.status);
            }
        });
        if changed && v.preview {
            self.world.cinematic_cursor = Some(self.cinematic_time);
        }
        if export {
            let (format, framing, resolution, fps) = (v.format, v.framing, v.resolution, v.fps);
            v.status.clear();
            self.sync_terrain_document();
            let doc = self.world.to_scene_document();
            let tag = match format {
                VideoFormat::Vertical => "-vertical",
                VideoFormat::Horizontal => "-horizontal",
                VideoFormat::Both => "",
            };
            let id = uuid::Uuid::new_v4().simple().to_string();
            let path =
                PathBuf::from(&self.scene_path).with_extension(format!("{}{tag}.mp4", &id[..8]));
            self.movie_job = Some(std::thread::spawn(move || {
                let outputs = format.outputs(&path, resolution)?;
                let videos = movie::export_batch(&doc, outputs, fps, framing)?;
                Ok(videos
                    .into_iter()
                    .map(|v| format!("{} × {} · {}", v.width, v.height, v.path.display()))
                    .collect::<Vec<_>>()
                    .join("\n"))
            }));
        }
    }

    pub(crate) fn film_preview(&self) -> Option<ViewportCamera> {
        if !self.video.preview
            || self.session.play_state != EditorPlayState::Editing
            || self.world.mode != SceneMode::D3
            || !self.movie_tab
        {
            return None;
        }
        let aspect = if self.video.portrait_preview {
            9. / 16.
        } else {
            16. / 9.
        };
        movie::preview_camera(
            self.world.cinematic_track.as_ref()?,
            self.world.cinematic_cursor?,
            aspect,
            self.video.framing,
        )
        .ok()
    }

    pub(crate) fn draw_film(
        &mut self,
        ui: &mut egui::Ui,
        rs: &eframe::egui_wgpu::RenderState,
        camera: ViewportCamera,
    ) {
        let (area, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        let unit = if self.video.portrait_preview {
            egui::vec2(9., 16.)
        } else {
            egui::vec2(16., 9.)
        };
        let scale = (area.width() / unit.x).min(area.height() / unit.y);
        let rect = egui::Rect::from_center_size(area.center(), unit * scale);
        let pixels = (scale * ui.ctx().pixels_per_point())
            .round()
            .clamp(8., 120.);
        self.ensure_viewport_target(rs, (pixels * unit.x) as u32, (pixels * unit.y) as u32);
        let Some(target) = &self.viewport_target else {
            return;
        };
        self.last_stats = self.renderer.render_to_view(
            &rs.device,
            &rs.queue,
            &target.view,
            target.width,
            target.height,
            &self.world,
            &camera,
            RenderOverlayOptions {
                show_grid: false,
                show_colliders: false,
                enable_shadows: true,
                enable_bloom: true,
                enable_particles: true,
                msaa_4x: false,
                post_process: self.world.post_process,
                ..Default::default()
            },
        );
        let painter = ui.painter();
        painter.rect_filled(area, 0., egui::Color32::from_gray(10));
        painter.image(
            target.egui_id,
            rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
            egui::Color32::WHITE,
        );
        if self.video.guides {
            let (left, top, right, bottom) = if self.video.portrait_preview {
                (0.08, 0.12, 0.83, 0.78)
            } else {
                (0.05, 0.05, 0.95, 0.95)
            };
            let pos = |u: f32, v: f32| rect.min + egui::vec2(rect.width() * u, rect.height() * v);
            painter.rect_stroke(
                egui::Rect::from_min_max(pos(left, top), pos(right, bottom)),
                0.,
                egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(175)),
            );
        }
        let close = egui::Rect::from_min_size(area.min + egui::vec2(7., 7.), egui::vec2(105., 24.));
        if ui
            .put(close, egui::Button::new("Volver al visor"))
            .clicked()
        {
            self.video.preview = false;
        }
    }
}
