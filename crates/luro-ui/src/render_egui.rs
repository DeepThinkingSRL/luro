//! `egui` renderer bridge for `luro-ui` widgets (Rich Text + tooltips, Energy Curve chart,
//! Turn/Reaction clock, Dialogue Box, Modals, and declarative `UiScreenDocument` screens).

use crate::dialogue::StorySequenceRunner;
use crate::i18n::I18nCatalog;
use crate::richtext::{parse_rich_text, RichSpan};
use crate::router::{ModalSpec, ScreenNode, UiScreenDocument};
use crate::theme::{rgba8_to_egui, AccessibilitySettings, GameUiTheme};
use crate::virtual_list::TurnClockState;

/// Actions emitted back to the game runtime when the player interacts with rendered `luro-ui` widgets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiActionEvent {
    NavigateBack,
    ButtonClicked(String),
    ModalConfirmed(String),
    ModalDismissed,
    DialogueAdvanced,
    DialogueChoiceSelected(usize),
}

/// Renders parsed `RichSpan`s inline with bold/italic/color, icon badges, and localized keyword hover tooltips.
pub fn render_rich_text(
    ui: &mut egui::Ui,
    markup: &str,
    i18n: &I18nCatalog,
    theme: &GameUiTheme,
    a11y: &AccessibilitySettings,
    base_size: f32,
) {
    let spans = parse_rich_text(markup);
    let scale = a11y.clamped_text_scale();
    let font_sz = base_size * scale;
    let default_col = rgba8_to_egui(theme.text_primary, a11y.colorblind_mode);
    let accent_col = rgba8_to_egui(theme.accent_primary, a11y.colorblind_mode);
    let icon_col = rgba8_to_egui(theme.accent_secondary, a11y.colorblind_mode);

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for span in spans {
            match span {
                RichSpan::Text {
                    text,
                    bold,
                    italic,
                    color,
                } => {
                    let col = color
                        .map(|c| rgba8_to_egui(c, a11y.colorblind_mode))
                        .unwrap_or(default_col);
                    let mut rt = egui::RichText::new(text).size(font_sz).color(col);
                    if bold {
                        rt = rt.strong();
                    }
                    if italic {
                        rt = rt.italics();
                    }
                    ui.label(rt);
                }
                RichSpan::Icon(ic) => {
                    ui.label(
                        egui::RichText::new(ic.badge_text())
                            .strong()
                            .size(font_sz * 0.92)
                            .color(icon_col),
                    );
                }
                RichSpan::KeywordRef {
                    name_key,
                    tooltip_key,
                    ..
                } => {
                    let lbl = i18n.t(&name_key);
                    let tip = i18n.t(&tooltip_key);
                    let resp = ui.label(
                        egui::RichText::new(lbl)
                            .strong()
                            .underline()
                            .size(font_sz)
                            .color(accent_col),
                    );
                    resp.on_hover_text(tip);
                }
            }
        }
    });
}

/// Renders an interactive 11-bucket (`0..10+`) Energy Curve bar chart for Deck Builders.
pub fn render_energy_curve_chart(
    ui: &mut egui::Ui,
    curve: &[u32; 11],
    theme: &GameUiTheme,
    a11y: &AccessibilitySettings,
    height: f32,
) {
    let max_val = curve.iter().copied().max().unwrap_or(1).max(1) as f32;
    let bar_col = rgba8_to_egui(theme.accent_primary, a11y.colorblind_mode);
    let bg_col = rgba8_to_egui(theme.bg_panel, a11y.colorblind_mode);
    let txt_col = rgba8_to_egui(theme.text_primary, a11y.colorblind_mode);

    let avail_w = ui.available_width().max(220.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(avail_w, height), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, theme.corner_radius as f32, bg_col);

    let pad = 8.0;
    let slot_w = (rect.width() - pad * 2.0) / 11.0;
    let max_bar_h = (rect.height() - 34.0).max(12.0);
    let base_y = rect.max.y - 18.0;

    for (i, &count) in curve.iter().enumerate() {
        let ratio = count as f32 / max_val;
        let bh = (ratio * max_bar_h).max(if count > 0 { 4.0 } else { 1.0 });
        let x0 = rect.min.x + pad + (i as f32) * slot_w + 2.0;
        let bw = (slot_w - 4.0).max(6.0);
        let bar_rect = egui::Rect::from_min_max(egui::pos2(x0, base_y - bh), egui::pos2(x0 + bw, base_y));
        p.rect_filled(bar_rect, 3.0, bar_col);
        if count > 0 {
            p.text(
                egui::pos2(bar_rect.center().x, bar_rect.min.y - 7.0),
                egui::Align2::CENTER_CENTER,
                count.to_string(),
                egui::FontId::proportional(10.0 * a11y.clamped_text_scale()),
                txt_col,
            );
        }
        let lbl = if i == 10 { "10+".into() } else { i.to_string() };
        p.text(
            egui::pos2(bar_rect.center().x, base_y + 9.0),
            egui::Align2::CENTER_CENTER,
            lbl,
            egui::FontId::proportional(9.5 * a11y.clamped_text_scale()),
            txt_col,
        );
    }
}

/// Renders a visual Turn / Tactical Reaction countdown clock bar.
pub fn render_turn_clock(
    ui: &mut egui::Ui,
    clock: &TurnClockState,
    theme: &GameUiTheme,
    a11y: &AccessibilitySettings,
) {
    let fill = if clock.is_urgent() {
        rgba8_to_egui(theme.danger, a11y.colorblind_mode)
    } else if clock.is_reaction_window {
        rgba8_to_egui(theme.accent_secondary, a11y.colorblind_mode)
    } else {
        rgba8_to_egui(theme.accent_primary, a11y.colorblind_mode)
    };
    let bg = rgba8_to_egui(theme.bg_panel, a11y.colorblind_mode);
    let txt = rgba8_to_egui(theme.text_primary, a11y.colorblind_mode);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(220.0), 22.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 5.0, bg);
    let inner = rect.shrink(2.0);
    let fill_rect = egui::Rect::from_min_size(inner.min, egui::vec2(inner.width() * clock.ratio(), inner.height()));
    p.rect_filled(fill_rect, 4.0, fill);
    let label = if clock.is_reaction_window {
        format!("REACCIÓN {:.0}s", clock.remaining_seconds.ceil())
    } else {
        format!("TURNO {:.0}s", clock.remaining_seconds.ceil())
    };
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(11.0 * a11y.clamped_text_scale()),
        txt,
    );
}

/// Renders a campaign dialogue box with speaker nameplate, typewriter subtitles, and choices.
pub fn render_story_dialogue(
    ui: &mut egui::Ui,
    runner: &StorySequenceRunner,
    i18n: &I18nCatalog,
    theme: &GameUiTheme,
    a11y: &AccessibilitySettings,
) -> Option<UiActionEvent> {
    let node = runner.current_node()?;
    let mut action = None;
    let frame = egui::Frame::none()
        .fill(rgba8_to_egui(theme.bg_panel, a11y.colorblind_mode))
        .stroke(egui::Stroke::new(1.5_f32, rgba8_to_egui(theme.border_ornament, a11y.colorblind_mode)))
        .rounding(theme.corner_radius as f32)
        .inner_margin(egui::Margin::same(12.0));

    frame.show(ui, |ui| {
        let speaker = i18n.t(&node.speaker_name_key);
        ui.strong(
            egui::RichText::new(format!("{speaker}  [{}]", node.speaker_faction))
                .size(14.0 * a11y.clamped_text_scale())
                .color(rgba8_to_egui(theme.accent_primary, a11y.colorblind_mode)),
        );
        ui.add_space(4.0);
        let full = i18n.t(&node.text_key);
        let visible = runner.visible_text(full, a11y.reduced_motion);
        render_rich_text(ui, visible, i18n, theme, a11y, 13.0);
        ui.add_space(8.0);
        if !node.choices.is_empty() && runner.is_line_fully_revealed(full, a11y.reduced_motion) {
            for (idx, ch) in node.choices.iter().enumerate() {
                if ui.button(i18n.t(&ch.label_key)).clicked() {
                    action = Some(UiActionEvent::DialogueChoiceSelected(idx));
                }
            }
        } else if ui.button("Continuar >").clicked() {
            action = Some(UiActionEvent::DialogueAdvanced);
        }
    });
    action
}

/// Renders a declarative `UiScreenDocument` into `egui` and collects triggered `UiActionEvent`s.
pub fn render_screen_document(
    ui: &mut egui::Ui,
    doc: &UiScreenDocument,
    i18n: &I18nCatalog,
    theme: &GameUiTheme,
    a11y: &AccessibilitySettings,
) -> Vec<UiActionEvent> {
    let mut events = Vec::new();
    for node in &doc.nodes {
        render_node(ui, node, i18n, theme, a11y, &mut events);
    }
    events
}

fn render_node(
    ui: &mut egui::Ui,
    node: &ScreenNode,
    i18n: &I18nCatalog,
    theme: &GameUiTheme,
    a11y: &AccessibilitySettings,
    events: &mut Vec<UiActionEvent>,
) {
    let scale = a11y.clamped_text_scale();
    match node {
        ScreenNode::Header {
            title_key,
            subtitle_key,
            show_back_button,
        } => {
            ui.horizontal(|ui| {
                if *show_back_button && ui.button("< Volver").clicked() {
                    events.push(UiActionEvent::NavigateBack);
                }
                ui.strong(
                    egui::RichText::new(i18n.t(title_key))
                        .size(20.0 * scale)
                        .color(rgba8_to_egui(theme.accent_primary, a11y.colorblind_mode)),
                );
            });
            if let Some(sub) = subtitle_key {
                ui.label(
                    egui::RichText::new(i18n.t(sub))
                        .size(12.0 * scale)
                        .color(rgba8_to_egui(theme.text_muted, a11y.colorblind_mode)),
                );
            }
            ui.separator();
        }
        ScreenNode::RichParagraph { text_key } => {
            render_rich_text(ui, i18n.t(text_key), i18n, theme, a11y, 13.0);
        }
        ScreenNode::ActionButton {
            label_key,
            action_id,
            primary,
        } => {
            let fill = if *primary {
                rgba8_to_egui(theme.accent_primary, a11y.colorblind_mode)
            } else {
                rgba8_to_egui(theme.bg_card, a11y.colorblind_mode)
            };
            let btn = egui::Button::new(egui::RichText::new(i18n.t(label_key)).size(13.0 * scale)).fill(fill);
            if ui.add(btn).clicked() {
                events.push(UiActionEvent::ButtonClicked(action_id.clone()));
            }
        }
        ScreenNode::HorizontalRow { children } => {
            ui.horizontal_wrapped(|ui| {
                for ch in children {
                    render_node(ui, ch, i18n, theme, a11y, events);
                }
            });
        }
        ScreenNode::ProgressTrack {
            label_key,
            value,
            max_value,
        } => {
            let ratio = (*value / max_value.max(1.0)).clamp(0.0, 1.0);
            ui.add(
                egui::ProgressBar::new(ratio)
                    .text(format!("{} {:.0}/{:.0}", i18n.t(label_key), value, max_value)),
            );
        }
        ScreenNode::CardGridSlot { .. }
        | ScreenNode::EnergyCurveSlot { .. }
        | ScreenNode::TurnClockSlot { .. }
        | ScreenNode::DialogueSlot { .. } => {}
    }
}

/// Renders the topmost `ModalSpec` dialog if any modal is active on `ScreenRouter`.
pub fn render_modal_overlay(
    ctx: &egui::Context,
    modal: &ModalSpec,
    i18n: &I18nCatalog,
    theme: &GameUiTheme,
    a11y: &AccessibilitySettings,
) -> Option<UiActionEvent> {
    let mut action = None;
    let title = match modal {
        ModalSpec::Confirm { title_key, .. } => i18n.t(title_key).to_string(),
        ModalSpec::CardInspector { title_key, .. } => i18n.t(title_key).to_string(),
        ModalSpec::ActionHistory { .. } => "Historial de Acciones".into(),
        ModalSpec::ZoneViewer { title_key, .. } => i18n.t(title_key).to_string(),
        ModalSpec::PauseMenu => "Pausa".into(),
        ModalSpec::Reconnecting { .. } => "Reconectando...".into(),
        ModalSpec::Custom { title_key, .. } => i18n.t(title_key).to_string(),
    };

    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| match modal {
            ModalSpec::Confirm {
                body_key,
                confirm_action,
                ..
            } => {
                render_rich_text(ui, i18n.t(body_key), i18n, theme, a11y, 13.0);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Confirmar").clicked() {
                        action = Some(UiActionEvent::ModalConfirmed(confirm_action.clone()));
                    }
                    if ui.button("Cancelar").clicked() {
                        action = Some(UiActionEvent::ModalDismissed);
                    }
                });
            }
            ModalSpec::CardInspector {
                rich_description_key,
                ..
            } => {
                render_rich_text(ui, i18n.t(rich_description_key), i18n, theme, a11y, 13.5);
                if ui.button("Cerrar").clicked() {
                    action = Some(UiActionEvent::ModalDismissed);
                }
            }
            ModalSpec::Reconnecting {
                attempt,
                seconds_remaining,
            } => {
                ui.label(format!(
                    "Intento #{attempt} — Tiempo restante: {seconds_remaining}s"
                ));
            }
            _ => {
                if ui.button("Cerrar").clicked() {
                    action = Some(UiActionEvent::ModalDismissed);
                }
            }
        });
    action
}
