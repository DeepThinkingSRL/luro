//! Formal 6-phase deterministic rule engine implementing all 26 atomic operations,
//! tactical reaction windows, simultaneous combat, idempotency, and replay verification.

use crate::catalog::{CardCatalog, CardDefinition, RuleOp};
use crate::commands::{MatchReplay, RuleCommand, RuleCommandEnvelope, RuleEvent, RuleEventKind};
use crate::rng::DeterministicRng;
use crate::state::{
    CardInstance, MatchOutcome, MatchState, MatchStatus, PendingAction, PlayerState,
    ReactionWindow, ScheduledEffect, WeaponState,
};
use crate::types::{
    CardDefId, CardType, EntityInstanceId, Keyword, PlayerId, ReactionTrigger, RuleError,
    RulesetConfig, StatusKind, TargetFilter, TargetRef, TriggerKind, UsageScope,
};
use std::collections::BTreeMap;

/// Authoritative deterministic rules engine instance (owns `MatchState` + `CardCatalog` + `MatchReplay`).
#[derive(Debug, Clone)]
pub struct RuleEngine {
    pub state: MatchState,
    pub catalog: CardCatalog,
    pub replay: MatchReplay,
}

impl RuleEngine {
    /// Creates and initializes a new 2-player match in `MatchStatus::Mulligan`.
    #[allow(clippy::too_many_arguments)]
    pub fn new_match(
        match_id: impl Into<String>,
        ruleset: RulesetConfig,
        catalog: CardCatalog,
        seed: u64,
        p0_sovereign: impl Into<String>,
        p0_deck_ids: Vec<CardDefId>,
        p1_sovereign: impl Into<String>,
        p1_deck_ids: Vec<CardDefId>,
    ) -> Result<Self, RuleError> {
        catalog.validate()?;
        for id in p0_deck_ids.iter().chain(p1_deck_ids.iter()) {
            let _ = catalog.get_card(id)?;
        }

        let match_id_s = match_id.into();
        let p0_sov = p0_sovereign.into();
        let p1_sov = p1_sovereign.into();
        let seed_commitment = DeterministicRng::seed_commitment_hex(seed, &match_id_s);
        let mut rng = DeterministicRng::from_seed(seed);
        let mut next_entity_id: EntityInstanceId = 1;

        let build_deck = |owner: PlayerId,
                          ids: &[CardDefId],
                          next_id: &mut EntityInstanceId,
                          rng: &mut DeterministicRng|
         -> Result<Vec<CardInstance>, RuleError> {
            let mut deck = Vec::with_capacity(ids.len());
            for id in ids {
                let def = catalog.get_card(id)?;
                let inst = instantiate_card(def, owner, *next_id, 0);
                *next_id += 1;
                deck.push(inst);
            }
            rng.shuffle(&mut deck);
            Ok(deck)
        };

        let p0_deck = build_deck(0, &p0_deck_ids, &mut next_entity_id, &mut rng)?;
        let p1_deck = build_deck(1, &p1_deck_ids, &mut next_entity_id, &mut rng)?;

        let mut p0 = new_player_state(0, &p0_sov, ruleset.starting_health, p0_deck, false);
        let mut p1 = new_player_state(
            1,
            &p1_sov,
            ruleset.starting_health,
            p1_deck,
            ruleset.second_player_initiative_token,
        );

        // Deal opening hands for Mulligan
        for _ in 0..ruleset.starting_hand_first {
            if let Some(c) = p0.deck.pop() {
                p0.hand.push(c);
            }
        }
        for _ in 0..ruleset.starting_hand_second {
            if let Some(c) = p1.deck.pop() {
                p1.hand.push(c);
            }
        }

        let state = MatchState {
            match_id: match_id_s.clone(),
            ruleset: ruleset.clone(),
            catalog_version: catalog.catalog_version,
            state_version: 0,
            event_seq: 0,
            turn_number: 0,
            active_player: 0,
            status: MatchStatus::Mulligan,
            players: vec![p0, p1],
            global_territory: None,
            reaction_window: None,
            scheduled_effects: Vec::new(),
            next_entity_id,
            seed_commitment: seed_commitment.clone(),
            rng,
            processed_commands: BTreeMap::new(),
        };

        let replay = MatchReplay {
            match_id: match_id_s,
            ruleset,
            catalog_version: catalog.catalog_version,
            seed,
            seed_commitment,
            player_sovereigns: [p0_sov, p1_sov],
            initial_decks: [p0_deck_ids, p1_deck_ids],
            commands: Vec::new(),
            events: Vec::new(),
            outcome: None,
        };

        let mut engine = Self {
            state,
            catalog,
            replay,
        };
        let mut init_events = Vec::new();
        engine.emit(
            &mut init_events,
            RuleEventKind::MatchStarted {
                starting_player: 0,
                seed_commitment: engine.state.seed_commitment.clone(),
            },
        )?;
        engine.replay.events.extend(init_events);
        Ok(engine)
    }

    /// Replays a recorded `MatchReplay` from scratch to verify bit-for-bit determinism.
    pub fn replay_from_scratch(
        replay: &MatchReplay,
        catalog: &CardCatalog,
    ) -> Result<Self, RuleError> {
        let mut engine = Self::new_match(
            replay.match_id.clone(),
            replay.ruleset.clone(),
            catalog.clone(),
            replay.seed,
            replay.player_sovereigns[0].clone(),
            replay.initial_decks[0].clone(),
            replay.player_sovereigns[1].clone(),
            replay.initial_decks[1].clone(),
        )?;
        for cmd in &replay.commands {
            engine.apply_command(cmd.clone())?;
        }
        Ok(engine)
    }

    /// Executes an authoritative player command following the formal 6-phase resolution pipeline.
    pub fn apply_command(
        &mut self,
        env: RuleCommandEnvelope,
    ) -> Result<Vec<RuleEvent>, RuleError> {
        if env.match_id != self.state.match_id {
            return Err(RuleError::IllegalAction(format!(
                "command match_id '{}' does not match '{}'",
                env.match_id, self.state.match_id
            )));
        }
        // Idempotency: duplicate command_id returns the previously emitted events without mutating state.
        if let Some(&(start, end)) = self.state.processed_commands.get(&env.command_id) {
            return Ok(self.replay.events[start..end].to_vec());
        }
        if let Some(expected) = env.expected_state_version {
            if expected != self.state.state_version {
                return Err(RuleError::StateVersionMismatch {
                    expected,
                    actual: self.state.state_version,
                });
            }
        }
        if matches!(self.state.status, MatchStatus::Finished(_)) {
            return Err(RuleError::InvalidPhase("match already finished".into()));
        }
        if (env.actor as usize) >= self.state.players.len() {
            return Err(RuleError::IllegalAction("invalid actor id".into()));
        }

        // Snapshot state for atomic rollback if an internal safety limit or error triggers mid-command.
        let backup_state = self.state.clone();
        let mut events = Vec::new();

        let res = self.execute_command_inner(&env, &mut events);
        if let Err(err) = res {
            self.state = backup_state;
            return Err(err);
        }

        self.state.state_version += 1;
        let start = self.replay.events.len();
        self.replay.events.extend(events.clone());
        let end = self.replay.events.len();
        self.state
            .processed_commands
            .insert(env.command_id.clone(), (start, end));
        self.replay.commands.push(env);
        if let MatchStatus::Finished(outcome) = &self.state.status {
            self.replay.outcome = Some(outcome.clone());
        }

        Ok(events)
    }

    fn execute_command_inner(
        &mut self,
        env: &RuleCommandEnvelope,
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        let actor = env.actor;
        match &env.command {
            RuleCommand::Concede => {
                let winner = opponent_of(actor);
                self.finish_match(
                    events,
                    MatchOutcome::Winner {
                        player: winner,
                        reason: "concede".into(),
                    },
                )?;
                return Ok(());
            }
            RuleCommand::SubmitMulligan {
                replace_instance_ids,
            } => {
                if self.state.status != MatchStatus::Mulligan {
                    return Err(RuleError::InvalidPhase("not in mulligan phase".into()));
                }
                self.handle_mulligan(actor, replace_instance_ids, events)?;
                return Ok(());
            }
            _ => {}
        }

        if self.state.status != MatchStatus::InProgress {
            return Err(RuleError::InvalidPhase("mulligan not complete".into()));
        }

        // If a ReactionWindow is open, ONLY RespondReaction or PassReaction from responder is legal.
        if let Some(rw) = &self.state.reaction_window {
            let responder = rw.responder;
            match &env.command {
                RuleCommand::RespondReaction { card_instance_id } => {
                    if actor != responder {
                        return Err(RuleError::NotYourTurn(actor));
                    }
                    self.handle_respond_reaction(actor, *card_instance_id, events)?;
                    return Ok(());
                }
                RuleCommand::PassReaction => {
                    if actor != responder {
                        return Err(RuleError::NotYourTurn(actor));
                    }
                    self.handle_pass_reaction(actor, events)?;
                    return Ok(());
                }
                _ => {
                    return Err(RuleError::InvalidPhase(
                        "reaction window is open; must RespondReaction or PassReaction".into(),
                    ));
                }
            }
        }

        // Normal turn actions require active player priority.
        if actor != self.state.active_player {
            return Err(RuleError::NotYourTurn(actor));
        }

        match &env.command {
            RuleCommand::PlayCard {
                card_instance_id,
                board_position,
                target,
                choose_option,
            } => {
                self.handle_play_card(
                    actor,
                    *card_instance_id,
                    *board_position,
                    *target,
                    *choose_option,
                    events,
                )?;
            }
            RuleCommand::Attack { attacker, target } => {
                self.handle_attack(actor, *attacker, *target, events)?;
            }
            RuleCommand::UseSovereignPower {
                target,
                choose_option,
            } => {
                self.handle_sovereign_power(actor, *target, *choose_option, events)?;
            }
            RuleCommand::ReorganizeHand { card_instance_id } => {
                self.handle_reorganize_hand(actor, *card_instance_id, events)?;
            }
            RuleCommand::UseInitiativeToken => {
                self.handle_initiative_token(actor, events)?;
            }
            RuleCommand::EndTurn => {
                self.handle_end_turn(actor, events)?;
            }
            RuleCommand::RespondReaction { .. } | RuleCommand::PassReaction => {
                return Err(RuleError::InvalidPhase("no reaction window is open".into()));
            }
            RuleCommand::SubmitMulligan { .. } | RuleCommand::Concede => unreachable!(),
        }

        self.check_win_conditions(events)?;
        Ok(())
    }

    // ------------------------------------------------------------------------
    // Mulligan & Turn Lifecycle
    // ------------------------------------------------------------------------

    fn handle_mulligan(
        &mut self,
        actor: PlayerId,
        replace_ids: &[EntityInstanceId],
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        let p = &mut self.state.players[actor as usize];
        if p.mulligan_done {
            return Err(RuleError::IllegalAction("mulligan already submitted".into()));
        }
        let mut returned = Vec::new();
        for rid in replace_ids {
            let pos = p
                .hand
                .iter()
                .position(|c| c.instance_id == *rid)
                .ok_or(RuleError::UnknownEntity(*rid))?;
            returned.push(p.hand.remove(pos));
        }
        let replaced_count = returned.len();
        // Draw replacements BEFORE shuffling returned cards back so replacements are guaranteed different!
        for _ in 0..replaced_count {
            if let Some(c) = p.deck.pop() {
                p.hand.push(c);
            }
        }
        p.deck.extend(returned);
        self.state.rng.shuffle(&mut p.deck);
        p.mulligan_done = true;

        self.emit(
            events,
            RuleEventKind::MulliganCompleted {
                player: actor,
                replaced_count,
            },
        )?;

        if self.state.players.iter().all(|pl| pl.mulligan_done) {
            self.state.status = MatchStatus::InProgress;
            self.start_turn(0, events)?;
        }
        Ok(())
    }

    fn start_turn(
        &mut self,
        player: PlayerId,
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        self.state.turn_number += 1;
        if self.state.turn_number > self.state.ruleset.max_total_turns {
            self.finish_match(
                events,
                MatchOutcome::Draw {
                    reason: "turn_limit_reached".into(),
                },
            )?;
            return Ok(());
        }
        self.state.active_player = player;
        let max_nat = self.state.ruleset.max_natural_energy;
        let enemy = opponent_of(player);

        // Enemy's reaction count resets for this new turn; active player loses unspent reaction reserve.
        self.state.players[enemy as usize].reactions_used_this_enemy_turn = 0;

        let (nat_e, cur_e, own_turn) = {
            let p = &mut self.state.players[player as usize];
            p.own_turns_taken += 1;
            p.reaction_reserve = 0;
            p.sovereign_power_used_this_turn = false;
            p.sovereign_attacks_this_turn = 0;
            p.natural_energy = (p.natural_energy + 1).min(max_nat);
            p.current_energy = p.natural_energy;
            for c in &mut p.board {
                c.attacks_used_this_turn = 0;
                c.effect_uses_turn.clear();
                // Tick timed Frozen/Immune/Sealed statuses down on own turn start
                tick_turn_start_statuses(&mut c.statuses, &mut c.keywords);
            }
            (p.natural_energy, p.current_energy, p.own_turns_taken)
        };

        self.emit(
            events,
            RuleEventKind::TurnStarted {
                turn_number: self.state.turn_number,
                player,
                natural_energy: nat_e,
                current_energy: cur_e,
            },
        )?;

        // Fire scheduled delayed effects (Rituals / Channeling)
        let mut due = Vec::new();
        let mut remaining = Vec::new();
        for se in self.state.scheduled_effects.drain(..) {
            if se.owner == player && se.fire_on_own_turn <= own_turn {
                due.push(se);
            } else {
                remaining.push(se);
            }
        }
        self.state.scheduled_effects = remaining;
        for se in due {
            let targets = se.target.into_iter().collect::<Vec<_>>();
            self.apply_op(se.owner, None, &se.op, &targets, None, 0, events)?;
        }

        // Regeneration & OnTurnStart triggers on own creatures
        let board_ids: Vec<EntityInstanceId> = self.state.players[player as usize]
            .board
            .iter()
            .map(|c| c.instance_id)
            .collect();
        for cid in board_ids {
            let regen_amt = self
                .find_creature(cid)
                .map(|(_, c)| {
                    c.statuses
                        .iter()
                        .filter_map(|s| match s {
                            StatusKind::Regeneration { amount } => Some(*amount),
                            _ => None,
                        })
                        .sum::<i32>()
                        + if c.has_keyword(Keyword::Regeneration) { 2 } else { 0 }
                })
                .unwrap_or(0);
            if regen_amt > 0 {
                self.heal_target(TargetRef::Entity(cid), regen_amt, events)?;
            }
            self.fire_entity_triggers(cid, TriggerKind::OnTurnStart, None, 0, events)?;
        }

        // Draw 1 card at start of turn
        self.draw_cards(player, 1, events)?;
        self.process_deaths_and_triggers(0, events)?;
        self.check_win_conditions(events)?;
        Ok(())
    }

    fn handle_end_turn(
        &mut self,
        actor: PlayerId,
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        // OnTurnEnd triggers & Burn / Bleed / Curse ticks
        let board_ids: Vec<EntityInstanceId> = self.state.players[actor as usize]
            .board
            .iter()
            .map(|c| c.instance_id)
            .collect();
        for cid in board_ids {
            self.fire_entity_triggers(cid, TriggerKind::OnTurnEnd, None, 0, events)?;
            let dot_damage = self.tick_turn_end_dot(cid);
            if dot_damage > 0 {
                self.deal_damage(None, TargetRef::Entity(cid), dot_damage, false, 0, events)?;
            }
        }
        self.process_deaths_and_triggers(0, events)?;
        self.check_win_conditions(events)?;
        if matches!(self.state.status, MatchStatus::Finished(_)) {
            return Ok(());
        }

        // Convert up to max_reaction_reserve unspent energy into reaction reserve!
        let max_res = self.state.ruleset.max_reaction_reserve;
        let saved = {
            let p = &mut self.state.players[actor as usize];
            let s = p.current_energy.min(max_res);
            p.reaction_reserve = s;
            p.current_energy = 0;
            s
        };
        self.emit(
            events,
            RuleEventKind::TurnEnded {
                player: actor,
                reaction_reserve_saved: saved,
            },
        )?;

        let next = opponent_of(actor);
        self.start_turn(next, events)?;
        Ok(())
    }

    // ------------------------------------------------------------------------
    // Playing Cards, Sovereign Power, Initiative Token & Reorganize
    // ------------------------------------------------------------------------

    fn effective_card_cost(&self, player: PlayerId, card: &CardInstance, def: &CardDefinition) -> u32 {
        let mut cost = card.cost as i32;
        for &(delta, kind_opt) in &self.state.players[player as usize].next_card_cost_mods {
            if kind_opt.is_none() || kind_opt == Some(def.card_type) {
                cost += delta;
            }
        }
        cost.max(0) as u32
    }

    fn consume_matching_cost_mods(&mut self, player: PlayerId, card_type: CardType) {
        self.state.players[player as usize]
            .next_card_cost_mods
            .retain(|&(_, kind_opt)| !(kind_opt.is_none() || kind_opt == Some(card_type)));
    }

    fn handle_play_card(
        &mut self,
        actor: PlayerId,
        card_instance_id: EntityInstanceId,
        board_position: Option<usize>,
        target: Option<TargetRef>,
        choose_option: Option<usize>,
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        let hand_pos = self.state.players[actor as usize]
            .hand
            .iter()
            .position(|c| c.instance_id == card_instance_id)
            .ok_or(RuleError::UnknownEntity(card_instance_id))?;
        let card_snapshot = self.state.players[actor as usize].hand[hand_pos].clone();
        let def = self.catalog.get_card(&card_snapshot.def_id)?.clone();

        if def.card_type == CardType::Reaction {
            return Err(RuleError::IllegalAction(
                "reaction cards can only be played during an open reaction window".into(),
            ));
        }

        // Phase 1: Validate energy, slots, and target legality
        let cost = self.effective_card_cost(actor, &card_snapshot, &def);
        let avail = self.state.players[actor as usize].current_energy;
        if avail < cost {
            return Err(RuleError::InsufficientEnergy {
                required: cost,
                available: avail,
            });
        }
        if def.card_type == CardType::Creature {
            let max_slots = self.state.ruleset.max_board_slots;
            let cur_len = self.state.players[actor as usize].board.len();
            if cur_len >= max_slots {
                return Err(RuleError::BoardFull(max_slots));
            }
            if let Some(pos) = board_position {
                if pos > cur_len {
                    return Err(RuleError::InvalidBoardPosition(pos));
                }
            }
        }
        if def.card_type == CardType::Artifact
            && self.state.players[actor as usize].artifacts.len() >= self.state.ruleset.max_artifacts
        {
            return Err(RuleError::IllegalAction("artifact slots full".into()));
        }
        if def.card_type == CardType::Trap
            && self.state.players[actor as usize].traps.len() >= self.state.ruleset.max_traps
        {
            return Err(RuleError::IllegalAction("trap slots full".into()));
        }

        if requires_explicit_target(def.play_target) {
            let t = target.ok_or_else(|| RuleError::InvalidTarget("target required".into()))?;
            self.validate_target(actor, def.play_target, t, false)?;
        }

        // Phase 2: Pay cost & remove card from hand
        self.state.players[actor as usize].current_energy -= cost;
        self.consume_matching_cost_mods(actor, def.card_type);
        let mut card = self.state.players[actor as usize].hand.remove(hand_pos);
        card.summoned_on_turn = self.state.turn_number;

        self.emit(
            events,
            RuleEventKind::CardPlayed {
                player: actor,
                instance_id: card.instance_id,
                def_id: card.def_id.clone(),
                energy_spent: cost,
            },
        )?;

        match def.card_type {
            CardType::Creature => {
                let slot = board_position.unwrap_or(self.state.players[actor as usize].board.len());
                let cid = card.instance_id;
                let def_id = card.def_id.clone();
                self.state.players[actor as usize].board.insert(slot, card);
                self.emit(
                    events,
                    RuleEventKind::CreatureSummoned {
                        player: actor,
                        instance_id: cid,
                        def_id,
                        slot_index: slot,
                    },
                )?;
                self.fire_entity_triggers(cid, TriggerKind::OnPlay, target, 0, events)?;
                self.fire_entity_triggers(cid, TriggerKind::OnSummon, target, 0, events)?;
                self.process_deaths_and_triggers(0, events)?;
            }
            CardType::Spell | CardType::Ritual | CardType::Enchantment => {
                let pending = PendingAction::SpellCast {
                    caster: actor,
                    card,
                    target,
                    choose_option,
                    damage_prevention: 0,
                    redirected_target: None,
                };
                // Phase 3: Check tactical reaction window for defender
                let trig = if target.is_some_and(|t| self.is_friendly_to(opponent_of(actor), t)) {
                    ReactionTrigger::AllyTargeted
                } else {
                    ReactionTrigger::SpellCast
                };
                if !self.try_open_reaction_window(opponent_of(actor), trig, pending.clone(), events)? {
                    self.resolve_pending_action(pending, events)?;
                }
            }
            CardType::Weapon => {
                let w = WeaponState {
                    def_id: def.id.clone(),
                    attack: def.attack,
                    durability: def.durability.max(1),
                };
                self.state.players[actor as usize].weapon = Some(w.clone());
                self.emit(
                    events,
                    RuleEventKind::WeaponEquipped {
                        player: actor,
                        def_id: w.def_id,
                        attack: w.attack,
                        durability: w.durability,
                    },
                )?;
                self.state.players[actor as usize].graveyard.push(card);
            }
            CardType::Artifact | CardType::Relic => {
                self.state.players[actor as usize].artifacts.push(card);
            }
            CardType::Trap => {
                self.state.players[actor as usize].traps.push(card);
            }
            CardType::Territory => {
                self.state.global_territory = Some(card);
            }
            CardType::Quest | CardType::Transformation => {
                for eff in &def.effects {
                    if eff.trigger == TriggerKind::OnPlay {
                        let resolved = self.resolve_targets(actor, None, eff.target, target);
                        self.apply_op(actor, None, &eff.op, &resolved, choose_option, 0, events)?;
                    }
                }
                self.state.players[actor as usize].graveyard.push(card);
                self.process_deaths_and_triggers(0, events)?;
            }
            CardType::Reaction => unreachable!(),
        }
        Ok(())
    }

    fn handle_sovereign_power(
        &mut self,
        actor: PlayerId,
        target: Option<TargetRef>,
        choose_option: Option<usize>,
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        let (sov_id, used, avail) = {
            let p = &self.state.players[actor as usize];
            (p.sovereign_id.clone(), p.sovereign_power_used_this_turn, p.current_energy)
        };
        if used {
            return Err(RuleError::IllegalAction(
                "sovereign power already used this turn".into(),
            ));
        }
        let sov = self
            .catalog
            .get_sovereign(&sov_id)
            .ok_or_else(|| RuleError::IllegalAction(format!("unknown sovereign '{sov_id}'")))?
            .clone();
        if avail < sov.power_cost {
            return Err(RuleError::InsufficientEnergy {
                required: sov.power_cost,
                available: avail,
            });
        }
        if requires_explicit_target(sov.power_target) {
            let t = target.ok_or_else(|| RuleError::InvalidTarget("target required".into()))?;
            self.validate_target(actor, sov.power_target, t, false)?;
        }

        let p = &mut self.state.players[actor as usize];
        p.current_energy -= sov.power_cost;
        p.sovereign_power_used_this_turn = true;
        self.emit(
            events,
            RuleEventKind::SovereignPowerUsed {
                player: actor,
                sovereign_id: sov_id,
            },
        )?;

        let targets = self.resolve_targets(actor, None, sov.power_target, target);
        self.apply_op(actor, None, &sov.power_op, &targets, choose_option, 0, events)?;
        self.process_deaths_and_triggers(0, events)?;
        Ok(())
    }

    fn handle_reorganize_hand(
        &mut self,
        actor: PlayerId,
        card_instance_id: EntityInstanceId,
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        let cfg = self.state.ruleset.clone();
        if !cfg.allow_hand_reorganize {
            return Err(RuleError::IllegalAction("hand reorganization disabled".into()));
        }
        let p = &mut self.state.players[actor as usize];
        if p.used_reorganize {
            return Err(RuleError::IllegalAction(
                "hand reorganization already used this match".into(),
            ));
        }
        if p.own_turns_taken < cfg.reorganize_min_own_turn
            || p.own_turns_taken > cfg.reorganize_max_own_turn
        {
            return Err(RuleError::IllegalAction(
                "outside allowed own-turn range for hand reorganization".into(),
            ));
        }
        if p.current_energy < cfg.reorganize_energy_cost {
            return Err(RuleError::InsufficientEnergy {
                required: cfg.reorganize_energy_cost,
                available: p.current_energy,
            });
        }
        let pos = p
            .hand
            .iter()
            .position(|c| c.instance_id == card_instance_id)
            .ok_or(RuleError::UnknownEntity(card_instance_id))?;
        let card = p.hand.remove(pos);
        p.current_energy -= cfg.reorganize_energy_cost;
        p.used_reorganize = true;
        // Put chosen card on bottom of deck (index 0 since draw pops from top/end)
        p.deck.insert(0, card);
        self.draw_cards(actor, 1, events)?;
        Ok(())
    }

    fn handle_initiative_token(
        &mut self,
        actor: PlayerId,
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        let cap = self.state.ruleset.max_total_energy_cap;
        let (cur, nat, res) = {
            let p = &mut self.state.players[actor as usize];
            if !p.has_initiative_token {
                return Err(RuleError::IllegalAction("no initiative token available".into()));
            }
            p.has_initiative_token = false;
            p.current_energy = (p.current_energy + 1).min(cap);
            (p.current_energy, p.natural_energy, p.reaction_reserve)
        };
        self.emit(
            events,
            RuleEventKind::EnergyUpdated {
                player: actor,
                current_energy: cur,
                natural_energy: nat,
                reaction_reserve: res,
            },
        )?;
        Ok(())
    }

    // ------------------------------------------------------------------------
    // Combat & Tactical Reaction Windows
    // ------------------------------------------------------------------------

    fn handle_attack(
        &mut self,
        actor: PlayerId,
        attacker: TargetRef,
        target: TargetRef,
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        let enemy = opponent_of(actor);

        // Validate attacker legality
        match attacker {
            TargetRef::Entity(aid) => {
                let (owner, c) = self
                    .find_creature(aid)
                    .ok_or(RuleError::UnknownEntity(aid))?;
                if owner != actor {
                    return Err(RuleError::IllegalAction("cannot attack with enemy creature".into()));
                }
                if c.attack <= 0 {
                    return Err(RuleError::IllegalAction("attacker has 0 attack".into()));
                }
                if c.is_frozen() {
                    return Err(RuleError::IllegalAction("attacker is frozen".into()));
                }
                let max_attacks = if c.has_keyword(Keyword::DoubleAttack) { 2 } else { 1 };
                if c.attacks_used_this_turn >= max_attacks {
                    return Err(RuleError::IllegalAction("attacker has no attacks remaining".into()));
                }
                let summoned_now = c.summoned_on_turn == self.state.turn_number;
                if summoned_now {
                    if c.has_keyword(Keyword::Charge) {
                        // Can attack any target
                    } else if c.has_keyword(Keyword::Assault) {
                        if matches!(target, TargetRef::Sovereign(_)) {
                            return Err(RuleError::InvalidTarget(
                                "Assault creatures can only attack creatures on the turn summoned".into(),
                            ));
                        }
                    } else {
                        return Err(RuleError::IllegalAction("summoning sickness".into()));
                    }
                }
            }
            TargetRef::Sovereign(pid) => {
                if pid != actor {
                    return Err(RuleError::IllegalAction("cannot attack with enemy sovereign".into()));
                }
                let p = &self.state.players[actor as usize];
                let Some(w) = &p.weapon else {
                    return Err(RuleError::IllegalAction("sovereign has no weapon equipped".into()));
                };
                if w.attack <= 0 || w.durability == 0 || p.sovereign_attacks_this_turn >= 1 {
                    return Err(RuleError::IllegalAction("sovereign cannot attack right now".into()));
                }
            }
        }

        // Validate target legality (must be enemy, not Stealth, and must respect Guard!)
        self.validate_target(actor, TargetFilter::AnyEnemy, target, true)?;

        // Mark attack used & break Stealth on attacker
        match attacker {
            TargetRef::Entity(aid) => {
                if let Some((_, c)) = self.find_creature_mut(aid) {
                    c.attacks_used_this_turn += 1;
                    c.remove_stealth();
                }
            }
            TargetRef::Sovereign(pid) => {
                self.state.players[pid as usize].sovereign_attacks_this_turn += 1;
            }
        }

        self.emit(events, RuleEventKind::AttackDeclared { attacker, target })?;

        let pending = PendingAction::Attack {
            attacker_owner: actor,
            attacker,
            target,
            damage_prevention: 0,
            redirected_target: None,
        };
        if !self.try_open_reaction_window(enemy, ReactionTrigger::AttackDeclared, pending.clone(), events)? {
            self.resolve_pending_action(pending, events)?;
        }
        Ok(())
    }

    fn try_open_reaction_window(
        &mut self,
        responder: PlayerId,
        trigger: ReactionTrigger,
        pending: PendingAction,
        events: &mut Vec<RuleEvent>,
    ) -> Result<bool, RuleError> {
        let p = &self.state.players[responder as usize];
        if p.reactions_used_this_enemy_turn >= self.state.ruleset.max_reactions_per_enemy_turn
            || p.reaction_reserve == 0
        {
            return Ok(false);
        }
        let mut legal_ids = Vec::new();
        for c in &p.hand {
            if let Ok(def) = self.catalog.get_card(&c.def_id) {
                if def.card_type == CardType::Reaction
                    && c.cost <= p.reaction_reserve
                    && (def.reaction_triggers.contains(&trigger)
                        || (trigger == ReactionTrigger::AllyTargeted
                            && def.reaction_triggers.contains(&ReactionTrigger::SpellCast)))
                {
                    legal_ids.push(c.instance_id);
                }
            }
        }
        if legal_ids.is_empty() {
            // Auto-pass when responder has no legal reaction options (keeps turns snappy!)
            return Ok(false);
        }

        self.state.reaction_window = Some(ReactionWindow {
            responder,
            trigger,
            pending,
            legal_reaction_ids: legal_ids,
        });
        self.emit(
            events,
            RuleEventKind::ReactionWindowOpened { responder, trigger },
        )?;
        Ok(true)
    }

    fn handle_respond_reaction(
        &mut self,
        responder: PlayerId,
        card_instance_id: EntityInstanceId,
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        let mut rw = self
            .state
            .reaction_window
            .take()
            .ok_or_else(|| RuleError::InvalidPhase("no reaction window open".into()))?;
        if !rw.legal_reaction_ids.contains(&card_instance_id) {
            self.state.reaction_window = Some(rw);
            return Err(RuleError::IllegalAction(
                "card is not a legal reaction for this window".into(),
            ));
        }

        let pos = self.state.players[responder as usize]
            .hand
            .iter()
            .position(|c| c.instance_id == card_instance_id)
            .ok_or(RuleError::UnknownEntity(card_instance_id))?;
        let card = self.state.players[responder as usize].hand.remove(pos);
        let def = self.catalog.get_card(&card.def_id)?.clone();

        let p = &mut self.state.players[responder as usize];
        p.reaction_reserve = p.reaction_reserve.saturating_sub(card.cost);
        p.reactions_used_this_enemy_turn += 1;

        self.emit(
            events,
            RuleEventKind::ReactionPlayed {
                responder,
                instance_id: card.instance_id,
                def_id: card.def_id.clone(),
                reserve_spent: card.cost,
            },
        )?;

        // Resolve reaction effects directly against the pending action (no nested manual reaction chains!)
        let pending_target = match &rw.pending {
            PendingAction::SpellCast { target, .. } => *target,
            PendingAction::Attack { target, .. } => Some(*target),
        };
        let pending_source = match &rw.pending {
            PendingAction::SpellCast { caster, .. } => Some(TargetRef::Sovereign(*caster)),
            PendingAction::Attack { attacker, .. } => Some(*attacker),
        };

        for eff in &def.effects {
            if eff.trigger != TriggerKind::OnReaction {
                continue;
            }
            match &eff.op {
                RuleOp::PreventDamage { amount } => {
                    match &mut rw.pending {
                        PendingAction::SpellCast {
                            damage_prevention, ..
                        }
                        | PendingAction::Attack {
                            damage_prevention, ..
                        } => {
                            *damage_prevention += *amount;
                        }
                    }
                    if let Some(t) = pending_target {
                        self.emit(
                            events,
                            RuleEventKind::DamagePrevented {
                                target: t,
                                amount: *amount,
                                reason: def.id.clone(),
                            },
                        )?;
                    }
                }
                RuleOp::RedirectDamage => {
                    let new_t = TargetRef::Sovereign(responder);
                    match &mut rw.pending {
                        PendingAction::SpellCast {
                            redirected_target, ..
                        }
                        | PendingAction::Attack {
                            redirected_target, ..
                        } => {
                            *redirected_target = Some(new_t);
                        }
                    }
                }
                other => {
                    let targets = match eff.target {
                        TargetFilter::PendingActionTarget => pending_target.into_iter().collect(),
                        TargetFilter::PendingActionSource => pending_source.into_iter().collect(),
                        f => self.resolve_targets(responder, None, f, pending_target),
                    };
                    self.apply_op(responder, None, other, &targets, None, 0, events)?;
                }
            }
        }
        self.state.players[responder as usize].graveyard.push(card);
        self.process_deaths_and_triggers(0, events)?;

        // Phase 4 & 5: Revalidate & resolve pending action
        self.resolve_pending_action(rw.pending, events)?;
        Ok(())
    }

    fn handle_pass_reaction(
        &mut self,
        responder: PlayerId,
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        let rw = self
            .state
            .reaction_window
            .take()
            .ok_or_else(|| RuleError::InvalidPhase("no reaction window open".into()))?;
        self.emit(events, RuleEventKind::ReactionPassed { responder })?;
        self.resolve_pending_action(rw.pending, events)?;
        Ok(())
    }

    fn resolve_pending_action(
        &mut self,
        pending: PendingAction,
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        match pending {
            PendingAction::SpellCast {
                caster,
                card,
                target,
                choose_option,
                damage_prevention,
                redirected_target,
            } => {
                let def = self.catalog.get_card(&card.def_id)?.clone();
                let final_target = redirected_target.or(target);

                // Phase 4: Revalidate target if spell required one (cancel without energy refund if target vanished!)
                if requires_explicit_target(def.play_target) {
                    let still_valid = final_target.is_some_and(|t| self.target_exists(t));
                    if !still_valid {
                        self.state.players[caster as usize].graveyard.push(card);
                        self.emit(
                            events,
                            RuleEventKind::ActionCancelled {
                                reason: "target_missing_after_reaction".into(),
                            },
                        )?;
                        return Ok(());
                    }
                }

                // Trigger OnSpellCast on caster's board creatures
                let caster_board: Vec<EntityInstanceId> = self.state.players[caster as usize]
                    .board
                    .iter()
                    .map(|c| c.instance_id)
                    .collect();
                for cid in caster_board {
                    self.fire_entity_triggers(cid, TriggerKind::OnSpellCast, final_target, 0, events)?;
                }

                // Execute spell's OnPlay effects applying any reaction damage_prevention
                for eff in &def.effects {
                    if eff.trigger != TriggerKind::OnPlay {
                        continue;
                    }
                    let targets = self.resolve_targets(caster, None, eff.target, final_target);
                    let adjusted_op = match &eff.op {
                        RuleOp::DealDamage {
                            amount,
                            pierce_armor,
                        } if damage_prevention > 0 => RuleOp::DealDamage {
                            amount: (*amount - damage_prevention).max(0),
                            pierce_armor: *pierce_armor,
                        },
                        other => other.clone(),
                    };
                    self.apply_op(caster, None, &adjusted_op, &targets, choose_option, 0, events)?;
                }

                self.state.players[caster as usize].graveyard.push(card);
                self.process_deaths_and_triggers(0, events)?;
            }
            PendingAction::Attack {
                attacker_owner,
                attacker,
                target,
                damage_prevention,
                redirected_target,
            } => {
                let final_target = redirected_target.unwrap_or(target);
                if !self.target_exists(attacker) || !self.target_exists(final_target) {
                    self.emit(
                        events,
                        RuleEventKind::ActionCancelled {
                            reason: "combatant_missing_after_reaction".into(),
                        },
                    )?;
                    return Ok(());
                }

                // Simultaneous combat damage calculation!
                let (atk_dmg, atk_poison, atk_drain, atk_pierce) = match attacker {
                    TargetRef::Entity(aid) => {
                        let (_, c) = self.find_creature(aid).ok_or(RuleError::UnknownEntity(aid))?;
                        (
                            (c.attack - damage_prevention).max(0),
                            c.has_keyword(Keyword::Poison),
                            c.has_keyword(Keyword::Drain),
                            c.has_keyword(Keyword::Pierce),
                        )
                    }
                    TargetRef::Sovereign(pid) => {
                        let w_atk = self.state.players[pid as usize]
                            .weapon
                            .as_ref()
                            .map(|w| w.attack)
                            .unwrap_or(0);
                        ((w_atk - damage_prevention).max(0), false, false, false)
                    }
                };

                let (def_dmg, def_poison, def_drain) = match final_target {
                    TargetRef::Entity(tid) => {
                        let (_, c) = self.find_creature(tid).ok_or(RuleError::UnknownEntity(tid))?;
                        (
                            c.attack.max(0),
                            c.has_keyword(Keyword::Poison),
                            c.has_keyword(Keyword::Drain),
                        )
                    }
                    TargetRef::Sovereign(_) => (0, false, false),
                };

                // Fire OnAttack triggers if creature
                if let TargetRef::Entity(aid) = attacker {
                    self.fire_entity_triggers(aid, TriggerKind::OnAttack, Some(final_target), 0, events)?;
                }

                // Apply damage simultaneously to both sides before processing deaths
                let eff_to_def = self.deal_damage(
                    Some(attacker),
                    final_target,
                    atk_dmg,
                    atk_pierce,
                    0,
                    events,
                )?;
                let eff_to_atk = if def_dmg > 0 {
                    self.deal_damage(Some(final_target), attacker, def_dmg, false, 0, events)?
                } else {
                    0
                };

                // Poison kills creature ONLY if effective damage > 0 (blocked cleanly by Shield!)
                if atk_poison && eff_to_def > 0 {
                    if let TargetRef::Entity(tid) = final_target {
                        if let Some((_, c)) = self.find_creature_mut(tid) {
                            c.health = 0;
                        }
                    }
                }
                if def_poison && eff_to_atk > 0 {
                    if let TargetRef::Entity(aid) = attacker {
                        if let Some((_, c)) = self.find_creature_mut(aid) {
                            c.health = 0;
                        }
                    }
                }

                // Drain heals owner's Sovereign by effective damage dealt
                if atk_drain && eff_to_def > 0 {
                    self.heal_target(TargetRef::Sovereign(attacker_owner), eff_to_def, events)?;
                }
                if def_drain && eff_to_atk > 0 {
                    self.heal_target(TargetRef::Sovereign(opponent_of(attacker_owner)), eff_to_atk, events)?;
                }

                // Consume weapon durability on Sovereign attack
                if let TargetRef::Sovereign(pid) = attacker {
                    if let Some(w) = &mut self.state.players[pid as usize].weapon {
                        w.durability = w.durability.saturating_sub(1);
                        if w.durability == 0 {
                            self.state.players[pid as usize].weapon = None;
                        }
                    }
                }

                // Check Execute trigger if target creature will die
                let defender_fatal = match final_target {
                    TargetRef::Entity(tid) => self.find_creature(tid).is_some_and(|(_, c)| c.health <= 0),
                    TargetRef::Sovereign(_) => false,
                };
                self.process_deaths_and_triggers(0, events)?;
                if defender_fatal {
                    if let TargetRef::Entity(aid) = attacker {
                        if self.find_creature(aid).is_some() {
                            self.fire_entity_triggers(aid, TriggerKind::OnKill, None, 0, events)?;
                            self.process_deaths_and_triggers(0, events)?;
                        }
                    }
                }
            }
        }
        self.check_win_conditions(events)?;
        Ok(())
    }

    // ------------------------------------------------------------------------
    // Atomic Operations Execution (All 26 RuleOps)
    // ------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn apply_op(
        &mut self,
        owner: PlayerId,
        source: Option<TargetRef>,
        op: &RuleOp,
        targets: &[TargetRef],
        choose_option: Option<usize>,
        depth: u32,
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        if depth > self.state.ruleset.max_effect_depth {
            return Err(RuleError::LoopLimitExceeded(format!(
                "max_effect_depth ({}) exceeded",
                self.state.ruleset.max_effect_depth
            )));
        }

        match op {
            RuleOp::DealDamage {
                amount,
                pierce_armor,
            } => {
                for &t in targets {
                    self.deal_damage(source, t, *amount, *pierce_armor, depth + 1, events)?;
                }
            }
            RuleOp::Heal { amount } => {
                for &t in targets {
                    self.heal_target(t, *amount, events)?;
                }
            }
            RuleOp::Summon { card_def_id, count } => {
                let def = self.catalog.get_card(card_def_id)?.clone();
                let max_slots = self.state.ruleset.max_board_slots;
                for _ in 0..*count {
                    if self.state.players[owner as usize].board.len() >= max_slots {
                        break;
                    }
                    let id = self.alloc_entity_id();
                    let inst = instantiate_card(&def, owner, id, self.state.turn_number);
                    let slot = self.state.players[owner as usize].board.len();
                    self.state.players[owner as usize].board.push(inst);
                    self.emit(
                        events,
                        RuleEventKind::CreatureSummoned {
                            player: owner,
                            instance_id: id,
                            def_id: def.id.clone(),
                            slot_index: slot,
                        },
                    )?;
                    self.fire_entity_triggers(id, TriggerKind::OnSummon, None, depth + 1, events)?;
                }
            }
            RuleOp::Destroy => {
                for &t in targets {
                    if let TargetRef::Entity(eid) = t {
                        if let Some((_, c)) = self.find_creature_mut(eid) {
                            c.health = 0;
                        }
                    }
                }
            }
            RuleOp::Exile => {
                for &t in targets {
                    if let TargetRef::Entity(eid) = t {
                        if let Some((p_idx, pos)) = self.find_creature_pos(eid) {
                            let c = self.state.players[p_idx].board.remove(pos);
                            let def_id = c.def_id.clone();
                            self.state.players[p_idx].exile.push(c);
                            self.emit(
                                events,
                                RuleEventKind::CreatureExiled {
                                    owner: p_idx as PlayerId,
                                    entity_id: eid,
                                    def_id,
                                },
                            )?;
                        }
                    }
                }
            }
            RuleOp::DrawCard { count } => {
                self.draw_cards(owner, *count as usize, events)?;
            }
            RuleOp::DiscardCard { count } => {
                for _ in 0..*count {
                    let p = &mut self.state.players[owner as usize];
                    if p.hand.is_empty() {
                        break;
                    }
                    let idx = self.state.rng.next_usize(p.hand.len());
                    let card = p.hand.remove(idx);
                    p.graveyard.push(card);
                }
            }
            RuleOp::CreateCard { card_def_id, count } => {
                let def = self.catalog.get_card(card_def_id)?.clone();
                let max_hand = self.state.ruleset.max_hand_size;
                for _ in 0..*count {
                    if self.state.players[owner as usize].hand.len() >= max_hand {
                        self.emit(
                            events,
                            RuleEventKind::CardBurned {
                                player: owner,
                                def_id: def.id.clone(),
                            },
                        )?;
                    } else {
                        let id = self.alloc_entity_id();
                        let inst = instantiate_card(&def, owner, id, self.state.turn_number);
                        self.state.players[owner as usize].hand.push(inst);
                    }
                }
            }
            RuleOp::CopyCard => {
                for &t in targets {
                    if let TargetRef::Entity(eid) = t {
                        if let Some((_, c)) = self.find_creature(eid) {
                            let def = self.catalog.get_card(&c.def_id)?.clone();
                            if self.state.players[owner as usize].hand.len()
                                < self.state.ruleset.max_hand_size
                            {
                                let id = self.alloc_entity_id();
                                let inst = instantiate_card(&def, owner, id, self.state.turn_number);
                                self.state.players[owner as usize].hand.push(inst);
                            }
                        }
                    }
                }
            }
            RuleOp::ModifyStats {
                attack_delta,
                health_delta,
            } => {
                for &t in targets {
                    if let TargetRef::Entity(eid) = t {
                        if let Some((_, c)) = self.find_creature_mut(eid) {
                            c.attack = (c.attack + *attack_delta).max(0);
                            c.max_health = (c.max_health + *health_delta).max(1);
                            if *health_delta > 0 {
                                c.health += *health_delta;
                            } else {
                                c.health = c.health.min(c.max_health);
                            }
                            let (a, h, mh) = (c.attack, c.health, c.max_health);
                            self.emit(
                                events,
                                RuleEventKind::StatsModified {
                                    entity_id: eid,
                                    attack: a,
                                    health: h,
                                    max_health: mh,
                                },
                            )?;
                        }
                    }
                }
            }
            RuleOp::ApplyStatus { status } => {
                for &t in targets {
                    match t {
                        TargetRef::Entity(eid) => {
                            if let Some((_, c)) = self.find_creature_mut(eid) {
                                c.statuses.push(*status);
                                match status {
                                    StatusKind::Shield => {
                                        c.keywords.insert(Keyword::Shield);
                                    }
                                    StatusKind::Stealth => {
                                        c.keywords.insert(Keyword::Stealth);
                                    }
                                    StatusKind::Poison => {
                                        c.keywords.insert(Keyword::Poison);
                                    }
                                    _ => {}
                                }
                            }
                        }
                        TargetRef::Sovereign(pid) => {
                            self.state.players[pid as usize]
                                .sovereign_statuses
                                .push(*status);
                        }
                    }
                    self.emit(
                        events,
                        RuleEventKind::StatusApplied {
                            target: t,
                            status: *status,
                        },
                    )?;
                }
            }
            RuleOp::RemoveStatus { only_negative } => {
                for &t in targets {
                    if let TargetRef::Entity(eid) = t {
                        if let Some((_, c)) = self.find_creature_mut(eid) {
                            if *only_negative {
                                c.statuses.retain(|s| {
                                    !matches!(
                                        s,
                                        StatusKind::Frozen { .. }
                                            | StatusKind::Burn { .. }
                                            | StatusKind::Bleed { .. }
                                            | StatusKind::Sealed { .. }
                                            | StatusKind::Curse { .. }
                                    )
                                });
                                c.keywords.remove(&Keyword::Frozen);
                            } else {
                                c.statuses.clear();
                            }
                        }
                    }
                }
            }
            RuleOp::Silence => {
                for &t in targets {
                    if let TargetRef::Entity(eid) = t {
                        let def_stats = self.find_creature(eid).and_then(|(_, c)| {
                            self.catalog
                                .cards
                                .get(&c.def_id)
                                .map(|d| (d.attack, d.health))
                        });
                        if let Some((_, c)) = self.find_creature_mut(eid) {
                            c.silenced = true;
                            c.keywords.clear();
                            c.statuses.clear();
                            if let Some((base_a, base_h)) = def_stats {
                                c.attack = base_a;
                                c.max_health = base_h;
                                c.health = c.health.min(base_h);
                            }
                            self.emit(events, RuleEventKind::EntitySilenced { entity_id: eid })?;
                        }
                    }
                }
            }
            RuleOp::Transform { into_card_def_id } => {
                let def = self.catalog.get_card(into_card_def_id)?.clone();
                for &t in targets {
                    if let TargetRef::Entity(eid) = t {
                        if let Some((p_idx, pos)) = self.find_creature_pos(eid) {
                            let inst = instantiate_card(
                                &def,
                                p_idx as PlayerId,
                                eid,
                                self.state.turn_number,
                            );
                            self.state.players[p_idx].board[pos] = inst;
                            self.emit(
                                events,
                                RuleEventKind::CreatureTransformed {
                                    entity_id: eid,
                                    into_def_id: def.id.clone(),
                                },
                            )?;
                        }
                    }
                }
            }
            RuleOp::Resurrect { count } => {
                let max_slots = self.state.ruleset.max_board_slots;
                for _ in 0..*count {
                    if self.state.players[owner as usize].board.len() >= max_slots {
                        break;
                    }
                    // Resurrect most recent creature from graveyard (exiled creatures are NEVER in graveyard!)
                    let grave_pos = self.state.players[owner as usize]
                        .graveyard
                        .iter()
                        .rposition(|c| {
                            self.catalog
                                .cards
                                .get(&c.def_id)
                                .is_some_and(|d| d.card_type == CardType::Creature)
                        });
                    if let Some(gp) = grave_pos {
                        let old = self.state.players[owner as usize].graveyard.remove(gp);
                        let def = self.catalog.get_card(&old.def_id)?.clone();
                        let new_id = self.alloc_entity_id();
                        let inst = instantiate_card(&def, owner, new_id, self.state.turn_number);
                        let slot = self.state.players[owner as usize].board.len();
                        self.state.players[owner as usize].board.push(inst);
                        self.emit(
                            events,
                            RuleEventKind::CreatureSummoned {
                                player: owner,
                                instance_id: new_id,
                                def_id: def.id,
                                slot_index: slot,
                            },
                        )?;
                    }
                }
            }
            RuleOp::ModifyEnergy { delta, permanent } => {
                let max_nat = self.state.ruleset.max_natural_energy;
                let max_cap = self.state.ruleset.max_total_energy_cap;
                let (cur, nat, res) = {
                    let p = &mut self.state.players[owner as usize];
                    if *permanent {
                        p.natural_energy =
                            ((p.natural_energy as i32) + *delta).clamp(0, max_nat as i32) as u32;
                    }
                    p.current_energy =
                        ((p.current_energy as i32) + *delta).clamp(0, max_cap as i32) as u32;
                    (p.current_energy, p.natural_energy, p.reaction_reserve)
                };
                self.emit(
                    events,
                    RuleEventKind::EnergyUpdated {
                        player: owner,
                        current_energy: cur,
                        natural_energy: nat,
                        reaction_reserve: res,
                    },
                )?;
            }
            RuleOp::ModifyCost { delta, card_type } => {
                self.state.players[owner as usize]
                    .next_card_cost_mods
                    .push((*delta, *card_type));
            }
            RuleOp::EquipWeapon { attack, durability } => {
                self.state.players[owner as usize].weapon = Some(WeaponState {
                    def_id: "generated_weapon".into(),
                    attack: *attack,
                    durability: *durability,
                });
                self.emit(
                    events,
                    RuleEventKind::WeaponEquipped {
                        player: owner,
                        def_id: "generated_weapon".into(),
                        attack: *attack,
                        durability: *durability,
                    },
                )?;
            }
            RuleOp::ShuffleIntoDeck { card_def_id, count } => {
                let def = self.catalog.get_card(card_def_id)?.clone();
                for _ in 0..*count {
                    let id = self.alloc_entity_id();
                    let inst = instantiate_card(&def, owner, id, 0);
                    self.state.players[owner as usize].deck.push(inst);
                }
                self.state
                    .rng
                    .shuffle(&mut self.state.players[owner as usize].deck);
            }
            RuleOp::ChooseOne { options } => {
                let idx = choose_option.unwrap_or(0).min(options.len().saturating_sub(1));
                if let Some(sub) = options.get(idx) {
                    self.apply_op(owner, source, sub, targets, None, depth + 1, events)?;
                }
            }
            RuleOp::SelectRandomTarget { filter, op: sub } => {
                let candidates = self.resolve_targets(owner, source, *filter, None);
                if !candidates.is_empty() {
                    let pick = self.state.rng.next_usize(candidates.len());
                    self.apply_op(owner, source, sub, &[candidates[pick]], None, depth + 1, events)?;
                }
            }
            RuleOp::ScheduleEffect {
                delay_own_turns,
                op: sub,
            } => {
                let fire_turn =
                    self.state.players[owner as usize].own_turns_taken + (*delay_own_turns).max(1);
                self.state.scheduled_effects.push(ScheduledEffect {
                    owner,
                    source_def_id: "scheduled".into(),
                    fire_on_own_turn: fire_turn,
                    target: targets.first().copied(),
                    op: (**sub).clone(),
                });
            }
            RuleOp::PreventDamage { .. } | RuleOp::RedirectDamage | RuleOp::PreventDeath { .. } => {
                // Handled specifically in ReactionWindow and BeforeDamageDeath hooks.
            }
            RuleOp::CheckWinCondition { bonus_armor } => {
                if *bonus_armor > 0 {
                    self.state.players[owner as usize].armor += *bonus_armor;
                }
                self.check_win_conditions(events)?;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------------
    // Damage, Healing, Triggers, Death & Win Resolution
    // ------------------------------------------------------------------------

    fn deal_damage(
        &mut self,
        source: Option<TargetRef>,
        target: TargetRef,
        raw_amount: i32,
        pierce_armor: bool,
        depth: u32,
        events: &mut Vec<RuleEvent>,
    ) -> Result<i32, RuleError> {
        if raw_amount <= 0 {
            return Ok(0);
        }
        match target {
            TargetRef::Entity(eid) => {
                let Some((_, c)) = self.find_creature_mut(eid) else {
                    return Ok(0);
                };
                if c.is_immune() {
                    self.emit(
                        events,
                        RuleEventKind::DamagePrevented {
                            target,
                            amount: raw_amount,
                            reason: "immune".into(),
                        },
                    )?;
                    return Ok(0);
                }
                if c.has_shield() {
                    c.consume_shield();
                    self.emit(
                        events,
                        RuleEventKind::DamagePrevented {
                            target,
                            amount: raw_amount,
                            reason: "shield".into(),
                        },
                    )?;
                    return Ok(0);
                }
                // Consume Barrier reserve if present
                let mut dmg = raw_amount;
                for st in &mut c.statuses {
                    if let StatusKind::Barrier { amount } = st {
                        let absorbed = dmg.min(*amount);
                        *amount -= absorbed;
                        dmg -= absorbed;
                    }
                }
                c.statuses.retain(|s| !matches!(s, StatusKind::Barrier { amount } if *amount <= 0));

                c.health -= dmg;
                let survived = c.health > 0;
                let trigger_frenzy = survived && !c.frenzy_triggered && c.has_keyword(Keyword::Frenzy);
                if trigger_frenzy {
                    c.frenzy_triggered = true;
                }

                self.emit(
                    events,
                    RuleEventKind::DamageDealt {
                        source,
                        target,
                        raw_amount,
                        effective_amount: dmg,
                    },
                )?;
                if trigger_frenzy {
                    self.fire_entity_triggers(eid, TriggerKind::OnSurviveDamage, source, depth + 1, events)?;
                }
                Ok(dmg)
            }
            TargetRef::Sovereign(pid) => {
                let p = &mut self.state.players[pid as usize];
                if p.sovereign_statuses
                    .iter()
                    .any(|s| matches!(s, StatusKind::Immune { .. }))
                {
                    self.emit(
                        events,
                        RuleEventKind::DamagePrevented {
                            target,
                            amount: raw_amount,
                            reason: "immune".into(),
                        },
                    )?;
                    return Ok(0);
                }
                let mut dmg = raw_amount;
                if !pierce_armor && p.armor > 0 {
                    let absorbed = dmg.min(p.armor);
                    p.armor -= absorbed;
                    dmg -= absorbed;
                }
                p.health -= dmg;
                self.emit(
                    events,
                    RuleEventKind::DamageDealt {
                        source,
                        target,
                        raw_amount,
                        effective_amount: dmg,
                    },
                )?;
                Ok(dmg)
            }
        }
    }

    fn heal_target(
        &mut self,
        target: TargetRef,
        amount: i32,
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        if amount <= 0 {
            return Ok(());
        }
        let healed = match target {
            TargetRef::Entity(eid) => {
                if let Some((_, c)) = self.find_creature_mut(eid) {
                    let before = c.health;
                    c.health = (c.health + amount).min(c.max_health);
                    c.health - before
                } else {
                    0
                }
            }
            TargetRef::Sovereign(pid) => {
                let p = &mut self.state.players[pid as usize];
                let before = p.health;
                p.health = (p.health + amount).min(p.max_health);
                p.health - before
            }
        };
        if healed > 0 {
            self.emit(events, RuleEventKind::Healed { target, amount: healed })?;
        }
        Ok(())
    }

    fn draw_cards(
        &mut self,
        player: PlayerId,
        count: usize,
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        let max_hand = self.state.ruleset.max_hand_size;
        for _ in 0..count {
            let next_card = self.state.players[player as usize].deck.pop();
            match next_card {
                Some(card) => {
                    if self.state.players[player as usize].hand.len() >= max_hand {
                        let def_id = card.def_id.clone();
                        self.state.players[player as usize].graveyard.push(card);
                        self.emit(events, RuleEventKind::CardBurned { player, def_id })?;
                    } else {
                        let iid = card.instance_id;
                        let def_id = card.def_id.clone();
                        self.state.players[player as usize].hand.push(card);
                        self.emit(
                            events,
                            RuleEventKind::CardDrawn {
                                player,
                                instance_id: iid,
                                def_id,
                            },
                        )?;
                    }
                }
                None => {
                    // Progressive fatigue damage (never resets even if cards are shuffled back!)
                    let counter = {
                        let p = &mut self.state.players[player as usize];
                        p.fatigue_counter += 1;
                        p.fatigue_counter
                    };
                    let dmg = counter as i32;
                    self.emit(
                        events,
                        RuleEventKind::FatigueDamage {
                            player,
                            counter,
                            damage: dmg,
                        },
                    )?;
                    self.deal_damage(None, TargetRef::Sovereign(player), dmg, true, 0, events)?;
                }
            }
        }
        Ok(())
    }

    fn process_deaths_and_triggers(
        &mut self,
        depth: u32,
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        if depth > self.state.ruleset.max_effect_depth {
            return Err(RuleError::LoopLimitExceeded(
                "infinite death/trigger cascade detected".into(),
            ));
        }

        // First: check BeforeDamageDeath (PreventDeath e.g. Aurelius) for any creature <= 0 HP
        let dying_ids: Vec<(usize, EntityInstanceId)> = self
            .state
            .players
            .iter()
            .enumerate()
            .flat_map(|(pi, p)| {
                p.board
                    .iter()
                    .filter(|c| c.health <= 0)
                    .map(move |c| (pi, c.instance_id))
            })
            .collect();

        for &(_, eid) in &dying_ids {
            self.try_prevent_death(eid, events)?;
        }

        // Collect truly dead creatures in deterministic order (active player first, then slot order)
        let order = [
            self.state.active_player as usize,
            opponent_of(self.state.active_player) as usize,
        ];
        let mut dead_list: Vec<(PlayerId, CardInstance)> = Vec::new();
        for pi in order {
            let mut i = 0;
            while i < self.state.players[pi].board.len() {
                if self.state.players[pi].board[i].health <= 0 {
                    let c = self.state.players[pi].board.remove(i);
                    dead_list.push((pi as PlayerId, c));
                } else {
                    i += 1;
                }
            }
        }

        if dead_list.is_empty() {
            return Ok(());
        }

        for (owner, c) in dead_list {
            let eid = c.instance_id;
            let def_id = c.def_id.clone();
            let silenced = c.silenced;
            let should_reborn = !silenced && c.has_keyword(Keyword::Reborn) && !c.reborn_spent;
            self.state.players[owner as usize].graveyard.push(c);
            self.emit(
                events,
                RuleEventKind::CreatureDied {
                    owner,
                    entity_id: eid,
                    def_id: def_id.clone(),
                },
            )?;

            if !silenced {
                if let Ok(def) = self.catalog.get_card(&def_id).cloned() {
                    for eff in &def.effects {
                        if eff.trigger == TriggerKind::OnDeath {
                            let targets = self.resolve_targets(owner, None, eff.target, None);
                            self.apply_op(owner, None, &eff.op, &targets, None, depth + 1, events)?;
                        }
                    }
                }
            }

            if should_reborn
                && self.state.players[owner as usize].board.len()
                    < self.state.ruleset.max_board_slots
            {
                if let Ok(def) = self.catalog.get_card(&def_id).cloned() {
                    let new_id = self.alloc_entity_id();
                    let mut reborn = instantiate_card(&def, owner, new_id, self.state.turn_number);
                    reborn.health = 1;
                    reborn.reborn_spent = true;
                    reborn.keywords.remove(&Keyword::Reborn);
                    let slot = self.state.players[owner as usize].board.len();
                    self.state.players[owner as usize].board.push(reborn);
                    self.emit(
                        events,
                        RuleEventKind::CreatureSummoned {
                            player: owner,
                            instance_id: new_id,
                            def_id,
                            slot_index: slot,
                        },
                    )?;
                }
            }
        }

        // Recurse if OnDeath triggers caused further deaths
        self.process_deaths_and_triggers(depth + 1, events)?;
        Ok(())
    }

    fn try_prevent_death(
        &mut self,
        eid: EntityInstanceId,
        events: &mut Vec<RuleEvent>,
    ) -> Result<bool, RuleError> {
        let Some((_, c)) = self.find_creature(eid) else {
            return Ok(false);
        };
        if c.silenced || c.is_sealed() {
            return Ok(false);
        }
        let Ok(def) = self.catalog.get_card(&c.def_id).cloned() else {
            return Ok(false);
        };
        for (idx, eff) in def.effects.iter().enumerate() {
            if eff.trigger != TriggerKind::BeforeDamageDeath {
                continue;
            }
            if let RuleOp::PreventDeath { remaining_health } = eff.op {
                let allowed = match eff.usage_scope {
                    UsageScope::Unlimited => true,
                    UsageScope::PerTurn => {
                        c.effect_uses_turn.get(&idx).copied().unwrap_or(0) < eff.usage_limit
                    }
                    UsageScope::PerMatch => {
                        c.effect_uses_match.get(&idx).copied().unwrap_or(0) < eff.usage_limit
                    }
                };
                if allowed {
                    if let Some((_, cm)) = self.find_creature_mut(eid) {
                        *cm.effect_uses_turn.entry(idx).or_insert(0) += 1;
                        *cm.effect_uses_match.entry(idx).or_insert(0) += 1;
                        cm.health = remaining_health.max(1);
                    }
                    self.emit(
                        events,
                        RuleEventKind::DeathPrevented {
                            entity_id: eid,
                            remaining_health: remaining_health.max(1),
                        },
                    )?;
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn fire_entity_triggers(
        &mut self,
        eid: EntityInstanceId,
        trigger: TriggerKind,
        explicit_target: Option<TargetRef>,
        depth: u32,
        events: &mut Vec<RuleEvent>,
    ) -> Result<(), RuleError> {
        let Some((owner, c)) = self.find_creature(eid) else {
            return Ok(());
        };
        if c.silenced || c.is_sealed() {
            return Ok(());
        }
        let def_id = c.def_id.clone();
        let uses_turn = c.effect_uses_turn.clone();
        let uses_match = c.effect_uses_match.clone();
        let Ok(def) = self.catalog.get_card(&def_id).cloned() else {
            return Ok(());
        };

        for (idx, eff) in def.effects.iter().enumerate() {
            if eff.trigger != trigger {
                continue;
            }
            let allowed = match eff.usage_scope {
                UsageScope::Unlimited => true,
                UsageScope::PerTurn => uses_turn.get(&idx).copied().unwrap_or(0) < eff.usage_limit,
                UsageScope::PerMatch => {
                    uses_match.get(&idx).copied().unwrap_or(0) < eff.usage_limit
                }
            };
            if !allowed {
                continue;
            }
            if let Some((_, cm)) = self.find_creature_mut(eid) {
                *cm.effect_uses_turn.entry(idx).or_insert(0) += 1;
                *cm.effect_uses_match.entry(idx).or_insert(0) += 1;
            }
            let targets =
                self.resolve_targets(owner, Some(TargetRef::Entity(eid)), eff.target, explicit_target);
            self.apply_op(
                owner,
                Some(TargetRef::Entity(eid)),
                &eff.op,
                &targets,
                None,
                depth + 1,
                events,
            )?;
        }
        Ok(())
    }

    fn check_win_conditions(&mut self, events: &mut Vec<RuleEvent>) -> Result<(), RuleError> {
        if matches!(self.state.status, MatchStatus::Finished(_)) {
            return Ok(());
        }
        let p0_dead = self.state.players[0].health <= 0;
        let p1_dead = self.state.players[1].health <= 0;
        match (p0_dead, p1_dead) {
            (true, true) => {
                self.finish_match(
                    events,
                    MatchOutcome::Draw {
                        reason: "simultaneous_sovereign_death".into(),
                    },
                )?;
            }
            (true, false) => {
                self.finish_match(
                    events,
                    MatchOutcome::Winner {
                        player: 1,
                        reason: "sovereign_defeated".into(),
                    },
                )?;
            }
            (false, true) => {
                self.finish_match(
                    events,
                    MatchOutcome::Winner {
                        player: 0,
                        reason: "sovereign_defeated".into(),
                    },
                )?;
            }
            (false, false) => {}
        }
        Ok(())
    }

    fn finish_match(
        &mut self,
        events: &mut Vec<RuleEvent>,
        outcome: MatchOutcome,
    ) -> Result<(), RuleError> {
        self.state.status = MatchStatus::Finished(outcome.clone());
        self.state.reaction_window = None;
        self.emit(events, RuleEventKind::MatchEnded { outcome })?;
        Ok(())
    }

    // ------------------------------------------------------------------------
    // Target Resolution & Validation Helpers
    // ------------------------------------------------------------------------

    fn validate_target(
        &self,
        actor: PlayerId,
        filter: TargetFilter,
        target: TargetRef,
        is_combat_attack: bool,
    ) -> Result<(), RuleError> {
        let enemy = opponent_of(actor);
        if !self.target_exists(target) {
            return Err(RuleError::InvalidTarget("target does not exist".into()));
        }

        // Stealth blocks direct enemy targeting for both attacks and spells!
        if let TargetRef::Entity(eid) = target {
            if let Some((owner, c)) = self.find_creature(eid) {
                if owner == enemy && c.is_stealthed() {
                    return Err(RuleError::InvalidTarget(
                        "cannot target stealthed enemy creature".into(),
                    ));
                }
            }
        }

        // Combat attacks must prioritize unstealthed enemy creatures with Guard!
        if is_combat_attack {
            let enemy_has_guard = self.state.players[enemy as usize]
                .board
                .iter()
                .any(|c| c.has_keyword(Keyword::Guard) && !c.is_stealthed());
            if enemy_has_guard {
                let target_is_guard = match target {
                    TargetRef::Entity(eid) => self
                        .find_creature(eid)
                        .is_some_and(|(o, c)| o == enemy && c.has_keyword(Keyword::Guard)),
                    TargetRef::Sovereign(_) => false,
                };
                if !target_is_guard {
                    return Err(RuleError::InvalidTarget(
                        "must attack an enemy creature with Guard".into(),
                    ));
                }
            }
        }

        let ok = match filter {
            TargetFilter::AnyCharacter => true,
            TargetFilter::AnyEnemy => self.is_friendly_to(enemy, target),
            TargetFilter::AnyAlly => self.is_friendly_to(actor, target),
            TargetFilter::AnyCreature => matches!(target, TargetRef::Entity(_)),
            TargetFilter::EnemyCreature => {
                matches!(target, TargetRef::Entity(id) if self.find_creature(id).is_some_and(|(o, _)| o == enemy))
            }
            TargetFilter::FriendlyCreature => {
                matches!(target, TargetRef::Entity(id) if self.find_creature(id).is_some_and(|(o, _)| o == actor))
            }
            _ => true,
        };
        if !ok {
            return Err(RuleError::InvalidTarget(format!(
                "target {target:?} does not match filter {filter:?}"
            )));
        }
        Ok(())
    }

    fn resolve_targets(
        &self,
        owner: PlayerId,
        source: Option<TargetRef>,
        filter: TargetFilter,
        explicit: Option<TargetRef>,
    ) -> Vec<TargetRef> {
        let enemy = opponent_of(owner);
        match filter {
            TargetFilter::None => Vec::new(),
            TargetFilter::SelfEntity => source.into_iter().collect(),
            TargetFilter::OwnSovereign => vec![TargetRef::Sovereign(owner)],
            TargetFilter::EnemySovereign => vec![TargetRef::Sovereign(enemy)],
            TargetFilter::AllEnemyCreatures => self.state.players[enemy as usize]
                .board
                .iter()
                .map(|c| TargetRef::Entity(c.instance_id))
                .collect(),
            TargetFilter::AllFriendlyCreatures => self.state.players[owner as usize]
                .board
                .iter()
                .map(|c| TargetRef::Entity(c.instance_id))
                .collect(),
            TargetFilter::AllCreatures => self
                .state
                .players
                .iter()
                .flat_map(|p| p.board.iter().map(|c| TargetRef::Entity(c.instance_id)))
                .collect(),
            _ => {
                if let Some(t) = explicit {
                    vec![t]
                } else {
                    match filter {
                        TargetFilter::EnemyCreature => self.state.players[enemy as usize]
                            .board
                            .iter()
                            .filter(|c| !c.is_stealthed())
                            .map(|c| TargetRef::Entity(c.instance_id))
                            .collect(),
                        TargetFilter::FriendlyCreature => self.state.players[owner as usize]
                            .board
                            .iter()
                            .map(|c| TargetRef::Entity(c.instance_id))
                            .collect(),
                        TargetFilter::AnyEnemy => {
                            let mut v: Vec<TargetRef> = self.state.players[enemy as usize]
                                .board
                                .iter()
                                .filter(|c| !c.is_stealthed())
                                .map(|c| TargetRef::Entity(c.instance_id))
                                .collect();
                            v.push(TargetRef::Sovereign(enemy));
                            v
                        }
                        _ => Vec::new(),
                    }
                }
            }
        }
    }

    fn tick_turn_end_dot(&mut self, eid: EntityInstanceId) -> i32 {
        let Some((_, c)) = self.find_creature_mut(eid) else {
            return 0;
        };
        let mut total = 0;
        for st in &mut c.statuses {
            match st {
                StatusKind::Burn {
                    damage,
                    turns_remaining,
                }
                | StatusKind::Bleed {
                    damage,
                    turns_remaining,
                }
                | StatusKind::Curse {
                    damage,
                    turns_remaining,
                } => {
                    if *turns_remaining > 0 {
                        total += *damage;
                        *turns_remaining -= 1;
                    }
                }
                _ => {}
            }
        }
        c.statuses.retain(|s| {
            !matches!(
                s,
                StatusKind::Burn { turns_remaining: 0, .. }
                    | StatusKind::Bleed { turns_remaining: 0, .. }
                    | StatusKind::Curse { turns_remaining: 0, .. }
            )
        });
        total
    }

    fn target_exists(&self, t: TargetRef) -> bool {
        match t {
            TargetRef::Sovereign(pid) => (pid as usize) < self.state.players.len(),
            TargetRef::Entity(eid) => self.find_creature(eid).is_some(),
        }
    }

    fn is_friendly_to(&self, player: PlayerId, t: TargetRef) -> bool {
        match t {
            TargetRef::Sovereign(pid) => pid == player,
            TargetRef::Entity(eid) => self
                .find_creature(eid)
                .is_some_and(|(owner, _)| owner == player),
        }
    }

    fn find_creature(&self, eid: EntityInstanceId) -> Option<(PlayerId, &CardInstance)> {
        for (pi, p) in self.state.players.iter().enumerate() {
            if let Some(c) = p.board.iter().find(|c| c.instance_id == eid) {
                return Some((pi as PlayerId, c));
            }
        }
        None
    }

    fn find_creature_mut(&mut self, eid: EntityInstanceId) -> Option<(PlayerId, &mut CardInstance)> {
        for (pi, p) in self.state.players.iter_mut().enumerate() {
            if let Some(c) = p.board.iter_mut().find(|c| c.instance_id == eid) {
                return Some((pi as PlayerId, c));
            }
        }
        None
    }

    fn find_creature_pos(&self, eid: EntityInstanceId) -> Option<(usize, usize)> {
        for (pi, p) in self.state.players.iter().enumerate() {
            if let Some(pos) = p.board.iter().position(|c| c.instance_id == eid) {
                return Some((pi, pos));
            }
        }
        None
    }

    fn alloc_entity_id(&mut self) -> EntityInstanceId {
        let id = self.state.next_entity_id;
        self.state.next_entity_id += 1;
        id
    }

    fn emit(
        &mut self,
        events: &mut Vec<RuleEvent>,
        kind: RuleEventKind,
    ) -> Result<(), RuleError> {
        if events.len() >= self.state.ruleset.max_events_per_command {
            return Err(RuleError::LoopLimitExceeded(format!(
                "max_events_per_command ({}) exceeded",
                self.state.ruleset.max_events_per_command
            )));
        }
        self.state.event_seq += 1;
        events.push(RuleEvent {
            seq: self.state.event_seq,
            kind,
        });
        Ok(())
    }
}

fn opponent_of(player: PlayerId) -> PlayerId {
    if player == 0 { 1 } else { 0 }
}

fn requires_explicit_target(filter: TargetFilter) -> bool {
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

fn tick_turn_start_statuses(
    statuses: &mut Vec<StatusKind>,
    keywords: &mut std::collections::BTreeSet<Keyword>,
) {
    for st in statuses.iter_mut() {
        match st {
            StatusKind::Frozen { turns_remaining }
            | StatusKind::Immune { turns_remaining }
            | StatusKind::Sealed { turns_remaining } => {
                *turns_remaining = turns_remaining.saturating_sub(1);
            }
            _ => {}
        }
    }
    statuses.retain(|s| {
        !matches!(
            s,
            StatusKind::Frozen { turns_remaining: 0 }
                | StatusKind::Immune { turns_remaining: 0 }
                | StatusKind::Sealed { turns_remaining: 0 }
        )
    });
    if !statuses.iter().any(|s| matches!(s, StatusKind::Frozen { .. })) {
        keywords.remove(&Keyword::Frozen);
    }
    if !statuses.iter().any(|s| matches!(s, StatusKind::Immune { .. })) {
        keywords.remove(&Keyword::Immune);
    }
}

fn instantiate_card(
    def: &CardDefinition,
    owner: PlayerId,
    instance_id: EntityInstanceId,
    summoned_on_turn: u32,
) -> CardInstance {
    let mut statuses = Vec::new();
    if def.keywords.contains(&Keyword::Shield) {
        statuses.push(StatusKind::Shield);
    }
    if def.keywords.contains(&Keyword::Stealth) {
        statuses.push(StatusKind::Stealth);
    }
    if def.keywords.contains(&Keyword::Poison) {
        statuses.push(StatusKind::Poison);
    }
    CardInstance {
        instance_id,
        def_id: def.id.clone(),
        owner,
        controller: owner,
        cost: def.cost,
        attack: def.attack,
        base_attack: def.attack,
        health: def.health,
        max_health: def.health,
        keywords: def.keywords.clone(),
        statuses,
        summoned_on_turn,
        attacks_used_this_turn: 0,
        silenced: false,
        reborn_spent: false,
        frenzy_triggered: false,
        effect_uses_match: BTreeMap::new(),
        effect_uses_turn: BTreeMap::new(),
    }
}

fn new_player_state(
    id: PlayerId,
    sovereign_id: &str,
    starting_health: i32,
    deck: Vec<CardInstance>,
    has_initiative_token: bool,
) -> PlayerState {
    PlayerState {
        id,
        sovereign_id: sovereign_id.to_string(),
        health: starting_health,
        max_health: starting_health,
        armor: 0,
        natural_energy: 0,
        current_energy: 0,
        reaction_reserve: 0,
        reactions_used_this_enemy_turn: 0,
        own_turns_taken: 0,
        fatigue_counter: 0,
        has_initiative_token,
        used_reorganize: false,
        sovereign_power_used_this_turn: false,
        sovereign_attacks_this_turn: 0,
        next_card_cost_mods: Vec::new(),
        mulligan_done: false,
        deck,
        hand: Vec::new(),
        board: Vec::new(),
        graveyard: Vec::new(),
        exile: Vec::new(),
        weapon: None,
        artifacts: Vec::new(),
        traps: Vec::new(),
        sovereign_statuses: Vec::new(),
    }
}
