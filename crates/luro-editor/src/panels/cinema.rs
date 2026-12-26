//! Cinema tools: actor layer inspection, preview, worn items, foot plant baking and the
//! confirmation dialogs for edits that would remove cinema layers. All copy is localized
//! through `luro_editor::cinema_i18n`; colors come from the active egui visuals.

use crate::*;
use luro_core::cinema_refs;
use luro_editor::cinema_edit::{self, DeleteOutcome};
use luro_editor::cinema_i18n::{locale, refs_text, refusal_text, set_locale, tr, tr_fmt};

enum CinemaAction {
    Bake(String, bool),
    RemoveActor(String),
}

impl LuroEditorApp {
    fn cinema_notice(&mut self, error: bool, text: String) {
        self.toast(text.clone());
        self.cinema_ui.message = Some((error, text));
    }

    /// Reports a refused Cinema edit.
    pub(crate) fn cinema_refused(&mut self, refusal: &luro_core::cinema_refs::Refusal) {
        self.cinema_notice(true, refusal_text(refusal));
    }

    /// Deletes the selection through the shared reference rules: plain entities at once,
    /// entities with cinema layers after confirmation, dangling references never.
    pub(crate) fn delete_selection_guarded(&mut self, ids: Vec<uuid::Uuid>, confirmed: bool) {
        match cinema_edit::delete_entities(&mut self.session, &mut self.world, &ids, confirmed) {
            Ok(DeleteOutcome::Deleted(count)) => {
                self.session.select_single(None);
                if confirmed {
                    self.cinema_notice(
                        false,
                        tr_fmt("cinema.delete.done", &[("n", &count.to_string())]),
                    );
                } else {
                    self.toast(format!(
                        "Eliminada(s) {count} entidad(es) (Ctrl+Z disponible)"
                    ));
                }
            }
            Ok(DeleteOutcome::NeedsConfirmation(plan)) => {
                self.cinema_ui.pending_delete = Some((ids, plan));
            }
            Err(r) => self.cinema_refused(&r),
        }
    }

    /// Applies a buffered rename of a name that cinema uses.
    pub(crate) fn commit_cinema_rename(&mut self, id: uuid::Uuid, old: &str, new: &str) {
        match cinema_edit::rename_entity(&mut self.session, &mut self.world, id, new) {
            Ok(n) => {
                self.cinema_ui.rename = None;
                let text = tr_fmt(
                    "cinema.rename.done",
                    &[("old", old), ("new", new), ("n", &n.to_string())],
                );
                self.cinema_notice(false, text);
            }
            Err(r) => self.cinema_refused(&r),
        }
    }

    /// Live renames of names cinema does not use stay as before, except that they may not
    /// give a second entity a name cinema refers to, which would make it ambiguous. Giving
    /// the name to the only bearer (repairing a missing entity) is allowed.
    pub(crate) fn guard_live_rename(&mut self, entity: luro_core::EntityId, before: &str) {
        let Ok(edited) = self.world.ecs.get::<&Name>(entity).map(|n| n.0.clone()) else {
            return;
        };
        if edited == before || !cinema_edit::is_referenced(&self.world, &edited) {
            return;
        }
        if cinema_edit::scene_names(&self.world)
            .iter()
            .filter(|n| **n == edited)
            .count()
            > 1
        {
            if let Ok(mut n) = self.world.ecs.get::<&mut Name>(entity) {
                n.0 = before.to_string();
            }
            self.cinema_refused(&luro_core::cinema_refs::Refusal::NameTaken { name: edited });
        }
    }

    /// Confirmation dialogs shown above every panel.
    pub(crate) fn ui_cinema_dialogs(&mut self, ctx: &egui::Context) {
        let Some((ids, plan)) = self.cinema_ui.pending_delete.clone() else {
            return;
        };
        let mut decided = None;
        let width = (ctx.screen_rect().width() - 32.).clamp(220., 420.);
        egui::Window::new(tr("cinema.delete.title"))
            .collapsible(false)
            .resizable(false)
            .default_width(width)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_max_width(width);
                ui.label(tr_fmt(
                    "cinema.delete.body",
                    &[
                        ("names", &plan.names.join(", ")),
                        ("refs", &refs_text(&plan.owned)),
                    ],
                ));
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr("cinema.delete.confirm")).clicked() {
                        decided = Some(true);
                    }
                    if ui.button(tr("cinema.cancel")).clicked()
                        || ui.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        decided = Some(false);
                    }
                });
            });
        match decided {
            Some(true) => {
                self.cinema_ui.pending_delete = None;
                self.delete_selection_guarded(ids, true);
            }
            Some(false) => self.cinema_ui.pending_delete = None,
            None => {}
        }
    }

    /// Inspector of each directed actor's layers, preview, worn items and plant baking.
    pub(crate) fn ui_cinema_layers(&mut self, ui: &mut egui::Ui) {
        let mut action = None;
        ui.collapsing(tr("cinema.panel.title"), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("cinema.locale"));
                let current = locale();
                for (code, key) in [("es", "cinema.locale.es"), ("en", "cinema.locale.en")] {
                    if ui.selectable_label(current == code, tr(key)).clicked() {
                        set_locale(code);
                    }
                }
            });
            if let Some((error, text)) = &self.cinema_ui.message {
                let color = if *error {
                    ui.visuals().error_fg_color
                } else {
                    ui.visuals().text_color()
                };
                ui.colored_label(color, text);
            }
            let Some(track) = self.world.cinematic_track.as_ref() else {
                ui.label(tr("cinema.panel.no_track"));
                return;
            };
            let actors: Vec<String> = track.actors.iter().map(|a| a.target.clone()).collect();
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(tr("cinema.preview.here"))
                    .on_hover_text(tr("cinema.preview.hint"))
                    .clicked()
                {
                    self.cinematic_playing = false;
                    self.world.cinematic_cursor = Some(self.cinematic_time);
                }
                if self.world.cinematic_cursor.is_some()
                    && ui.button(tr("cinema.preview.stop")).clicked()
                {
                    self.cinematic_playing = false;
                    self.world.cinematic_cursor = None;
                }
            });
            let mut fps = self.cinema_ui.bake_fps.unwrap_or(24.);
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("cinema.bake.fps"));
                ui.add(egui::DragValue::new(&mut fps).range(1.0..=120.).speed(1.));
            });
            self.cinema_ui.bake_fps = Some(fps);
            if actors.is_empty() {
                ui.label(tr("cinema.panel.empty"));
            }
            let yes_no = |b: bool| tr(if b { "cinema.yes" } else { "cinema.no" });
            for actor in actors {
                let track = self.world.cinematic_track.as_ref();
                let l = cinema_refs::layers(track, &self.world.attachments, &actor);
                let has_footing = track.and_then(|t| t.footing_for(&actor)).is_some();
                ui.push_id(&actor, |ui| {
                    ui.separator();
                    ui.strong(&actor);
                    let n = |v: usize| v.to_string();
                    ui.label(tr_fmt(
                        "cinema.layers.summary",
                        &[
                            ("poses", &n(l.poses)),
                            ("reach", &n(l.reach)),
                            ("gaze", &n(l.gaze)),
                            ("face", &n(l.face)),
                            ("visemes", &n(l.visemes)),
                            ("motions", &n(l.motions)),
                            ("plants", &n(l.plants)),
                        ],
                    ));
                    ui.label(tr_fmt(
                        "cinema.layers.extra",
                        &[
                            ("secondary", &yes_no(l.secondary)),
                            ("strands", &n(l.strands)),
                            ("facial", &yes_no(l.facial)),
                            ("terrain", &yes_no(l.terrain)),
                        ],
                    ));
                    ui.horizontal_wrapped(|ui| {
                        if !has_footing {
                            if ui
                                .button(tr("cinema.bake.button"))
                                .on_hover_text(tr("cinema.bake.hint"))
                                .clicked()
                            {
                                action = Some(CinemaAction::Bake(actor.clone(), false));
                            }
                        } else if self.cinema_ui.pending_bake_replace.as_deref()
                            == Some(actor.as_str())
                        {
                            let text = tr_fmt(
                                "cinema.bake.replace_confirm",
                                &[("n", &n(l.plants)), ("actor", &actor)],
                            );
                            if ui.button(text).clicked() {
                                action = Some(CinemaAction::Bake(actor.clone(), true));
                            }
                            if ui.button(tr("cinema.cancel")).clicked() {
                                self.cinema_ui.pending_bake_replace = None;
                            }
                        } else if ui
                            .button(tr("cinema.bake.replace"))
                            .on_hover_text(tr("cinema.bake.hint"))
                            .clicked()
                        {
                            self.cinema_ui.pending_bake_replace = Some(actor.clone());
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if self.cinema_ui.pending_actor_remove.as_deref() == Some(actor.as_str()) {
                            let count = cinema_refs::references(
                                self.world.cinematic_track.as_ref(),
                                &[],
                                &actor,
                            )
                            .iter()
                            .filter(|r| r.owner == actor)
                            .count();
                            let text = tr_fmt(
                                "cinema.actor.remove_confirm",
                                &[("actor", &actor), ("n", &n(count))],
                            );
                            if ui.button(text).clicked() {
                                action = Some(CinemaAction::RemoveActor(actor.clone()));
                            }
                            if ui.button(tr("cinema.cancel")).clicked() {
                                self.cinema_ui.pending_actor_remove = None;
                            }
                        } else if ui.button(tr("cinema.actor.remove")).clicked() {
                            self.cinema_ui.pending_actor_remove = Some(actor.clone());
                        }
                    });
                });
            }
            ui.separator();
            ui.strong(tr("cinema.attachments.title"));
            if self.world.attachments.is_empty() {
                ui.label(tr("cinema.attachments.empty"));
            }
            let names = cinema_edit::scene_names(&self.world);
            for a in &self.world.attachments {
                ui.label(tr_fmt(
                    "cinema.attachment.row",
                    &[("item", &a.entity), ("actor", &a.actor), ("bone", &a.bone)],
                ));
                for missing in [&a.entity, &a.actor]
                    .into_iter()
                    .filter(|n| !names.contains(n))
                {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        tr_fmt("cinema.attachment.missing", &[("name", missing)]),
                    );
                }
            }
        });
        match action {
            Some(CinemaAction::Bake(actor, replace)) => {
                self.cinema_ui.pending_bake_replace = None;
                let fps = self.cinema_ui.bake_fps.unwrap_or(24.);
                match cinema_edit::bake_auto_plants(
                    &mut self.session,
                    &mut self.world,
                    &actor,
                    fps,
                    replace,
                ) {
                    Ok(n) => self.cinema_notice(
                        false,
                        tr_fmt(
                            "cinema.bake.done",
                            &[("n", &n.to_string()), ("actor", &actor)],
                        ),
                    ),
                    Err(e) => {
                        self.cinema_notice(true, tr_fmt("cinema.bake.failed", &[("error", &e)]))
                    }
                }
            }
            Some(CinemaAction::RemoveActor(actor)) => {
                self.cinema_ui.pending_actor_remove = None;
                let removed = cinema_edit::remove_actor(&mut self.session, &mut self.world, &actor);
                self.cinema_notice(
                    false,
                    tr_fmt(
                        "cinema.actor.removed",
                        &[("actor", &actor), ("refs", &refs_text(&removed))],
                    ),
                );
            }
            None => {}
        }
    }
}
