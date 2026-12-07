//! Parallel headless balance simulator & archetype matchup matrix (Eternum GDD Chapters 11 & 25).

use crate::ai::{BotDifficulty, RuleBot};
use crate::catalog::CardCatalog;
use crate::commands::{RuleCommand, RuleCommandEnvelope, RuleEventKind};
use crate::deck::DeckList;
use crate::engine::RuleEngine;
use crate::rng::DeterministicRng;
use crate::state::{MatchOutcome, MatchStatus};
use crate::types::{PlayerId, RulesetConfig};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Outcome metrics of a single simulated match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SingleMatchMetrics {
    pub seed: u64,
    pub winner: Option<PlayerId>,
    pub is_draw: bool,
    pub turns: u32,
    pub commands_executed: usize,
    pub reaction_windows_opened: u32,
    pub reactions_played: u32,
    pub error: Option<String>,
}

/// Aggregate balance report across `N` simulated matches between two decks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimulationReport {
    pub deck_a_name: String,
    pub deck_b_name: String,
    pub matches_requested: usize,
    pub completed_cleanly: usize,
    pub errors: usize,
    pub deck_a_wins: usize,
    pub deck_b_wins: usize,
    pub draws: usize,
    pub deck_a_win_rate: f32,
    /// First-player (`Player 0`) win rate across all non-draw games (GDD target: 48%–52%).
    pub first_player_win_rate: f32,
    pub average_turns: f32,
    pub max_turns: u32,
    pub total_reaction_windows: u32,
    pub total_reactions_played: u32,
}

/// Archetype vs. Archetype balance matrix with automated GDD Chapter 11.2 threshold warnings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchupMatrix {
    pub deck_names: Vec<String>,
    /// `win_rates[row][col]` = win rate (0.0..=1.0) of `deck_names[row]` against `deck_names[col]`.
    pub win_rates: Vec<Vec<f32>>,
    pub overall_win_rates: BTreeMap<String, f32>,
    pub first_player_win_rate: f32,
    pub balance_alerts: Vec<String>,
}

/// Parallel headless balance simulator powered by `std::thread::scope` (zero external dependencies).
pub struct BalanceSimulator;

impl BalanceSimulator {
    /// Runs a single complete deterministic match between two `RuleBot` instances using ONLY `PlayerView`.
    #[allow(clippy::too_many_arguments)]
    pub fn run_single_match(
        catalog: &CardCatalog,
        ruleset: &RulesetConfig,
        deck_p0: &DeckList,
        deck_p1: &DeckList,
        bot_p0: BotDifficulty,
        bot_p1: BotDifficulty,
        seed: u64,
    ) -> SingleMatchMetrics {
        let mut engine = match RuleEngine::new_match(
            format!("sim_{seed}"),
            ruleset.clone(),
            catalog.clone(),
            seed,
            deck_p0.sovereign_id.clone(),
            deck_p0.cards.clone(),
            deck_p1.sovereign_id.clone(),
            deck_p1.cards.clone(),
        ) {
            Ok(e) => e,
            Err(e) => {
                return SingleMatchMetrics {
                    seed,
                    winner: None,
                    is_draw: false,
                    turns: 0,
                    commands_executed: 0,
                    reaction_windows_opened: 0,
                    reactions_played: 0,
                    error: Some(e.to_string()),
                };
            }
        };

        let bots = [RuleBot::new(bot_p0), RuleBot::new(bot_p1)];
        let mut bot_rngs = [
            DeterministicRng::from_seed(seed ^ 0xA5A5_1111),
            DeterministicRng::from_seed(seed ^ 0x5A5A_2222),
        ];

        let mut cmd_idx = 0usize;
        let mut rw_opened = 0u32;
        let mut rw_played = 0u32;
        let max_commands = 2500usize;

        while !matches!(engine.state.status, MatchStatus::Finished(_)) && cmd_idx < max_commands {
            let actor: PlayerId = if engine.state.status == MatchStatus::Mulligan {
                if !engine.state.players[0].mulligan_done { 0 } else { 1 }
            } else if let Some(rw) = &engine.state.reaction_window {
                rw.responder
            } else {
                engine.state.active_player
            };

            let view = engine.state.project_for_player(actor);
            let mut chosen =
                bots[actor as usize].choose_command(&view, catalog, ruleset, &mut bot_rngs[actor as usize]);

            cmd_idx += 1;
            let env = RuleCommandEnvelope {
                command_id: format!("sim_{seed}_{cmd_idx}"),
                match_id: engine.state.match_id.clone(),
                expected_state_version: Some(engine.state.state_version),
                actor,
                command: chosen.clone(),
            };

            let res = engine.apply_command(env);
            let events = match res {
                Ok(ev) => ev,
                Err(_) => {
                    // Fallback safety: if a shadow heuristic action failed an edge validation, cleanly pass/end turn.
                    chosen = if engine.state.reaction_window.is_some() {
                        RuleCommand::PassReaction
                    } else {
                        RuleCommand::EndTurn
                    };
                    cmd_idx += 1;
                    let fallback_env = RuleCommandEnvelope {
                        command_id: format!("sim_{seed}_{cmd_idx}"),
                        match_id: engine.state.match_id.clone(),
                        expected_state_version: Some(engine.state.state_version),
                        actor,
                        command: chosen,
                    };
                    match engine.apply_command(fallback_env) {
                        Ok(ev) => ev,
                        Err(err) => {
                            return SingleMatchMetrics {
                                seed,
                                winner: None,
                                is_draw: false,
                                turns: engine.state.turn_number,
                                commands_executed: cmd_idx,
                                reaction_windows_opened: rw_opened,
                                reactions_played: rw_played,
                                error: Some(err.to_string()),
                            };
                        }
                    }
                }
            };

            for ev in &events {
                match ev.kind {
                    RuleEventKind::ReactionWindowOpened { .. } => rw_opened += 1,
                    RuleEventKind::ReactionPlayed { .. } => rw_played += 1,
                    _ => {}
                }
            }
        }

        let (winner, is_draw) = match &engine.state.status {
            MatchStatus::Finished(MatchOutcome::Winner { player, .. }) => (Some(*player), false),
            MatchStatus::Finished(MatchOutcome::Draw { .. }) => (None, true),
            _ => (None, true),
        };

        SingleMatchMetrics {
            seed,
            winner,
            is_draw,
            turns: engine.state.turn_number,
            commands_executed: cmd_idx,
            reaction_windows_opened: rw_opened,
            reactions_played: rw_played,
            error: None,
        }
    }

    /// Simulates `num_matches` games in parallel across CPU cores, alternating who goes first
    /// (`even i`: A is P0; `odd i`: B is P0) so first-player advantage is measured accurately.
    #[allow(clippy::too_many_arguments)]
    pub fn simulate_matchup(
        catalog: &CardCatalog,
        ruleset: &RulesetConfig,
        deck_a: &DeckList,
        deck_b: &DeckList,
        bot_a: BotDifficulty,
        bot_b: BotDifficulty,
        num_matches: usize,
        base_seed: u64,
    ) -> SimulationReport {
        let num_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .min(num_matches.max(1));

        let mut all_results: Vec<(bool, SingleMatchMetrics)> = Vec::with_capacity(num_matches);

        std::thread::scope(|s| {
            let chunk = num_matches.div_ceil(num_threads);
            let mut handles = Vec::with_capacity(num_threads);
            for t in 0..num_threads {
                let start = t * chunk;
                let end = (start + chunk).min(num_matches);
                if start >= end {
                    continue;
                }
                handles.push(s.spawn(move || {
                    let mut local = Vec::with_capacity(end - start);
                    for i in start..end {
                        let a_is_first = i % 2 == 0;
                        let seed = base_seed.wrapping_add((i as u64).wrapping_mul(7919));
                        let m = if a_is_first {
                            Self::run_single_match(catalog, ruleset, deck_a, deck_b, bot_a, bot_b, seed)
                        } else {
                            Self::run_single_match(catalog, ruleset, deck_b, deck_a, bot_b, bot_a, seed)
                        };
                        local.push((a_is_first, m));
                    }
                    local
                }));
            }
            for h in handles {
                if let Ok(part) = h.join() {
                    all_results.extend(part);
                }
            }
        });

        let mut completed = 0usize;
        let mut errors = 0usize;
        let mut a_wins = 0usize;
        let mut b_wins = 0usize;
        let mut draws = 0usize;
        let mut p0_wins = 0usize;
        let mut decisive = 0usize;
        let mut turn_sum = 0u64;
        let mut max_turns = 0u32;
        let mut rw_open = 0u32;
        let mut rw_play = 0u32;

        for (a_is_first, m) in all_results {
            if m.error.is_some() {
                errors += 1;
                continue;
            }
            completed += 1;
            turn_sum += m.turns as u64;
            max_turns = max_turns.max(m.turns);
            rw_open += m.reaction_windows_opened;
            rw_play += m.reactions_played;

            match m.winner {
                Some(w) => {
                    decisive += 1;
                    if w == 0 {
                        p0_wins += 1;
                    }
                    let a_won = (a_is_first && w == 0) || (!a_is_first && w == 1);
                    if a_won {
                        a_wins += 1;
                    } else {
                        b_wins += 1;
                    }
                }
                None => draws += 1,
            }
        }

        let denom = completed.max(1) as f32;
        SimulationReport {
            deck_a_name: deck_a.name.clone(),
            deck_b_name: deck_b.name.clone(),
            matches_requested: num_matches,
            completed_cleanly: completed,
            errors,
            deck_a_wins: a_wins,
            deck_b_wins: b_wins,
            draws,
            deck_a_win_rate: (a_wins as f32 + 0.5 * draws as f32) / denom,
            first_player_win_rate: if decisive > 0 {
                p0_wins as f32 / decisive as f32
            } else {
                0.5
            },
            average_turns: turn_sum as f32 / denom,
            max_turns,
            total_reaction_windows: rw_open,
            total_reactions_played: rw_play,
        }
    }

    /// Runs a full round-robin archetype tournament matrix (Chapter 25) and flags GDD balance alerts.
    pub fn build_matchup_matrix(
        catalog: &CardCatalog,
        ruleset: &RulesetConfig,
        decks: &[DeckList],
        difficulty: BotDifficulty,
        matches_per_pair: usize,
        base_seed: u64,
    ) -> MatchupMatrix {
        let n = decks.len();
        let mut matrix = vec![vec![0.5f32; n]; n];
        let mut p0_rates = Vec::new();
        let mut seed_cursor = base_seed;

        for i in 0..n {
            for j in i..n {
                if i == j {
                    matrix[i][j] = 0.5;
                    continue;
                }
                let rep = Self::simulate_matchup(
                    catalog,
                    ruleset,
                    &decks[i],
                    &decks[j],
                    difficulty,
                    difficulty,
                    matches_per_pair,
                    seed_cursor,
                );
                seed_cursor = seed_cursor.wrapping_add(100_003);
                matrix[i][j] = rep.deck_a_win_rate;
                matrix[j][i] = 1.0 - rep.deck_a_win_rate;
                p0_rates.push(rep.first_player_win_rate);
            }
        }

        let deck_names: Vec<String> = decks.iter().map(|d| d.name.clone()).collect();
        let mut overall = BTreeMap::new();
        let mut alerts = Vec::new();
        for i in 0..n {
            let mut sum = 0.0f32;
            let mut count = 0usize;
            for j in 0..n {
                if i != j {
                    sum += matrix[i][j];
                    count += 1;
                }
            }
            let avg = if count > 0 { sum / count as f32 } else { 0.5 };
            overall.insert(deck_names[i].clone(), avg);
            if avg > 0.58 {
                alerts.push(format!(
                    "Deck '{}' overall winrate {:.1}% exceeds 58% review threshold",
                    deck_names[i],
                    avg * 100.0
                ));
            } else if avg < 0.42 {
                alerts.push(format!(
                    "Deck '{}' overall winrate {:.1}% is below 42% review threshold",
                    deck_names[i],
                    avg * 100.0
                ));
            }
        }

        let avg_p0 = if p0_rates.is_empty() {
            0.5
        } else {
            p0_rates.iter().sum::<f32>() / p0_rates.len() as f32
        };
        if !(0.45..=0.55).contains(&avg_p0) {
            alerts.push(format!(
                "First-player winrate {:.1}% outside target band (48%–52%)",
                avg_p0 * 100.0
            ));
        }

        MatchupMatrix {
            deck_names,
            win_rates: matrix,
            overall_win_rates: overall,
            first_player_win_rate: avg_p0,
            balance_alerts: alerts,
        }
    }
}
