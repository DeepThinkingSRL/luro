use crate::*;
use egui::{pos2, vec2, Align2, Color32, FontId, Rect};
use luro_core::score::*;

#[derive(Copy, Clone)]
enum Clip {
    Line(usize),
    Bed(usize),
    Fx(usize),
    Camera(usize),
    Pose(usize, usize),
}

fn shift<T>(keys: &[T], i: usize, delta: f32, span: f32, time: impl Fn(&T) -> f32) -> f32 {
    let previous = if i > 0 {
        time(&keys[i - 1]) + 0.001
    } else {
        0.
    };
    let next = keys.get(i + 1).map_or(span, |k| time(k) - 0.001);
    if previous > next {
        return time(&keys[i]);
    }
    (time(&keys[i]) + delta).clamp(previous, next)
}

fn timeline(ui: &mut egui::Ui, track: &mut CinematicTrack, now: f32) -> Option<f32> {
    let span = track.duration().max(0.1);
    let mut seek = None;
    let mut movement = None;
    let mut rows = vec![("Cámara".to_owned(), vec![])];
    for (idx, key) in track.keyframes.iter().enumerate() {
        let to = track.keyframes.get(idx + 1).map_or(span, |v| v.time);
        rows[0].1.push((
            key.time,
            to,
            format!("{:.0}°", key.fov_degrees),
            Clip::Camera(idx),
        ));
    }
    for (actor_idx, a) in track.actors.iter().enumerate() {
        rows.push((
            a.target.clone(),
            a.keys
                .iter()
                .enumerate()
                .map(|(i, k)| {
                    (
                        k.time,
                        a.keys.get(i + 1).map_or(span, |v| v.time),
                        k.clip.clone(),
                        Clip::Pose(actor_idx, i),
                    )
                })
                .collect(),
        ));
    }
    let fx = rows.len();
    for title in ["Efectos", "Narrador", "Diálogo", "Música", "Ambiente"] {
        rows.push((title.to_owned(), vec![]));
    }
    for (i, e) in track.effects.iter().enumerate() {
        rows[fx].1.push((
            e.time,
            e.time + e.duration,
            format!("{:?}", e.kind),
            Clip::Fx(i),
        ));
    }
    for (i, l) in track.score.lines.iter().enumerate() {
        let length = track
            .takes
            .get(i)
            .filter(|v| v.key == track.score.key(l))
            .map_or(1., |v| v.duration);
        rows[fx + if l.speaker == "Narrator" { 1 } else { 2 }]
            .1
            .push((l.time, l.time + length, l.text.clone(), Clip::Line(i)));
    }
    for (i, b) in track.score.beds.iter().enumerate() {
        rows[fx + if b.kind.music() { 3 } else { 4 }].1.push((
            b.time,
            b.time + b.duration,
            format!("{:?}", b.kind),
            Clip::Bed(i),
        ));
    }
    let row = 23.;
    let (rect, response) = ui.allocate_exact_size(
        vec2(
            ui.available_width().max(170.),
            row * (rows.len() + 1) as f32,
        ),
        egui::Sense::click(),
    );
    let painter = ui.painter_at(rect);
    let x = rect.left() + 92.;
    let width = rect.right() - x;
    let px = width / span;
    painter.rect_filled(rect, 4., Color32::from_rgb(17, 21, 30));
    let ticks = (width / 74.).floor().clamp(1., 16.) as usize;
    for i in 0..ticks {
        let t = span * i as f32 / ticks as f32;
        let left = x + t * px;
        painter.text(
            pos2(left + 3., rect.top() + 4.),
            Align2::LEFT_TOP,
            format!("{t:.1}s"),
            FontId::monospace(10.),
            Color32::LIGHT_GRAY,
        );
        painter.vline(left, rect.y_range(), (1., Color32::from_gray(53)));
    }
    let colors = [
        [64, 104, 168],
        [103, 79, 166],
        [174, 88, 43],
        [41, 119, 122],
        [39, 125, 92],
        [135, 73, 135],
        [55, 99, 120],
    ];
    for (i, (title, items)) in rows.iter().enumerate() {
        let top = rect.top() + row * (i + 1) as f32;
        let [r, g, b] = colors[if i == 0 {
            0
        } else if i < fx {
            1
        } else {
            i - fx + 2
        }];
        painter.text(
            pos2(rect.left() + 6., top + 10.),
            Align2::LEFT_CENTER,
            title.chars().take(12).collect::<String>(),
            FontId::proportional(11.),
            Color32::from_gray(215),
        );
        for (j, (begin, end, label, kind)) in items.iter().enumerate() {
            let left = x + begin * px;
            let bounds = Rect::from_min_max(
                pos2(left, top),
                pos2(
                    (x + end * px - 1.).max(left + 3.).min(rect.right() + 3.),
                    top + 19.,
                ),
            );
            painter.rect_filled(bounds, 3., Color32::from_rgb(r, g, b));
            painter
                .with_clip_rect(bounds.intersect(painter.clip_rect()))
                .text(
                    bounds.left_center() + vec2(5., 0.),
                    Align2::LEFT_CENTER,
                    label,
                    FontId::proportional(11.),
                    Color32::WHITE,
                );
            {
                let resp = ui
                    .interact(
                        bounds,
                        ui.id().with(("cue", i, j)),
                        egui::Sense::click_and_drag(),
                    )
                    .on_hover_text(format!("{label} · {begin:.2}s"));
                if resp.dragged() {
                    movement = Some((*kind, resp.drag_delta().x / px));
                }
                if resp.clicked() {
                    seek = Some(*begin);
                }
            }
        }
    }
    if let Some((id, dt)) = movement {
        let new = match id {
            Clip::Fx(i) => {
                let fx = &mut track.effects[i];
                fx.time = (fx.time + dt).clamp(0., span - 0.001);
                fx.time
            }
            Clip::Line(i) => {
                let l = &mut track.score.lines[i];
                l.time = (l.time + dt).clamp(0., span - 0.001);
                l.time
            }
            Clip::Bed(i) => {
                let b = &mut track.score.beds[i];
                b.time = (b.time + dt).clamp(0., (span - b.duration).max(0.));
                b.time
            }
            Clip::Camera(i) => {
                let before = track.keyframes[i].time;
                let time = if i == 0 || i + 1 == track.keyframes.len() {
                    before
                } else {
                    shift(&track.keyframes, i, dt, span, |k| k.time)
                };
                track.keyframes[i].time = time;
                for cut in &mut track.cuts {
                    if *cut == before {
                        *cut = time;
                    }
                }
                time
            }
            Clip::Pose(actor, i) => {
                let keys = &mut track.actors[actor].keys;
                let time = shift(keys, i, dt, span, |k| k.time);
                keys[i].time = time;
                time
            }
        };
        seek = Some(new);
    }
    if response.clicked() {
        if let Some(p) = response.interact_pointer_pos() {
            seek = Some(((p.x - x) / px).clamp(0., span));
        }
    }
    painter.vline(
        x + now * px,
        rect.y_range(),
        (2., Color32::from_rgb(254, 209, 97)),
    );
    seek
}

fn choose<T: Copy + PartialEq + std::fmt::Debug>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut T,
    choices: &[T],
) {
    ui.label(label);
    egui::ComboBox::from_id_salt(label)
        .width(90.)
        .selected_text(format!("{value:?}"))
        .show_ui(ui, |ui| {
            for item in choices {
                ui.selectable_value(value, *item, format!("{item:?}"));
            }
        });
}
fn knob(ui: &mut egui::Ui, label: &str, v: &mut f32, min: f32, max: f32) {
    ui.add(
        egui::DragValue::new(v)
            .prefix(format!("{label} "))
            .range(min..=max)
            .speed(0.01),
    );
}

impl LuroEditorApp {
    pub(crate) fn ui_soundtrack(&mut self, ui: &mut egui::Ui) {
        let Some(track) = &mut self.world.cinematic_track else {
            return;
        };
        let duration = track.duration();
        if duration < 0.1 {
            return;
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Montaje");
            ui.weak("Haz clic para buscar · Arrastra los bloques para ajustar su inicio");
        });
        if let Some(t) = timeline(ui, track, self.cinematic_time) {
            self.cinematic_playing = false;
            self.audio.stop_movie();
            self.cinematic_time = t;
            self.world.cinematic_cursor = Some(t);
            if let Some(sample) = track.sample(t) {
                self.camera.position = Vec3::from_array(sample.camera_pos);
                self.camera.target = Vec3::from_array(sample.camera_target);
                self.camera.fov_degrees = sample.fov_degrees;
            }
        }
        let s = &mut track.score;
        let now = self.cinematic_time.clamp(0., duration - 0.05);
        let actors: Vec<_> = std::iter::once("Narrator".to_string())
            .chain(track.actors.iter().map(|a| a.target.clone()))
            .collect();
        ui.collapsing("Voces y doblaje", |ui| {
            ui.horizontal_wrapped(|ui| {
                choose(ui, "Guion", &mut s.source, Language::ALL);
                choose(ui, "Audio", &mut s.language, Language::ALL);
                if ui.button("+ Narración").clicked() {
                    s.lines.push(Speech {
                        time: now,
                        ..Default::default()
                    });
                }
                if ui
                    .add_enabled(actors.len() > 1, egui::Button::new("+ Diálogo"))
                    .clicked()
                {
                    s.lines.push(Speech {
                        speaker: actors[1].clone(),
                        time: now,
                        ..Default::default()
                    });
                }
            });
            ui.horizontal_wrapped(|ui| {
                for a in &actors {
                    let voice = s.cast.entry(a.clone()).or_insert(Voice::Sol);
                    choose(ui, a, voice, Voice::ALL);
                }
            });
            let mut remove = None;
            for (idx, line) in s.lines.iter_mut().enumerate() {
                ui.push_id(("speech", idx), |ui| {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        egui::ComboBox::from_id_salt("speaker")
                            .selected_text(&line.speaker)
                            .show_ui(ui, |ui| {
                                for a in &actors {
                                    ui.selectable_value(&mut line.speaker, a.clone(), a);
                                }
                            });
                        knob(ui, "Inicio", &mut line.time, 0., duration - 0.001);
                        choose(ui, "Tono", &mut line.delivery, Delivery::ALL);
                        if ui.small_button("Quitar").clicked() {
                            remove = Some(idx);
                        }
                    });
                    ui.add(
                        egui::TextEdit::singleline(&mut line.text)
                            .desired_width(f32::INFINITY)
                            .hint_text("Escribe la frase"),
                    );
                    if s.source != s.language {
                        ui.add(
                            egui::TextEdit::singleline(&mut line.translation)
                                .desired_width(f32::INFINITY)
                                .hint_text(
                                    "Traducción opcional · deja vacío para traducir en local",
                                ),
                        );
                    }
                    ui.horizontal_wrapped(|ui| {
                        knob(ui, "Vel.", &mut line.speed, 0.6, 1.6);
                        knob(ui, "Vol.", &mut line.gain, 0., 2.);
                        if line.speaker != "Narrator" {
                            knob(ui, "Gestos", &mut line.gesture, 0., 2.);
                            knob(ui, "Mirada", &mut line.gaze, -1., 1.);
                        }
                    });
                    if let Some(t) = track.takes.get(idx) {
                        ui.weak(format!("Última toma · {:.2} s · {}", t.duration, t.text));
                    }
                });
            }
            if let Some(i) = remove {
                s.lines.remove(i);
                if i < track.takes.len() {
                    track.takes.remove(i);
                }
            }
        });
        ui.collapsing("Música, ambiente y mezcla", |ui| {
            ui.horizontal_wrapped(|ui| {
                for (label, kind) in [
                    ("+ Música", BedKind::Adaptive),
                    ("+ Ambiente", BedKind::Nature),
                ] {
                    if ui.button(label).clicked() {
                        s.beds.push(Bed {
                            kind,
                            time: now,
                            duration: duration - now,
                            fade: 0.6,
                            gain: 1.,
                        });
                    }
                }
                choose(ui, "Tema", &mut s.theme, Theme::ALL);
                choose(ui, "Espacio", &mut s.room, Room::ALL);
                ui.checkbox(&mut s.footsteps, "Pasos");
                if s.footsteps {
                    choose(ui, "Suelo", &mut s.surface, Surface::ALL);
                }
            });
            let mut remove = None;
            for (i, b) in s.beds.iter_mut().enumerate() {
                ui.push_id(("bed", i), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        choose(ui, "Pista", &mut b.kind, BedKind::ALL);
                        knob(ui, "Inicio", &mut b.time, 0., duration - 0.01);
                        knob(
                            ui,
                            "Dur.",
                            &mut b.duration,
                            0.01,
                            (duration - b.time).max(0.01),
                        );
                        knob(ui, "Fundido", &mut b.fade, 0., 30.);
                        knob(ui, "Vol.", &mut b.gain, 0., 2.);
                        if ui.small_button("Quitar").clicked() {
                            remove = Some(i);
                        }
                    })
                });
            }
            if let Some(i) = remove {
                s.beds.remove(i);
            }
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                for (name, v) in [
                    ("Música", &mut s.music),
                    ("Ambiente", &mut s.ambience),
                    ("Narrador", &mut s.narration),
                    ("Voces", &mut s.dialogue),
                    ("FX", &mut s.effects),
                ] {
                    knob(ui, name, v, 0., 2.);
                }
                knob(ui, "Música durante voz", &mut s.duck, 0., 1.);
            });
        });
        ui.horizontal_wrapped(|ui| {
            if self.voice_job.is_some() {
                ui.spinner();
                ui.label("Procesando en local");
            } else if ui.button("Generar voces y sincronizar").clicked() {
                let mut work = track.clone();
                self.cinematic_playing = false;
                self.audio.stop_movie();
                self.voice_job = Some(std::thread::spawn(move || {
                    luro_render::speech::generate(&mut work)?;
                    Ok(work)
                }));
            }
            if let Err(e) = track.check_takes() {
                ui.colored_label(Color32::from_rgb(255, 194, 112), e);
            } else if !track.score.lines.is_empty() {
                ui.label("Voces listas");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retiming_does_not_cross_neighbors() {
        let keys = [0., 1., 2.];
        assert!((shift(&keys, 1, 4., 2., |v| *v) - 1.999).abs() < 0.0001);
        assert!((shift(&keys, 1, -4., 2., |v| *v) - 0.001).abs() < 0.0001);
    }
    #[test]
    fn draw_and_seek_in_timeline() {
        use egui::{Context, Event, Modifiers, PointerButton, RawInput};
        let mut track = CinematicTrack::preset_boss_reveal();
        let ctx = Context::default();
        let mut seek = None;
        let click = pos2(450., 18.);
        for events in [
            vec![],
            vec![
                Event::PointerMoved(click),
                Event::PointerButton {
                    pos: click,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
            vec![Event::PointerButton {
                pos: click,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        ] {
            let mut input = RawInput::default();
            input.screen_rect = Some(Rect::from_min_size(pos2(0., 0.), vec2(900., 350.)));
            input.events = events;
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    seek = timeline(ui, &mut track, 0.).or(seek);
                });
            });
            assert!(!output.shapes.is_empty());
        }
        assert!(seek.is_some_and(|s| s > 0.3 * track.duration() && s < 0.6 * track.duration()));
    }
}
