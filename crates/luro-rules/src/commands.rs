//! Idempotent player commands, numbered domain events, and deterministic match replays.

use crate::state::MatchOutcome;
use crate::types::{
    CardDefId, EntityInstanceId, PlayerId, ReactionTrigger, RulesetConfig, StatusKind, TargetRef,
};
use serde::{Deserialize, Serialize};

/// Authoritative command envelope matching the WebSocket protocol (`commandId`, `matchId`, `expectedStateVersion`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleCommandEnvelope {
    pub command_id: String,
    pub match_id: String,
    pub expected_state_version: Option<u64>,
    pub actor: PlayerId,
    pub command: RuleCommand,
}

/// Legal player intentions sent to `RuleEngine`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleCommand {
    /// Submit opening mulligan replacements (empty list keeps opening hand).
    SubmitMulligan {
        replace_instance_ids: Vec<EntityInstanceId>,
    },
    /// Play a card from hand (creature, spell, weapon, artifact, trap, ritual, territory).
    PlayCard {
        card_instance_id: EntityInstanceId,
        board_position: Option<usize>,
        target: Option<TargetRef>,
        choose_option: Option<usize>,
    },
    /// Declare combat attack from a creature or armed Sovereign against a legal target.
    Attack {
        attacker: TargetRef,
        target: TargetRef,
    },
    /// Activate owner's Sovereign special power (once per own turn).
    UseSovereignPower {
        target: Option<TargetRef>,
        choose_option: Option<usize>,
    },
    /// Play a Reaction card from hand while a `ReactionWindow` is open for `actor`.
    RespondReaction {
        card_instance_id: EntityInstanceId,
    },
    /// Decline to react during an open `ReactionWindow`.
    PassReaction,
    /// Experimental hand reorganization (put 1 card on bottom of deck, draw 1).
    ReorganizeHand {
        card_instance_id: EntityInstanceId,
    },
    /// Consume Player 2's non-card initiative token for +1 temporary energy.
    UseInitiativeToken,
    /// End the active player's turn (converts up to 2 unspent energy into reaction reserve).
    EndTurn,
    /// Voluntary surrender.
    Concede,
}

/// Numbered domain event emitted by `RuleEngine` for client animations, logs, and replays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleEvent {
    pub seq: u64,
    pub kind: RuleEventKind,
}

/// Atomic observable state transitions emitted during formal 6-phase resolution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleEventKind {
    MatchStarted {
        starting_player: PlayerId,
        seed_commitment: String,
    },
    MulliganCompleted {
        player: PlayerId,
        replaced_count: usize,
    },
    TurnStarted {
        turn_number: u32,
        player: PlayerId,
        natural_energy: u32,
        current_energy: u32,
    },
    EnergyUpdated {
        player: PlayerId,
        current_energy: u32,
        natural_energy: u32,
        reaction_reserve: u32,
    },
    CardDrawn {
        player: PlayerId,
        instance_id: EntityInstanceId,
        def_id: CardDefId,
    },
    CardBurned {
        player: PlayerId,
        def_id: CardDefId,
    },
    FatigueDamage {
        player: PlayerId,
        counter: u32,
        damage: i32,
    },
    CardPlayed {
        player: PlayerId,
        instance_id: EntityInstanceId,
        def_id: CardDefId,
        energy_spent: u32,
    },
    CreatureSummoned {
        player: PlayerId,
        instance_id: EntityInstanceId,
        def_id: CardDefId,
        slot_index: usize,
    },
    AttackDeclared {
        attacker: TargetRef,
        target: TargetRef,
    },
    ReactionWindowOpened {
        responder: PlayerId,
        trigger: ReactionTrigger,
    },
    ReactionPlayed {
        responder: PlayerId,
        instance_id: EntityInstanceId,
        def_id: CardDefId,
        reserve_spent: u32,
    },
    ReactionPassed {
        responder: PlayerId,
    },
    ActionCancelled {
        reason: String,
    },
    DamagePrevented {
        target: TargetRef,
        amount: i32,
        reason: String,
    },
    DamageDealt {
        source: Option<TargetRef>,
        target: TargetRef,
        raw_amount: i32,
        effective_amount: i32,
    },
    Healed {
        target: TargetRef,
        amount: i32,
    },
    StatsModified {
        entity_id: EntityInstanceId,
        attack: i32,
        health: i32,
        max_health: i32,
    },
    StatusApplied {
        target: TargetRef,
        status: StatusKind,
    },
    EntitySilenced {
        entity_id: EntityInstanceId,
    },
    DeathPrevented {
        entity_id: EntityInstanceId,
        remaining_health: i32,
    },
    CreatureDied {
        owner: PlayerId,
        entity_id: EntityInstanceId,
        def_id: CardDefId,
    },
    CreatureExiled {
        owner: PlayerId,
        entity_id: EntityInstanceId,
        def_id: CardDefId,
    },
    CreatureTransformed {
        entity_id: EntityInstanceId,
        into_def_id: CardDefId,
    },
    WeaponEquipped {
        player: PlayerId,
        def_id: CardDefId,
        attack: i32,
        durability: u32,
    },
    SovereignPowerUsed {
        player: PlayerId,
        sovereign_id: String,
    },
    TurnEnded {
        player: PlayerId,
        reaction_reserve_saved: u32,
    },
    MatchEnded {
        outcome: MatchOutcome,
    },
}

/// Complete deterministic replay artifact (reproducible bit-for-bit from `seed` + `commands`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchReplay {
    pub match_id: String,
    pub ruleset: RulesetConfig,
    pub catalog_version: u32,
    pub seed: u64,
    pub seed_commitment: String,
    pub player_sovereigns: [String; 2],
    pub initial_decks: [Vec<CardDefId>; 2],
    pub commands: Vec<RuleCommandEnvelope>,
    pub events: Vec<RuleEvent>,
    pub outcome: Option<MatchOutcome>,
}
