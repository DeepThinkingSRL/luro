//! Sprint v5.7 — `Rules & Cards Studio` dockable panel for `luro-editor`.
//!
//! Generic, reusable CCG / Turn-Based Strategy authoring workbench powered by `luro-rules` and `luro-ui`:
//! 1. Visual Card & Rules Catalog Editor with live rendered card preview & energy curve chart
//! 2. 1-click Parallel Balance Simulator (`BalanceSimulator`) with color-coded matchup winrate matrix & alerts
//! 3. Step-by-step deterministic Replay Viewer (`RuleEngine::replay_from_scratch`)

use eframe::egui;
use luro_rules::{
    BalanceSimulator, BotDifficulty, CardCatalog, CardDefinition, CardType, DeckList,
    DeterministicRng, EffectSpec, GameFormat, Keyword, MatchReplay, MatchStatus, Rarity,
    ReactionTrigger, RuleBot, RuleCommand, RuleCommandEnvelope, RuleEngine, RuleOp, RulesetConfig,
    SovereignDefinition, TargetFilter, TriggerKind, UsageScope,
};
use luro_ui::{
    render_energy_curve_chart, render_rich_text, rgba8_to_egui, AccessibilitySettings, GameUiTheme,
    I18nCatalog,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StudioSubTab {
    Catalog,
    BalanceSim,
    ReplayViewer,
}

pub struct RulesStudioState {
    sub_tab: StudioSubTab,
    pub catalog_path: String,
    pub catalog: CardCatalog,
    pub ruleset: RulesetConfig,
    selected_card_id: Option<String>,
    search_filter: String,
    status_msg: String,

    // Balance Simulator state
    sim_difficulty: BotDifficulty,
    sim_matches_per_pair: usize,
    sim_seed: u64,
    last_matrix: Option<luro_rules::MatchupMatrix>,

    // Replay Viewer state
    pub replay_path: String,
    active_replay: Option<MatchReplay>,
    replay_step: usize,
    replay_verified: Option<bool>,
    replay_snapshot: Option<luro_rules::MatchState>,

    // UI helpers
    theme: GameUiTheme,
    accessibility: AccessibilitySettings,
    i18n: I18nCatalog,
}

impl Default for RulesStudioState {
    fn default() -> Self {
        let catalog = starter_demo_catalog();
        let selected_card_id = catalog.cards.keys().next().cloned();
        Self {
            sub_tab: StudioSubTab::Catalog,
            catalog_path: "rules/catalog.json".into(),
            catalog,
            ruleset: RulesetConfig::default(),
            selected_card_id,
            search_filter: String::new(),
            status_msg: "Set demo cargado (2 facciones). Edita cartas, valida o simula balance.".into(),
            sim_difficulty: BotDifficulty::Normal,
            sim_matches_per_pair: 20,
            sim_seed: 2026,
            last_matrix: None,
            replay_path: "replays/latest_match.json".into(),
            active_replay: None,
            replay_step: 0,
            replay_verified: None,
            replay_snapshot: None,
            theme: GameUiTheme::dark_fantasy_obsidian(),
            accessibility: AccessibilitySettings::default(),
            i18n: I18nCatalog::with_default_ccg_keywords(),
        }
    }
}

impl RulesStudioState {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Rules & Cards Studio");
            ui.separator();
            ui.selectable_value(&mut self.sub_tab, StudioSubTab::Catalog, "Catálogo de Cartas");
            ui.selectable_value(&mut self.sub_tab, StudioSubTab::BalanceSim, "Simulador de Balance");
            ui.selectable_value(&mut self.sub_tab, StudioSubTab::ReplayViewer, "Visor de Replays");
            ui.separator();
            ui.label(
                egui::RichText::new(format!(
                    "v{} | {} cartas | {} soberanos",
                    self.catalog.catalog_version,
                    self.catalog.cards.len(),
                    self.catalog.sovereigns.len()
                ))
                .small()
                .color(egui::Color32::from_rgb(160, 185, 215)),
            );
        });

        if !self.status_msg.is_empty() {
            ui.label(
                egui::RichText::new(&self.status_msg)
                    .small()
                    .color(egui::Color32::from_rgb(125, 211, 252)),
            );
        }
        ui.separator();

        match self.sub_tab {
            StudioSubTab::Catalog => self.ui_catalog_tab(ui),
            StudioSubTab::BalanceSim => self.ui_balance_tab(ui),
            StudioSubTab::ReplayViewer => self.ui_replay_tab(ui),
        }
    }

    fn ui_catalog_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Archivo:");
            ui.add(egui::TextEdit::singleline(&mut self.catalog_path).desired_width(220.0));
            if ui.button("Cargar").clicked() {
                self.load_catalog_from_disk();
            }
            if ui.button("Guardar").clicked() {
                self.save_catalog_to_disk();
            }
            if ui.button("Validar").clicked() {
                match self.catalog.validate() {
                    Ok(()) => self.status_msg = "Catálogo válido: 0 errores estructurales.".into(),
                    Err(e) => self.status_msg = format!("Error de catálogo: {e}"),
                }
            }
            if ui.button("+ Nueva Carta").clicked() {
                let idx = self.catalog.cards.len() + 1;
                let id = format!("custom_card_{idx:03}");
                self.catalog.register_card(CardDefinition::creature(
                    id.clone(),
                    "Celestial",
                    Rarity::Common,
                    2,
                    2,
                    3,
                ));
                self.selected_card_id = Some(id.clone());
                self.status_msg = format!("Carta '{id}' creada.");
            }
            if ui.button("Set Demo").clicked() {
                self.catalog = starter_demo_catalog();
                self.selected_card_id = self.catalog.cards.keys().next().cloned();
                self.status_msg = "Set demo restaurado.".into();
            }
            if ui.button("Cargar Eternum (60)").clicked() {
                self.load_catalog_path(crate::theme::ETERNUM_CATALOG_PATH);
            }
        });
        ui.add_space(4.0);

        ui.columns(3, |cols| {
            // Column 0: Filterable card catalog list + energy curve
            cols[0].horizontal(|ui| {
                ui.label("Buscar:");
                ui.text_edit_singleline(&mut self.search_filter);
            });
            let filter_lower = self.search_filter.to_lowercase();
            let card_rows: Vec<(String, u32, String, CardType, Rarity)> = self
                .catalog
                .cards
                .values()
                .filter(|c| {
                    filter_lower.is_empty()
                        || c.id.to_lowercase().contains(&filter_lower)
                        || c.faction.to_lowercase().contains(&filter_lower)
                })
                .map(|c| (c.id.clone(), c.cost, c.faction.clone(), c.card_type, c.rarity))
                .collect();

            egui::ScrollArea::vertical()
                .id_salt("rules_studio_card_list")
                .max_height(260.0)
                .show(&mut cols[0], |ui| {
                    for (id, cost, faction, ctype, rarity) in &card_rows {
                        let selected = self.selected_card_id.as_deref() == Some(id.as_str());
                        let label = format!("[{cost}] {id} ({faction} · {ctype:?} · {rarity:?})");
                        if ui.selectable_label(selected, label).clicked() {
                            self.selected_card_id = Some(id.clone());
                        }
                    }
                });

            cols[0].add_space(6.0);
            let mut curve = [0u32; 11];
            for c in self.catalog.cards.values() {
                curve[(c.cost as usize).min(10)] += 1;
            }
            render_energy_curve_chart(&mut cols[0], &curve, &self.theme, &self.accessibility, 90.0);

            // Column 1: Card Inspector / Editor
            let selected_id = self.selected_card_id.clone();
            if let Some(id) = selected_id {
                let mut delete_card = false;
                if let Some(card) = self.catalog.cards.get_mut(&id) {
                    egui::ScrollArea::vertical()
                        .id_salt("rules_studio_card_inspector")
                        .show(&mut cols[1], |ui| {
                            ui.heading(format!("Editando: {}", card.id));
                            egui::Grid::new("card_props_grid")
                                .num_columns(2)
                                .spacing([8.0, 4.0])
                                .show(ui, |ui| {
                                    ui.label("Facción:");
                                    ui.text_edit_singleline(&mut card.faction);
                                    ui.end_row();

                                    ui.label("Expansión:");
                                    ui.text_edit_singleline(&mut card.expansion);
                                    ui.end_row();

                                    ui.label("Tipo:");
                                    egui::ComboBox::from_id_salt("card_type_combo")
                                        .selected_text(format!("{:?}", card.card_type))
                                        .show_ui(ui, |ui| {
                                            for ct in [
                                                CardType::Creature,
                                                CardType::Spell,
                                                CardType::Reaction,
                                                CardType::Weapon,
                                                CardType::Artifact,
                                                CardType::Trap,
                                                CardType::Ritual,
                                            ] {
                                                ui.selectable_value(&mut card.card_type, ct, format!("{ct:?}"));
                                            }
                                        });
                                    ui.end_row();

                                    ui.label("Rareza:");
                                    egui::ComboBox::from_id_salt("card_rarity_combo")
                                        .selected_text(format!("{:?}", card.rarity))
                                        .show_ui(ui, |ui| {
                                            for r in [
                                                Rarity::Common,
                                                Rarity::Uncommon,
                                                Rarity::Rare,
                                                Rarity::Epic,
                                                Rarity::Legendary,
                                            ] {
                                                ui.selectable_value(&mut card.rarity, r, format!("{r:?}"));
                                            }
                                        });
                                    ui.end_row();

                                    ui.label("Coste:");
                                    ui.add(egui::DragValue::new(&mut card.cost).range(0..=12));
                                    ui.end_row();

                                    ui.label("Ataque / Salud:");
                                    ui.horizontal(|ui| {
                                        ui.add(egui::DragValue::new(&mut card.attack).range(0..=30));
                                        ui.label("/");
                                        ui.add(egui::DragValue::new(&mut card.health).range(0..=30));
                                    });
                                    ui.end_row();
                                });

                            ui.separator();
                            ui.label("Palabras Clave:");
                            ui.horizontal_wrapped(|ui| {
                                for kw in [
                                    Keyword::Guard,
                                    Keyword::Shield,
                                    Keyword::Assault,
                                    Keyword::Charge,
                                    Keyword::DoubleAttack,
                                    Keyword::Stealth,
                                    Keyword::Poison,
                                    Keyword::Drain,
                                    Keyword::Reborn,
                                ] {
                                    let mut has = card.keywords.contains(&kw);
                                    if ui.checkbox(&mut has, format!("{kw:?}")).changed() {
                                        if has {
                                            card.keywords.insert(kw);
                                        } else {
                                            card.keywords.remove(&kw);
                                        }
                                    }
                                }
                            });

                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.label(format!("Efectos declarativos ({}):", card.effects.len()));
                                if ui.small_button("+ Daño 2").clicked() {
                                    card.effects.push(EffectSpec {
                                        trigger: TriggerKind::OnPlay,
                                        target: TargetFilter::EnemySovereign,
                                        op: RuleOp::DealDamage {
                                            amount: 2,
                                            pierce_armor: false,
                                        },
                                        usage_scope: UsageScope::Unlimited,
                                        usage_limit: 1,
                                    });
                                }
                                if ui.small_button("+ Robar 1").clicked() {
                                    card.effects.push(EffectSpec {
                                        trigger: TriggerKind::OnPlay,
                                        target: TargetFilter::None,
                                        op: RuleOp::DrawCard { count: 1 },
                                        usage_scope: UsageScope::Unlimited,
                                        usage_limit: 1,
                                    });
                                }
                                if ui.small_button("+ Curar 2").clicked() {
                                    card.effects.push(EffectSpec {
                                        trigger: TriggerKind::OnPlay,
                                        target: TargetFilter::OwnSovereign,
                                        op: RuleOp::Heal { amount: 2 },
                                        usage_scope: UsageScope::Unlimited,
                                        usage_limit: 1,
                                    });
                                }
                            });
                            let mut remove_idx: Option<usize> = None;
                            for (i, eff) in card.effects.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "#{i}: {:?} -> {:?}",
                                            eff.trigger, eff.op
                                        ))
                                        .small(),
                                    );
                                    if ui.small_button("x").clicked() {
                                        remove_idx = Some(i);
                                    }
                                });
                            }
                            if let Some(i) = remove_idx {
                                card.effects.remove(i);
                            }

                            ui.add_space(8.0);
                            if ui.button("Eliminar Carta").clicked() {
                                delete_card = true;
                            }
                        });
                }
                if delete_card {
                    self.catalog.cards.remove(&id);
                    self.selected_card_id = self.catalog.cards.keys().next().cloned();
                    self.status_msg = format!("Carta '{id}' eliminada.");
                }
            } else {
                cols[1].label("Selecciona una carta de la lista para editar.");
            }

            // Column 2: Live 2.5D Card Frame Preview powered by `luro-ui`
            if let Some(card) = self
                .selected_card_id
                .as_deref()
                .and_then(|id| self.catalog.cards.get(id))
            {
                self.paint_card_preview(&mut cols[2], card);
            }
        });
    }

    fn paint_card_preview(&self, ui: &mut egui::Ui, card: &CardDefinition) {
        ui.heading("Vista Previa 2.5D");
        let card_size = egui::vec2(215.0, 295.0);
        let (rect, _) = ui.allocate_exact_size(card_size, egui::Sense::hover());
        let p = ui.painter_at(rect);

        let cb = self.accessibility.colorblind_mode;
        let border_col = match card.rarity {
            Rarity::Common => egui::Color32::from_rgb(148, 163, 184),
            Rarity::Uncommon => egui::Color32::from_rgb(52, 211, 153),
            Rarity::Rare => egui::Color32::from_rgb(56, 189, 248),
            Rarity::Epic => egui::Color32::from_rgb(192, 132, 252),
            Rarity::Legendary => rgba8_to_egui(self.theme.accent_primary, cb),
        };
        let bg = rgba8_to_egui(self.theme.bg_panel, cb);
        p.rect_filled(rect, 12.0, bg);
        p.rect_stroke(rect, 12.0, egui::Stroke::new(2.5_f32, border_col));

        // Art frame
        let art_rect = egui::Rect::from_min_max(
            rect.min + egui::vec2(12.0, 38.0),
            egui::pos2(rect.max.x - 12.0, rect.min.y + 150.0),
        );
        p.rect_filled(art_rect, 8.0, egui::Color32::from_rgb(24, 30, 46));
        p.rect_stroke(art_rect, 8.0, egui::Stroke::new(1.0_f32, border_col));
        p.text(
            art_rect.center(),
            egui::Align2::CENTER_CENTER,
            format!("{}\n({:?})", card.faction, card.card_type),
            egui::FontId::proportional(13.0),
            egui::Color32::from_rgb(203, 213, 225),
        );

        // Energy cost orb (top-left)
        let orb_center = rect.min + egui::vec2(22.0, 22.0);
        p.circle_filled(orb_center, 15.0, rgba8_to_egui(self.theme.accent_secondary, cb));
        p.circle_stroke(orb_center, 15.0, egui::Stroke::new(1.8_f32, egui::Color32::WHITE));
        p.text(
            orb_center,
            egui::Align2::CENTER_CENTER,
            format!("{}", card.cost),
            egui::FontId::proportional(15.0),
            egui::Color32::WHITE,
        );

        // Card title
        p.text(
            egui::pos2(rect.min.x + 44.0, rect.min.y + 22.0),
            egui::Align2::LEFT_CENTER,
            &card.id,
            egui::FontId::proportional(13.5),
            egui::Color32::WHITE,
        );

        // Keywords & effects summary
        let kw_text = if card.keywords.is_empty() {
            "Sin palabras clave".to_string()
        } else {
            card.keywords
                .iter()
                .map(|k| format!("<kw={k:?}>"))
                .collect::<Vec<_>>()
                .join(" · ")
        };

        // Attack & Health badges (bottom corners for Creatures)
        if card.card_type == CardType::Creature {
            let atk_c = egui::pos2(rect.min.x + 24.0, rect.max.y - 22.0);
            p.circle_filled(atk_c, 15.0, egui::Color32::from_rgb(217, 119, 6));
            p.text(
                atk_c,
                egui::Align2::CENTER_CENTER,
                format!("{}", card.attack),
                egui::FontId::proportional(15.0),
                egui::Color32::WHITE,
            );

            let hp_c = egui::pos2(rect.max.x - 24.0, rect.max.y - 22.0);
            p.circle_filled(hp_c, 15.0, rgba8_to_egui(self.theme.danger, cb));
            p.text(
                hp_c,
                egui::Align2::CENTER_CENTER,
                format!("{}", card.health),
                egui::FontId::proportional(15.0),
                egui::Color32::WHITE,
            );
        }

        ui.add_space(4.0);
        render_rich_text(ui, &kw_text, &self.i18n, &self.theme, &self.accessibility, 13.0);
    }

    fn ui_balance_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Bot IA:");
            egui::ComboBox::from_id_salt("sim_diff_combo")
                .selected_text(format!("{:?}", self.sim_difficulty))
                .show_ui(ui, |ui| {
                    for d in [
                        BotDifficulty::Beginner,
                        BotDifficulty::Easy,
                        BotDifficulty::Normal,
                        BotDifficulty::Hard,
                        BotDifficulty::Expert,
                        BotDifficulty::Legendary,
                    ] {
                        ui.selectable_value(&mut self.sim_difficulty, d, format!("{d:?}"));
                    }
                });

            ui.label("Partidas/par:");
            ui.add(egui::DragValue::new(&mut self.sim_matches_per_pair).range(2..=1000));
            for preset in [20usize, 100, 500] {
                if ui.small_button(format!("{preset}")).clicked() {
                    self.sim_matches_per_pair = preset;
                }
            }
            ui.label("Semilla:");
            ui.add(egui::DragValue::new(&mut self.sim_seed));

            if ui
                .button(
                    egui::RichText::new(format!("Simular {} Partidas", self.sim_matches_per_pair))
                        .strong(),
                )
                .clicked()
            {
                self.run_balance_simulation();
            }
        });

        ui.separator();
        if let Some(matrix) = &self.last_matrix {
            let p0_pct = matrix.first_player_win_rate * 100.0;
            let p0_color = if (48.0..=52.0).contains(&p0_pct) {
                egui::Color32::from_rgb(52, 211, 153)
            } else if (45.0..=55.0).contains(&p0_pct) {
                egui::Color32::from_rgb(251, 191, 36)
            } else {
                egui::Color32::from_rgb(248, 113, 113)
            };
            ui.horizontal(|ui| {
                ui.label("Winrate Jugador Inicial (meta 48%–52%):");
                ui.label(egui::RichText::new(format!("{p0_pct:.1}%")).strong().color(p0_color));
                if self.active_replay.is_some() && ui.button("Abrir Replay de Muestra").clicked() {
                    self.sub_tab = StudioSubTab::ReplayViewer;
                }
            });
            ui.add_space(6.0);

            egui::Grid::new("matchup_matrix_grid")
                .striped(true)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    ui.strong("Mazo \\ vs");
                    for name in &matrix.deck_names {
                        ui.strong(name);
                    }
                    ui.strong("Promedio");
                    ui.end_row();

                    for (r, row_name) in matrix.deck_names.iter().enumerate() {
                        ui.strong(row_name);
                        for (c, _) in matrix.deck_names.iter().enumerate() {
                            let wr = matrix.win_rates[r][c] * 100.0;
                            let col = if r == c {
                                egui::Color32::GRAY
                            } else if wr > 56.0 {
                                egui::Color32::from_rgb(52, 211, 153)
                            } else if wr < 44.0 {
                                egui::Color32::from_rgb(248, 113, 113)
                            } else {
                                egui::Color32::from_rgb(226, 232, 240)
                            };
                            ui.label(egui::RichText::new(format!("{wr:.1}%")).color(col));
                        }
                        let avg = matrix.overall_win_rates.get(row_name).copied().unwrap_or(0.5) * 100.0;
                        ui.strong(format!("{avg:.1}%"));
                        ui.end_row();
                    }
                });

            ui.add_space(8.0);
            if matrix.balance_alerts.is_empty() {
                ui.label(
                    egui::RichText::new("Sin alertas de balance: todos los arquetipos están dentro de rangos saludables.")
                        .color(egui::Color32::from_rgb(52, 211, 153)),
                );
            } else {
                ui.label(
                    egui::RichText::new("Alertas de Balance:")
                        .strong()
                        .color(egui::Color32::from_rgb(251, 191, 36)),
                );
                for alert in &matrix.balance_alerts {
                    ui.label(format!("• {alert}"));
                }
            }
        } else {
            ui.label("Pulsa 'Simular' para ejecutar partidas paralelas deterministas bot-vs-bot y calcular la matriz de balance.");
        }
    }

    fn ui_replay_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Archivo Replay:");
            ui.add(egui::TextEdit::singleline(&mut self.replay_path).desired_width(220.0));
            if ui.button("Cargar JSON").clicked() {
                self.load_replay_from_disk();
            }
            if ui.button("Guardar JSON").clicked() {
                if let Some(rep) = &self.active_replay {
                    if let Ok(text) = serde_json::to_string_pretty(rep) {
                        if let Some(p) = Path::new(&self.replay_path).parent() {
                            if !p.as_os_str().is_empty() {
                                let _ = std::fs::create_dir_all(p);
                            }
                        }
                        match std::fs::write(&self.replay_path, text) {
                            Ok(()) => self.status_msg = format!("Replay guardado en {}", self.replay_path),
                            Err(e) => self.status_msg = format!("Error guardando replay: {e}"),
                        }
                    }
                }
            }
            if ui.button("Verificar Determinismo").clicked() {
                self.verify_active_replay();
            }
        });

        let Some(rep) = self.active_replay.clone() else {
            ui.add_space(6.0);
            ui.label("No hay replay cargado. Corre una simulación en 'Simulador de Balance' o carga un archivo .json.");
            return;
        };

        let max_step = rep.commands.len();
        let mut step_changed = false;
        ui.horizontal(|ui| {
            if ui.button("|<").clicked() {
                self.replay_step = 0;
                step_changed = true;
            }
            if ui.button("<").clicked() && self.replay_step > 0 {
                self.replay_step -= 1;
                step_changed = true;
            }
            if ui
                .add(egui::Slider::new(&mut self.replay_step, 0..=max_step).text("Comando"))
                .changed()
            {
                step_changed = true;
            }
            if ui.button(">").clicked() && self.replay_step < max_step {
                self.replay_step += 1;
                step_changed = true;
            }
            if ui.button(">|").clicked() {
                self.replay_step = max_step;
                step_changed = true;
            }
            if let Some(ok) = self.replay_verified {
                let (txt, col) = if ok {
                    ("Determinismo: OK 100%", egui::Color32::from_rgb(52, 211, 153))
                } else {
                    ("Determinismo: DESYNC", egui::Color32::from_rgb(248, 113, 113))
                };
                ui.label(egui::RichText::new(txt).strong().color(col));
            }
        });

        if step_changed || self.replay_snapshot.is_none() {
            self.recompute_replay_snapshot();
        }

        ui.separator();
        ui.columns(2, |cols| {
            // Left: Reconstructed board & Sovereign status at `replay_step`
            if let Some(state) = &self.replay_snapshot {
                cols[0].heading(format!(
                    "Turno {} · Activo P{} · {:?}",
                    state.turn_number, state.active_player, state.status
                ));
                for p in &state.players {
                    cols[0].group(|ui| {
                        ui.strong(format!(
                            "P{} ({}) | HP {}/{} | Armadura {} | Energía {}/{} | Reserva {}",
                            p.id,
                            p.sovereign_id,
                            p.health,
                            p.max_health,
                            p.armor,
                            p.current_energy,
                            p.natural_energy,
                            p.reaction_reserve
                        ));
                        ui.label(format!(
                            "Mazo: {} | Mano: {} | Cementerio: {} | Exilio: {}",
                            p.deck.len(),
                            p.hand.len(),
                            p.graveyard.len(),
                            p.exile.len()
                        ));
                        if p.board.is_empty() {
                            ui.label(egui::RichText::new("Tablero vacío").small().italics());
                        } else {
                            ui.horizontal_wrapped(|ui| {
                                for c in &p.board {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "[{} {}/{}]",
                                            c.def_id, c.attack, c.health
                                        ))
                                        .small()
                                        .color(egui::Color32::from_rgb(253, 224, 71)),
                                    );
                                }
                            });
                        }
                    });
                }
            }

            // Right: Commands & domain events log
            cols[1].heading(format!(
                "Comandos ({}/{}) · Eventos totales ({})",
                self.replay_step,
                rep.commands.len(),
                rep.events.len()
            ));
            egui::ScrollArea::vertical()
                .id_salt("replay_commands_scroll")
                .max_height(260.0)
                .show(&mut cols[1], |ui| {
                    let start = self.replay_step.saturating_sub(12);
                    let end = (self.replay_step + 8).min(rep.commands.len());
                    for idx in start..end {
                        let cmd = &rep.commands[idx];
                        let is_current = idx + 1 == self.replay_step;
                        let text = format!("#{} [P{}] {:?}", idx + 1, cmd.actor, cmd.command);
                        let rt = if is_current {
                            egui::RichText::new(text)
                                .strong()
                                .color(egui::Color32::from_rgb(56, 189, 248))
                        } else {
                            egui::RichText::new(text).small()
                        };
                        if ui.selectable_label(is_current, rt).clicked() {
                            self.replay_step = idx + 1;
                            self.recompute_replay_snapshot();
                        }
                    }
                });
        });
    }

    pub fn load_catalog_path(&mut self, path: &str) {
        self.catalog_path = path.to_string();
        self.load_catalog_from_disk();
    }

    fn load_catalog_from_disk(&mut self) {
        let p = Path::new(&self.catalog_path);
        match std::fs::read_to_string(p) {
            Ok(raw) => {
                let parsed = if p
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("ron"))
                {
                    CardCatalog::from_ron(&raw)
                } else {
                    CardCatalog::from_json(&raw)
                };
                match parsed {
                    Ok(cat) => {
                        self.selected_card_id = cat.cards.keys().next().cloned();
                        self.catalog = cat;
                        self.status_msg = format!("Catálogo cargado desde {}.", self.catalog_path);
                    }
                    Err(e) => self.status_msg = format!("Error parseando catálogo: {e}"),
                }
            }
            Err(e) => self.status_msg = format!("No se pudo leer '{}': {e}", self.catalog_path),
        }
    }

    fn save_catalog_to_disk(&mut self) {
        let p = Path::new(&self.catalog_path);
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        let res = if p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ron"))
        {
            self.catalog.to_ron_pretty()
        } else {
            self.catalog.to_json_pretty()
        };
        match res {
            Ok(text) => match std::fs::write(p, text) {
                Ok(()) => self.status_msg = format!("Catálogo guardado en {}.", self.catalog_path),
                Err(e) => self.status_msg = format!("Error escribiendo archivo: {e}"),
            },
            Err(e) => self.status_msg = format!("Error serializando catálogo: {e}"),
        }
    }

    fn run_balance_simulation(&mut self) {
        if let Err(e) = self.catalog.validate() {
            self.status_msg = format!("Catálogo inválido antes de simular: {e}");
            return;
        }
        let decks = build_auto_decks(&self.catalog, &self.ruleset);
        if decks.len() < 2 {
            self.status_msg = "Se requieren al menos 2 facciones/mazos para simular.".into();
            return;
        }

        let matrix = BalanceSimulator::build_matchup_matrix(
            &self.catalog,
            &self.ruleset,
            &decks,
            self.sim_difficulty,
            self.sim_matches_per_pair,
            self.sim_seed,
        );
        self.last_matrix = Some(matrix);

        // Also capture one complete deterministic replay for instant inspection
        if let Ok(rep) = record_demo_replay(
            &self.catalog,
            &self.ruleset,
            &decks[0],
            &decks[1],
            self.sim_difficulty,
            self.sim_seed,
        ) {
            self.replay_step = rep.commands.len();
            self.active_replay = Some(rep);
            self.replay_verified = None;
            self.recompute_replay_snapshot();
        }
        self.status_msg = format!(
            "Simulación completada: {} partidas/par ({} mazos, {:?}).",
            self.sim_matches_per_pair,
            decks.len(),
            self.sim_difficulty
        );
    }

    fn load_replay_from_disk(&mut self) {
        match std::fs::read_to_string(&self.replay_path) {
            Ok(raw) => match serde_json::from_str::<MatchReplay>(&raw) {
                Ok(rep) => {
                    self.replay_step = rep.commands.len();
                    self.active_replay = Some(rep);
                    self.replay_verified = None;
                    self.recompute_replay_snapshot();
                    self.status_msg = format!("Replay cargado desde {}.", self.replay_path);
                }
                Err(e) => self.status_msg = format!("JSON de replay inválido: {e}"),
            },
            Err(e) => self.status_msg = format!("Error leyendo '{}': {e}", self.replay_path),
        }
    }

    fn verify_active_replay(&mut self) {
        if let Some(rep) = &self.active_replay {
            match RuleEngine::replay_from_scratch(rep, &self.catalog) {
                Ok(eng) => {
                    let ok = eng.replay.events == rep.events;
                    self.replay_verified = Some(ok);
                    self.status_msg = if ok {
                        format!(
                            "Determinismo verificado 100%: {} comandos -> {} eventos exactos.",
                            rep.commands.len(),
                            rep.events.len()
                        )
                    } else {
                        "Advertencia: los eventos re-ejecutados difieren del replay.".into()
                    };
                }
                Err(e) => {
                    self.replay_verified = Some(false);
                    self.status_msg = format!("Error re-ejecutando replay: {e}");
                }
            }
        }
    }

    fn recompute_replay_snapshot(&mut self) {
        let Some(rep) = &self.active_replay else {
            self.replay_snapshot = None;
            return;
        };
        let Ok(mut engine) = RuleEngine::new_match(
            rep.match_id.clone(),
            rep.ruleset.clone(),
            self.catalog.clone(),
            rep.seed,
            rep.player_sovereigns[0].clone(),
            rep.initial_decks[0].clone(),
            rep.player_sovereigns[1].clone(),
            rep.initial_decks[1].clone(),
        ) else {
            self.replay_snapshot = None;
            return;
        };
        let clamped = self.replay_step.min(rep.commands.len());
        for cmd in rep.commands.iter().take(clamped) {
            if engine.apply_command(cmd.clone()).is_err() {
                break;
            }
        }
        self.replay_snapshot = Some(engine.state);
    }
}

fn starter_demo_catalog() -> CardCatalog {
    let mut cat = CardCatalog::new(1);
    cat.register_sovereign(SovereignDefinition {
        id: "sov_celestial".into(),
        name_key: "sov.celestial.name".into(),
        faction: "Celestial".into(),
        power_cost: 2,
        power_target: TargetFilter::OwnSovereign,
        power_op: RuleOp::Heal { amount: 2 },
    });
    cat.register_sovereign(SovereignDefinition {
        id: "sov_legion".into(),
        name_key: "sov.legion.name".into(),
        faction: "Legion".into(),
        power_cost: 2,
        power_target: TargetFilter::EnemySovereign,
        power_op: RuleOp::DealDamage {
            amount: 1,
            pierce_armor: false,
        },
    });

    cat.register_card(
        CardDefinition::creature("cel_acolyte", "Celestial", Rarity::Common, 1, 1, 2)
            .with_keyword(Keyword::Shield),
    );
    cat.register_card(
        CardDefinition::creature("cel_paladin", "Celestial", Rarity::Common, 2, 2, 3)
            .with_keyword(Keyword::Guard),
    );
    cat.register_card(
        CardDefinition::creature("cel_valkyrie", "Celestial", Rarity::Rare, 4, 4, 4)
            .with_keyword(Keyword::Assault),
    );
    let aegis = CardDefinition::reaction(
        "cel_aegis",
        "Celestial",
        Rarity::Uncommon,
        1,
        vec![ReactionTrigger::AttackDeclared],
        RuleOp::PreventDamage { amount: 3 },
    );
    cat.register_card(aegis);

    cat.register_card(
        CardDefinition::creature("leg_imp", "Legion", Rarity::Common, 1, 2, 1)
            .with_keyword(Keyword::Charge),
    );
    cat.register_card(
        CardDefinition::creature("leg_reaper", "Legion", Rarity::Common, 3, 3, 3)
            .with_keyword(Keyword::Drain),
    );
    cat.register_card(
        CardDefinition::creature("leg_dreadnought", "Legion", Rarity::Epic, 5, 5, 5)
            .with_keyword(Keyword::Guard),
    );
    let bolt = CardDefinition::spell(
        "leg_soulbolt",
        "Legion",
        Rarity::Common,
        2,
        TargetFilter::AnyEnemy,
        RuleOp::DealDamage {
            amount: 3,
            pierce_armor: false,
        },
    );
    cat.register_card(bolt);
    cat
}

fn build_auto_decks(catalog: &CardCatalog, ruleset: &RulesetConfig) -> Vec<DeckList> {
    let mut factions: BTreeSet<String> = catalog
        .sovereigns
        .values()
        .map(|s| s.faction.clone())
        .collect();
    if factions.is_empty() {
        factions = catalog.cards.values().map(|c| c.faction.clone()).collect();
    }
    let mut decks = Vec::new();
    for faction in factions {
        let sov_id = catalog
            .sovereigns
            .values()
            .find(|s| s.faction.eq_ignore_ascii_case(&faction))
            .map(|s| s.id.clone())
            .unwrap_or_else(|| format!("sov_{}", faction.to_lowercase()));
        let mut pool: Vec<&CardDefinition> = catalog
            .cards
            .values()
            .filter(|c| {
                c.collectible
                    && c.enabled
                    && (c.faction.eq_ignore_ascii_case(&faction)
                        || c.faction.eq_ignore_ascii_case("Neutral"))
            })
            .collect();
        pool.sort_by_key(|c| (c.cost, c.id.clone()));
        if pool.is_empty() {
            continue;
        }
        let mut cards = Vec::with_capacity(ruleset.deck_size);
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut idx = 0usize;
        let mut guard = 0usize;
        while cards.len() < ruleset.deck_size && guard < ruleset.deck_size * 8 {
            guard += 1;
            let def = pool[idx % pool.len()];
            idx += 1;
            let limit = if def.rarity == Rarity::Legendary {
                ruleset.max_copies_legendary
            } else {
                ruleset.max_copies_ordinary
            };
            let cur = *counts.get(&def.id).unwrap_or(&0);
            if cur < limit || guard > pool.len() * 3 {
                cards.push(def.id.clone());
                counts.insert(def.id.clone(), cur + 1);
            }
        }
        decks.push(DeckList {
            name: faction.clone(),
            sovereign_id: sov_id,
            faction,
            format: GameFormat::Eternal,
            cards,
        });
    }
    if decks.len() == 1 {
        let mut mirror = decks[0].clone();
        mirror.name = format!("{} (Mirror)", mirror.name);
        decks.push(mirror);
    }
    decks
}

fn record_demo_replay(
    catalog: &CardCatalog,
    ruleset: &RulesetConfig,
    deck_a: &DeckList,
    deck_b: &DeckList,
    difficulty: BotDifficulty,
    seed: u64,
) -> Result<MatchReplay, String> {
    let mut engine = RuleEngine::new_match(
        format!("editor_sim_{seed}"),
        ruleset.clone(),
        catalog.clone(),
        seed,
        deck_a.sovereign_id.clone(),
        deck_a.cards.clone(),
        deck_b.sovereign_id.clone(),
        deck_b.cards.clone(),
    )
    .map_err(|e| e.to_string())?;
    let bots = [RuleBot::new(difficulty), RuleBot::new(difficulty)];
    let mut rngs = [
        DeterministicRng::from_seed(seed ^ 0xA5A5_1111),
        DeterministicRng::from_seed(seed ^ 0x5A5A_2222),
    ];
    let mut step = 0usize;
    while !matches!(engine.state.status, MatchStatus::Finished(_)) && step < 2500 {
        let actor = if engine.state.status == MatchStatus::Mulligan {
            if !engine.state.players[0].mulligan_done { 0 } else { 1 }
        } else if let Some(rw) = &engine.state.reaction_window {
            rw.responder
        } else {
            engine.state.active_player
        };
        let view = engine.state.project_for_player(actor);
        let cmd = bots[actor as usize].choose_command(&view, catalog, ruleset, &mut rngs[actor as usize]);
        step += 1;
        let env = RuleCommandEnvelope {
            command_id: format!("ed_{seed}_{step}"),
            match_id: engine.state.match_id.clone(),
            expected_state_version: Some(engine.state.state_version),
            actor,
            command: cmd,
        };
        if engine.apply_command(env).is_err() {
            let fallback = if engine.state.reaction_window.is_some() {
                RuleCommand::PassReaction
            } else if engine.state.status == MatchStatus::Mulligan {
                RuleCommand::SubmitMulligan {
                    replace_instance_ids: vec![],
                }
            } else {
                RuleCommand::EndTurn
            };
            step += 1;
            let _ = engine.apply_command(RuleCommandEnvelope {
                command_id: format!("ed_{seed}_{step}"),
                match_id: engine.state.match_id.clone(),
                expected_state_version: Some(engine.state.state_version),
                actor,
                command: fallback,
            });
        }
    }
    Ok(engine.replay)
}
