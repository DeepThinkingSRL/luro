//! 6-tier tactical AI bot (`RuleBot`) that strictly respects hidden information via `PlayerView`.
//!
//! No LLM latency or cost: deterministic heuristic evaluation + shadow-state multi-action beam search
//! for `Expert` and `Legendary` tiers (Eternum GDD Chapter 21).

use crate::catalog::{CardCatalog, RuleOp};
use crate::commands::{RuleCommand, RuleCommandEnvelope};
use crate::engine::RuleEngine;
use crate::rng::DeterministicRng;
use crate::state::{CardInstance, MatchStatus, PlayerView};
use crate::types::{
    CardType, Keyword, PlayerId, RulesetConfig, TargetFilter, TargetRef,
};
use serde::{Deserialize, Serialize};

/// The 6 official AI difficulty tiers from Eternum GDD Chapter 21.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BotDifficulty {
    Beginner,
    Easy,
    Normal,
    Hard,
    Expert,
    Legendary,
}

/// Deterministic AI player operating strictly on public + own `PlayerView` (zero hidden info leaks!).
#[derive(Debug, Clone)]
pub struct RuleBot {
    pub difficulty: BotDifficulty,
}

impl RuleBot {
    pub fn new(difficulty: BotDifficulty) -> Self {
        Self { difficulty }
    }

    /// Evaluates a `PlayerView` from `view.viewer`'s perspective (higher = better for viewer).
    pub fn evaluate_view(view: &PlayerView) -> i32 {
        let me_idx = view.viewer as usize;
        let opp_idx = if view.viewer == 0 { 1 } else { 0 };
        let me = &view.players[me_idx];
        let opp = &view.players[opp_idx];

        if let MatchStatus::Finished(outcome) = &view.status {
            return match outcome {
                crate::state::MatchOutcome::Winner { player, .. } if *player == view.viewer => 100_000,
                crate::state::MatchOutcome::Winner { .. } => -100_000,
                crate::state::MatchOutcome::Draw { .. } => 0,
            };
        }

        let mut score = 0i32;

        // Sovereign health & armor (non-linear danger penalty when low HP)
        score += (me.health - opp.health) * 18;
        score += (me.armor - opp.armor) * 14;
        if opp.health <= 8 {
            score += (9 - opp.health) * 28;
        }
        if me.health <= 8 {
            score -= (9 - me.health) * 32;
        }

        // Board presence & keyword valuation
        for c in &me.board {
            score += Self::creature_value(c);
        }
        for c in &opp.board {
            score -= Self::creature_value(c) + 4; // Slight threat urgency on enemy creatures
        }

        // Card advantage, weapon & reaction reserve
        score += (me.hand_count as i32 - opp.hand_count as i32) * 14;
        if let Some(w) = &me.weapon {
            score += w.attack * (w.durability as i32) * 8;
        }
        if let Some(w) = &opp.weapon {
            score -= w.attack * (w.durability as i32) * 8;
        }
        score += (me.reaction_reserve as i32) * 8;
        score
    }

    fn creature_value(c: &CardInstance) -> i32 {
        let mut v = c.attack * 14 + c.health * 11 + 12;
        if c.has_keyword(Keyword::Guard) {
            v += 16;
        }
        if c.has_shield() {
            v += 22;
        }
        if c.has_keyword(Keyword::Poison) {
            v += 24;
        }
        if c.has_keyword(Keyword::Drain) {
            v += 18;
        }
        if c.has_keyword(Keyword::DoubleAttack) {
            v += c.attack * 10;
        }
        if c.is_stealthed() {
            v += 12;
        }
        if c.has_keyword(Keyword::Reborn) && !c.reborn_spent {
            v += 16;
        }
        if c.is_frozen() {
            v -= 14;
        }
        v
    }

    /// Selects a guaranteed-legal `RuleCommand` using ONLY `view`, `catalog`, `ruleset`, and `rng`.
    pub fn choose_command(
        &self,
        view: &PlayerView,
        catalog: &CardCatalog,
        ruleset: &RulesetConfig,
        rng: &mut DeterministicRng,
    ) -> RuleCommand {
        // 1. Mulligan Phase
        if view.status == MatchStatus::Mulligan {
            return self.choose_mulligan(view);
        }

        // 2. Open Reaction Window
        if let Some((_, ref legal_reactions)) = view.reaction_prompt {
            return self.choose_reaction(view, legal_reactions, catalog, rng);
        }

        // 3. Normal Turn Actions
        let candidates = Self::generate_legal_commands(view, catalog, ruleset);
        if candidates.len() <= 1 {
            return RuleCommand::EndTurn;
        }

        // Immediate lethal check for Normal+ tiers!
        if self.difficulty >= BotDifficulty::Normal {
            if let Some(lethal_cmd) = self.find_immediate_lethal(view, &candidates, catalog) {
                return lethal_cmd;
            }
        }

        // Lookahead search on shadow engine for Expert & Legendary tiers
        if self.difficulty >= BotDifficulty::Expert {
            let depth = if self.difficulty == BotDifficulty::Legendary { 3 } else { 2 };
            if let Some(best) = self.search_best_command(view, &candidates, catalog, ruleset, depth) {
                return best;
            }
        }

        // Heuristic scoring for Beginner..Hard
        let mut scored: Vec<(i32, RuleCommand)> = candidates
            .into_iter()
            .map(|c| {
                let mut s = self.score_command_heuristic(view, &c, catalog, ruleset);
                // Beginner & Easy add bounded noise so they make natural human-like mistakes
                match self.difficulty {
                    BotDifficulty::Beginner => {
                        let jitter = (rng.next_usize(90) as i32) - 45;
                        s += jitter;
                    }
                    BotDifficulty::Easy => {
                        let jitter = (rng.next_usize(36) as i32) - 18;
                        s += jitter;
                    }
                    _ => {}
                }
                (s, c)
            })
            .collect();

        scored.sort_by(|a, b| b.0.cmp(&a.0));
        scored
            .into_iter()
            .next()
            .map(|(_, c)| c)
            .unwrap_or(RuleCommand::EndTurn)
    }

    fn choose_mulligan(&self, view: &PlayerView) -> RuleCommand {
        let max_keep_cost = match self.difficulty {
            BotDifficulty::Beginner => 10,
            BotDifficulty::Easy => 4,
            BotDifficulty::Normal | BotDifficulty::Hard => 3,
            BotDifficulty::Expert | BotDifficulty::Legendary => 2,
        };
        let replace: Vec<_> = view
            .own_hand
            .iter()
            .filter(|c| c.cost > max_keep_cost)
            .map(|c| c.instance_id)
            .collect();
        RuleCommand::SubmitMulligan {
            replace_instance_ids: replace,
        }
    }

    fn choose_reaction(
        &self,
        view: &PlayerView,
        legal_reactions: &[u64],
        catalog: &CardCatalog,
        rng: &mut DeterministicRng,
    ) -> RuleCommand {
        if legal_reactions.is_empty() {
            return RuleCommand::PassReaction;
        }
        // Beginner only reacts 50% of the time
        if self.difficulty == BotDifficulty::Beginner && rng.next_usize(2) == 0 {
            return RuleCommand::PassReaction;
        }
        // Pick highest-value legal reaction card
        let best = legal_reactions
            .iter()
            .copied()
            .max_by_key(|rid| {
                view.own_hand
                    .iter()
                    .find(|c| c.instance_id == *rid)
                    .and_then(|c| catalog.cards.get(&c.def_id))
                    .map(|d| d.cost)
                    .unwrap_or(0)
            });
        match best {
            Some(id) => RuleCommand::RespondReaction {
                card_instance_id: id,
            },
            None => RuleCommand::PassReaction,
        }
    }

    /// Generates a bounded, clean list of legal commands strictly from `PlayerView`.
    pub fn generate_legal_commands(
        view: &PlayerView,
        catalog: &CardCatalog,
        ruleset: &RulesetConfig,
    ) -> Vec<RuleCommand> {
        let mut cmds = Vec::new();
        let me_id = view.viewer;
        let opp_id: PlayerId = if me_id == 0 { 1 } else { 0 };
        let me = &view.players[me_id as usize];
        let opp = &view.players[opp_id as usize];

        // 1. Initiative token
        if view.own_has_initiative_token && me.current_energy < ruleset.max_total_energy_cap {
            cmds.push(RuleCommand::UseInitiativeToken);
        }

        // 2. Playable cards from own_hand
        for card in &view.own_hand {
            let Ok(def) = catalog.get_card(&card.def_id) else {
                continue;
            };
            if def.card_type == CardType::Reaction || card.cost > me.current_energy {
                continue;
            }
            if def.card_type == CardType::Creature && me.board.len() >= ruleset.max_board_slots {
                continue;
            }
            if def.card_type == CardType::Artifact && me.artifacts.len() >= ruleset.max_artifacts {
                continue;
            }
            if def.card_type == CardType::Trap && me.trap_count >= ruleset.max_traps {
                continue;
            }

            let targets = Self::legal_spell_targets(me_id, view, def.play_target);
            if Self::needs_explicit_target(def.play_target) {
                for t in targets {
                    cmds.push(RuleCommand::PlayCard {
                        card_instance_id: card.instance_id,
                        board_position: if def.card_type == CardType::Creature {
                            Some(me.board.len())
                        } else {
                            None
                        },
                        target: Some(t),
                        choose_option: Some(0),
                    });
                }
            } else {
                cmds.push(RuleCommand::PlayCard {
                    card_instance_id: card.instance_id,
                    board_position: if def.card_type == CardType::Creature {
                        Some(me.board.len())
                    } else {
                        None
                    },
                    target: None,
                    choose_option: Some(0),
                });
            }
        }

        // 3. Sovereign Power
        if view.own_sovereign_power_available {
            if let Some(sov) = catalog.get_sovereign(&me.sovereign_id) {
                if me.current_energy >= sov.power_cost {
                    if Self::needs_explicit_target(sov.power_target) {
                        for t in Self::legal_spell_targets(me_id, view, sov.power_target) {
                            cmds.push(RuleCommand::UseSovereignPower {
                                target: Some(t),
                                choose_option: Some(0),
                            });
                        }
                    } else {
                        cmds.push(RuleCommand::UseSovereignPower {
                            target: None,
                            choose_option: Some(0),
                        });
                    }
                }
            }
        }

        // 4. Legal Combat Attacks (strictly respecting Guard, Stealth, Frozen, Assault, Charge, DoubleAttack)
        let enemy_guards: Vec<TargetRef> = opp
            .board
            .iter()
            .filter(|c| c.has_keyword(Keyword::Guard) && !c.is_stealthed())
            .map(|c| TargetRef::Entity(c.instance_id))
            .collect();
        let all_attack_targets: Vec<TargetRef> = if !enemy_guards.is_empty() {
            enemy_guards
        } else {
            let mut ts: Vec<TargetRef> = opp
                .board
                .iter()
                .filter(|c| !c.is_stealthed())
                .map(|c| TargetRef::Entity(c.instance_id))
                .collect();
            ts.push(TargetRef::Sovereign(opp_id));
            ts
        };

        for c in &me.board {
            if c.attack <= 0 || c.is_frozen() {
                continue;
            }
            let max_atk = if c.has_keyword(Keyword::DoubleAttack) { 2 } else { 1 };
            if c.attacks_used_this_turn >= max_atk {
                continue;
            }
            let summoned_now = c.summoned_on_turn == view.turn_number;
            if summoned_now && !c.has_keyword(Keyword::Charge) && !c.has_keyword(Keyword::Assault) {
                continue;
            }
            for &t in &all_attack_targets {
                if summoned_now
                    && c.has_keyword(Keyword::Assault)
                    && !c.has_keyword(Keyword::Charge)
                    && matches!(t, TargetRef::Sovereign(_))
                {
                    continue;
                }
                cmds.push(RuleCommand::Attack {
                    attacker: TargetRef::Entity(c.instance_id),
                    target: t,
                });
            }
        }

        // Always allow ending turn
        cmds.push(RuleCommand::EndTurn);
        cmds
    }

    fn find_immediate_lethal(
        &self,
        view: &PlayerView,
        candidates: &[RuleCommand],
        catalog: &CardCatalog,
    ) -> Option<RuleCommand> {
        let opp_id: PlayerId = if view.viewer == 0 { 1 } else { 0 };
        let opp = &view.players[opp_id as usize];
        let opp_eff_hp = opp.health + opp.armor;

        // 1. Direct lethal spell targeting enemy Sovereign
        for cmd in candidates {
            if let RuleCommand::PlayCard {
                card_instance_id,
                target: Some(TargetRef::Sovereign(pid)),
                ..
            } = cmd
            {
                if *pid == opp_id {
                    if let Some(c) = view.own_hand.iter().find(|h| h.instance_id == *card_instance_id) {
                        if let Ok(def) = catalog.get_card(&c.def_id) {
                            let dmg: i32 = def
                                .effects
                                .iter()
                                .filter_map(|e| match e.op {
                                    RuleOp::DealDamage { amount, .. } => Some(amount),
                                    _ => None,
                                })
                                .sum();
                            if dmg >= opp_eff_hp {
                                return Some(cmd.clone());
                            }
                        }
                    }
                }
            }
        }

        // 2. Total unblocked face attack damage >= enemy effective HP
        let face_attacks: Vec<(&RuleCommand, i32)> = candidates
            .iter()
            .filter_map(|cmd| {
                if let RuleCommand::Attack {
                    attacker: TargetRef::Entity(aid),
                    target: TargetRef::Sovereign(pid),
                } = cmd
                {
                    if *pid == opp_id {
                        let atk = view.players[view.viewer as usize]
                            .board
                            .iter()
                            .find(|c| c.instance_id == *aid)
                            .map(|c| c.attack)
                            .unwrap_or(0);
                        return Some((cmd, atk));
                    }
                }
                None
            })
            .collect();
        let total_face: i32 = face_attacks.iter().map(|(_, a)| *a).sum();
        if total_face >= opp_eff_hp {
            return face_attacks
                .into_iter()
                .max_by_key(|(_, a)| *a)
                .map(|(c, _)| c.clone());
        }
        None
    }

    fn score_command_heuristic(
        &self,
        view: &PlayerView,
        cmd: &RuleCommand,
        catalog: &CardCatalog,
        ruleset: &RulesetConfig,
    ) -> i32 {
        let me_id = view.viewer;
        let opp_id: PlayerId = if me_id == 0 { 1 } else { 0 };
        let me = &view.players[me_id as usize];
        let opp = &view.players[opp_id as usize];

        let wants_reaction_reserve = self.difficulty >= BotDifficulty::Hard
            && view.own_hand.iter().any(|c| {
                catalog
                    .cards
                    .get(&c.def_id)
                    .is_some_and(|d| d.card_type == CardType::Reaction && d.cost <= ruleset.max_reaction_reserve)
            });

        match cmd {
            RuleCommand::EndTurn => {
                if wants_reaction_reserve && me.current_energy > 0 && me.current_energy <= ruleset.max_reaction_reserve {
                    18
                } else {
                    0
                }
            }
            RuleCommand::UseInitiativeToken => {
                // Only spend token if it unlocks a playable card right now!
                let unlocks = view.own_hand.iter().any(|c| {
                    c.cost == me.current_energy + 1
                        && catalog
                            .cards
                            .get(&c.def_id)
                            .is_some_and(|d| d.card_type != CardType::Reaction)
                });
                if unlocks { 55 } else { -20 }
            }
            RuleCommand::PlayCard {
                card_instance_id,
                target,
                ..
            } => {
                let Some(card) = view.own_hand.iter().find(|c| c.instance_id == *card_instance_id) else {
                    return -100;
                };
                let Ok(def) = catalog.get_card(&card.def_id) else {
                    return -100;
                };
                let mut s = (def.cost as i32) * 14 + 25;
                match def.card_type {
                    CardType::Creature => {
                        s += def.attack * 6 + def.health * 5;
                        if def.keywords.contains(&Keyword::Guard) {
                            s += 14;
                        }
                        if def.keywords.contains(&Keyword::Shield) {
                            s += 14;
                        }
                    }
                    CardType::Spell => {
                        if let Some(TargetRef::Entity(tid)) = target {
                            if let Some(ec) = opp.board.iter().find(|c| c.instance_id == *tid) {
                                s += Self::creature_value(ec) / 2;
                            } else if let Some(fc) = me.board.iter().find(|c| c.instance_id == *tid) {
                                // Only heal/buff damaged or friendly targets
                                let is_damage_spell = def
                                    .effects
                                    .iter()
                                    .any(|e| matches!(e.op, RuleOp::DealDamage { .. } | RuleOp::Destroy | RuleOp::Exile | RuleOp::Silence));
                                if is_damage_spell {
                                    s -= 250; // Never nuke own creature!
                                } else {
                                    s += (fc.max_health - fc.health) * 10;
                                }
                            }
                        } else if let Some(TargetRef::Sovereign(pid)) = target {
                            let is_dmg = def
                                .effects
                                .iter()
                                .any(|e| matches!(e.op, RuleOp::DealDamage { .. }));
                            if is_dmg && *pid == me_id {
                                s -= 400;
                            } else if is_dmg && *pid == opp_id {
                                s += 30;
                            }
                        }
                    }
                    CardType::Weapon => s += def.attack * (def.durability as i32) * 10,
                    _ => {}
                }
                if wants_reaction_reserve && me.current_energy.saturating_sub(card.cost) == 0 && me.board.len() >= opp.board.len() {
                    s -= 14;
                }
                s
            }
            RuleCommand::UseSovereignPower { target, .. } => {
                let mut s = 22;
                if let Some(TargetRef::Sovereign(pid)) = target {
                    if *pid == me_id && me.health == me.max_health {
                        s = -5; // Don't waste heal at full HP
                    }
                }
                s
            }
            RuleCommand::Attack { attacker, target } => {
                let TargetRef::Entity(aid) = attacker else {
                    return 15;
                };
                let Some(atk_c) = me.board.iter().find(|c| c.instance_id == *aid) else {
                    return -100;
                };
                match target {
                    TargetRef::Sovereign(pid) if *pid == opp_id => {
                        let mut s = 35 + atk_c.attack * 12;
                        if opp.health <= atk_c.attack * 2 {
                            s += 45;
                        }
                        s
                    }
                    TargetRef::Entity(tid) => {
                        let Some(def_c) = opp.board.iter().find(|c| c.instance_id == *tid) else {
                            return -100;
                        };
                        let kills_def = !def_c.has_shield()
                            && (atk_c.attack >= def_c.health || atk_c.has_keyword(Keyword::Poison));
                        let atk_dies = !atk_c.has_shield()
                            && (def_c.attack >= atk_c.health || (def_c.has_keyword(Keyword::Poison) && def_c.attack > 0));
                        let mut s = 20;
                        if def_c.has_shield() {
                            // Prefer popping Shield with smallest attacker!
                            s += 30 - atk_c.attack * 4;
                        } else if kills_def && !atk_dies {
                            s += 70 + Self::creature_value(def_c) / 2;
                        } else if kills_def && atk_dies {
                            s += 25 + (Self::creature_value(def_c) - Self::creature_value(atk_c)) / 2;
                        } else if !kills_def && atk_dies {
                            s -= 45; // Bad suicide trade
                        } else {
                            s += 12;
                        }
                        if def_c.has_keyword(Keyword::Guard) || def_c.has_keyword(Keyword::Poison) || def_c.has_keyword(Keyword::Drain) {
                            s += 18;
                        }
                        s
                    }
                    _ => -100,
                }
            }
            _ => -10,
        }
    }

    /// Multi-step lookahead search using a shadow `RuleEngine` built strictly from `PlayerView`
    /// (zero access to opponent's hidden hand, traps, or deck!).
    fn search_best_command(
        &self,
        view: &PlayerView,
        candidates: &[RuleCommand],
        catalog: &CardCatalog,
        ruleset: &RulesetConfig,
        max_depth: usize,
    ) -> Option<RuleCommand> {
        let base_shadow = Self::build_shadow_engine_from_view(view, catalog, ruleset)?;
        let mut best_score = i32::MIN;
        let mut best_cmd = None;

        // Pre-rank with heuristic and explore top 6 branches (beam search) for <5ms latency!
        let mut ranked: Vec<(i32, &RuleCommand)> = candidates
            .iter()
            .map(|c| (self.score_command_heuristic(view, c, catalog, ruleset), c))
            .collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0));

        for (_, cmd) in ranked.into_iter().take(6) {
            let mut sim = base_shadow.clone();
            let env = RuleCommandEnvelope {
                command_id: format!("sim_0_{}", sim.state.state_version),
                match_id: sim.state.match_id.clone(),
                expected_state_version: None,
                actor: view.viewer,
                command: cmd.clone(),
            };
            if sim.apply_command(env).is_err() {
                continue;
            }
            let val = if matches!(cmd, RuleCommand::EndTurn) || max_depth <= 1 || sim.state.active_player != view.viewer {
                Self::evaluate_view(&sim.state.project_for_player(view.viewer))
            } else {
                self.beam_value(&sim, view.viewer, catalog, ruleset, max_depth - 1)
            };
            if val > best_score {
                best_score = val;
                best_cmd = Some(cmd.clone());
            }
        }
        best_cmd
    }

    fn beam_value(
        &self,
        engine: &RuleEngine,
        viewer: PlayerId,
        catalog: &CardCatalog,
        ruleset: &RulesetConfig,
        depth: usize,
    ) -> i32 {
        let view = engine.state.project_for_player(viewer);
        let cur_eval = Self::evaluate_view(&view);
        if depth == 0 || view.active_player != viewer || view.status != MatchStatus::InProgress || view.reaction_prompt.is_some() {
            return cur_eval;
        }
        let next_cmds = Self::generate_legal_commands(&view, catalog, ruleset);
        let mut ranked: Vec<(i32, RuleCommand)> = next_cmds
            .into_iter()
            .map(|c| (self.score_command_heuristic(&view, &c, catalog, ruleset), c))
            .collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0));

        let mut best = cur_eval;
        for (_, c) in ranked.into_iter().take(3) {
            if matches!(c, RuleCommand::EndTurn) {
                continue;
            }
            let mut sim = engine.clone();
            let env = RuleCommandEnvelope {
                command_id: format!("sim_d{depth}_{}", sim.state.state_version),
                match_id: sim.state.match_id.clone(),
                expected_state_version: None,
                actor: viewer,
                command: c,
            };
            if sim.apply_command(env).is_ok() {
                let v = self.beam_value(&sim, viewer, catalog, ruleset, depth - 1);
                if v > best {
                    best = v;
                }
            }
        }
        best
    }

    /// Reconstructs a self-contained shadow `RuleEngine` containing ONLY information legally present in `PlayerView`.
    fn build_shadow_engine_from_view(
        view: &PlayerView,
        catalog: &CardCatalog,
        ruleset: &RulesetConfig,
    ) -> Option<RuleEngine> {
        let mut eng = RuleEngine::new_match(
            view.match_id.clone(),
            ruleset.clone(),
            catalog.clone(),
            1337,
            view.players[0].sovereign_id.clone(),
            vec![],
            view.players[1].sovereign_id.clone(),
            vec![],
        )
        .ok()?;

        eng.state.status = view.status.clone();
        eng.state.turn_number = view.turn_number;
        eng.state.active_player = view.active_player;
        eng.state.global_territory = view.global_territory.clone();
        eng.state.next_entity_id = 10_000;

        for pi in 0..2 {
            let src = &view.players[pi];
            let dst = &mut eng.state.players[pi];
            dst.health = src.health;
            dst.max_health = src.max_health;
            dst.armor = src.armor;
            dst.natural_energy = src.natural_energy;
            dst.current_energy = src.current_energy;
            dst.reaction_reserve = src.reaction_reserve;
            dst.board = src.board.clone();
            dst.graveyard = src.graveyard.clone();
            dst.exile = src.exile.clone();
            dst.weapon = src.weapon.clone();
            dst.artifacts = src.artifacts.clone();
            dst.sovereign_statuses = src.sovereign_statuses.clone();
            dst.mulligan_done = true;
            if pi == view.viewer as usize {
                dst.hand = view.own_hand.clone();
                dst.traps = view.own_traps.clone();
                dst.has_initiative_token = view.own_has_initiative_token;
                dst.sovereign_power_used_this_turn = !view.own_sovereign_power_available;
            }
        }
        Some(eng)
    }

    fn needs_explicit_target(filter: TargetFilter) -> bool {
        matches!(
            filter,
            TargetFilter::AnyCharacter
                | TargetFilter::AnyEnemy
                | TargetFilter::AnyAlly
                | TargetFilter::AnyCreature
                | TargetFilter::EnemyCreature
                | TargetFilter::FriendlyCreature
        )
    }

    fn legal_spell_targets(
        me_id: PlayerId,
        view: &PlayerView,
        filter: TargetFilter,
    ) -> Vec<TargetRef> {
        let opp_id: PlayerId = if me_id == 0 { 1 } else { 0 };
        let me = &view.players[me_id as usize];
        let opp = &view.players[opp_id as usize];
        let mut out = Vec::new();
        match filter {
            TargetFilter::EnemyCreature => {
                for c in &opp.board {
                    if !c.is_stealthed() {
                        out.push(TargetRef::Entity(c.instance_id));
                    }
                }
            }
            TargetFilter::FriendlyCreature => {
                for c in &me.board {
                    out.push(TargetRef::Entity(c.instance_id));
                }
            }
            TargetFilter::AnyCreature => {
                for c in &opp.board {
                    if !c.is_stealthed() {
                        out.push(TargetRef::Entity(c.instance_id));
                    }
                }
                for c in &me.board {
                    out.push(TargetRef::Entity(c.instance_id));
                }
            }
            TargetFilter::AnyEnemy => {
                for c in &opp.board {
                    if !c.is_stealthed() {
                        out.push(TargetRef::Entity(c.instance_id));
                    }
                }
                out.push(TargetRef::Sovereign(opp_id));
            }
            TargetFilter::AnyAlly => {
                for c in &me.board {
                    out.push(TargetRef::Entity(c.instance_id));
                }
                out.push(TargetRef::Sovereign(me_id));
            }
            TargetFilter::AnyCharacter => {
                for c in &opp.board {
                    if !c.is_stealthed() {
                        out.push(TargetRef::Entity(c.instance_id));
                    }
                }
                out.push(TargetRef::Sovereign(opp_id));
                for c in &me.board {
                    out.push(TargetRef::Entity(c.instance_id));
                }
                out.push(TargetRef::Sovereign(me_id));
            }
            _ => {}
        }
        out
    }
}
