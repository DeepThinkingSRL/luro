//! Authoritative match state, partial anti-cheat `PlayerView`, and `SpectatorView` projections.

use crate::catalog::RuleOp;
use crate::rng::DeterministicRng;
use crate::types::{
    CardDefId, CardType, EntityInstanceId, Keyword, PlayerId, ReactionTrigger, RulesetConfig,
    StatusKind, TargetRef,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Final outcome of a completed match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MatchOutcome {
    Winner { player: PlayerId, reason: String },
    Draw { reason: String },
}

/// High-level lifecycle status of a match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MatchStatus {
    Mulligan,
    InProgress,
    Finished(MatchOutcome),
}

/// Runtime instance of a card/creature/artifact/trap inside a match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardInstance {
    pub instance_id: EntityInstanceId,
    pub def_id: CardDefId,
    pub owner: PlayerId,
    pub controller: PlayerId,
    pub cost: u32,
    pub attack: i32,
    pub base_attack: i32,
    pub health: i32,
    pub max_health: i32,
    pub keywords: BTreeSet<Keyword>,
    pub statuses: Vec<StatusKind>,
    pub summoned_on_turn: u32,
    pub attacks_used_this_turn: u32,
    pub silenced: bool,
    pub reborn_spent: bool,
    pub frenzy_triggered: bool,
    /// Effect index -> times triggered in this match (for `UsageScope::PerMatch`).
    pub effect_uses_match: BTreeMap<usize, u32>,
    /// Effect index -> times triggered this turn (for `UsageScope::PerTurn`).
    pub effect_uses_turn: BTreeMap<usize, u32>,
}

impl CardInstance {
    pub fn has_keyword(&self, kw: Keyword) -> bool {
        self.keywords.contains(&kw)
    }

    pub fn has_shield(&self) -> bool {
        self.keywords.contains(&Keyword::Shield)
            || self.statuses.iter().any(|s| matches!(s, StatusKind::Shield))
    }

    pub fn consume_shield(&mut self) -> bool {
        let removed_kw = self.keywords.remove(&Keyword::Shield);
        let before = self.statuses.len();
        self.statuses.retain(|s| !matches!(s, StatusKind::Shield));
        removed_kw || self.statuses.len() < before
    }

    pub fn is_stealthed(&self) -> bool {
        self.keywords.contains(&Keyword::Stealth)
            || self.statuses.iter().any(|s| matches!(s, StatusKind::Stealth))
    }

    pub fn remove_stealth(&mut self) {
        self.keywords.remove(&Keyword::Stealth);
        self.statuses.retain(|s| !matches!(s, StatusKind::Stealth));
    }

    pub fn is_frozen(&self) -> bool {
        self.keywords.contains(&Keyword::Frozen)
            || self.statuses.iter().any(|s| matches!(s, StatusKind::Frozen { .. }))
    }

    pub fn is_immune(&self) -> bool {
        self.keywords.contains(&Keyword::Immune)
            || self.statuses.iter().any(|s| matches!(s, StatusKind::Immune { .. }))
    }

    pub fn is_sealed(&self) -> bool {
        self.statuses.iter().any(|s| matches!(s, StatusKind::Sealed { .. }))
    }
}

/// Active weapon equipped on a Sovereign.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeaponState {
    pub def_id: CardDefId,
    pub attack: i32,
    pub durability: u32,
}

/// Complete state of a single player inside a match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerState {
    pub id: PlayerId,
    pub sovereign_id: String,
    pub health: i32,
    pub max_health: i32,
    pub armor: i32,
    pub natural_energy: u32,
    pub current_energy: u32,
    pub reaction_reserve: u32,
    pub reactions_used_this_enemy_turn: u32,
    pub own_turns_taken: u32,
    pub fatigue_counter: u32,
    pub has_initiative_token: bool,
    pub used_reorganize: bool,
    pub sovereign_power_used_this_turn: bool,
    pub sovereign_attacks_this_turn: u32,
    pub next_card_cost_mods: Vec<(i32, Option<CardType>)>,
    pub mulligan_done: bool,
    pub deck: Vec<CardInstance>,
    pub hand: Vec<CardInstance>,
    /// Ordered compactable creature slots (`0..max_board_slots`).
    pub board: Vec<CardInstance>,
    pub graveyard: Vec<CardInstance>,
    pub exile: Vec<CardInstance>,
    pub weapon: Option<WeaponState>,
    pub artifacts: Vec<CardInstance>,
    pub traps: Vec<CardInstance>,
    pub sovereign_statuses: Vec<StatusKind>,
}

/// Action declared and waiting for an optional tactical reaction window before final resolution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PendingAction {
    SpellCast {
        caster: PlayerId,
        card: CardInstance,
        target: Option<TargetRef>,
        choose_option: Option<usize>,
        damage_prevention: i32,
        redirected_target: Option<TargetRef>,
    },
    Attack {
        attacker_owner: PlayerId,
        attacker: TargetRef,
        target: TargetRef,
        damage_prevention: i32,
        redirected_target: Option<TargetRef>,
    },
}

/// Open tactical reaction window during an enemy's turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionWindow {
    pub responder: PlayerId,
    pub trigger: ReactionTrigger,
    pub pending: PendingAction,
    pub legal_reaction_ids: Vec<EntityInstanceId>,
}

/// Delayed effect (Ritual / Channeling) scheduled to fire on a future own turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledEffect {
    pub owner: PlayerId,
    pub source_def_id: CardDefId,
    pub fire_on_own_turn: u32,
    pub target: Option<TargetRef>,
    pub op: RuleOp,
}

/// Complete authoritative match state (server/engine internal — never send raw to clients!).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchState {
    pub match_id: String,
    pub ruleset: RulesetConfig,
    pub catalog_version: u32,
    pub state_version: u64,
    pub event_seq: u64,
    pub turn_number: u32,
    pub active_player: PlayerId,
    pub status: MatchStatus,
    pub players: Vec<PlayerState>,
    pub global_territory: Option<CardInstance>,
    pub reaction_window: Option<ReactionWindow>,
    pub scheduled_effects: Vec<ScheduledEffect>,
    pub next_entity_id: EntityInstanceId,
    pub seed_commitment: String,
    pub rng: DeterministicRng,
    /// Processed idempotency keys (`command_id` -> event range start..end) for safe retries.
    pub processed_commands: BTreeMap<String, (usize, usize)>,
}

/// Publicly visible summary of a player (never exposes private hand cards, deck order, or traps).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicPlayerProjection {
    pub id: PlayerId,
    pub sovereign_id: String,
    pub health: i32,
    pub max_health: i32,
    pub armor: i32,
    pub natural_energy: u32,
    pub current_energy: u32,
    pub reaction_reserve: u32,
    pub deck_count: usize,
    pub hand_count: usize,
    pub trap_count: usize,
    pub board: Vec<CardInstance>,
    pub graveyard: Vec<CardInstance>,
    pub exile: Vec<CardInstance>,
    pub weapon: Option<WeaponState>,
    pub artifacts: Vec<CardInstance>,
    pub sovereign_statuses: Vec<StatusKind>,
    #[serde(default)]
    pub mulligan_done: bool,
}

/// Anti-cheat partial projection tailored strictly for `viewer` (no enemy hand, no traps, no RNG seed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerView {
    pub viewer: PlayerId,
    pub match_id: String,
    pub state_version: u64,
    pub turn_number: u32,
    pub active_player: PlayerId,
    pub status: MatchStatus,
    pub seed_commitment: String,
    pub own_hand: Vec<CardInstance>,
    pub own_traps: Vec<CardInstance>,
    pub own_has_initiative_token: bool,
    pub own_can_reorganize: bool,
    pub own_sovereign_power_available: bool,
    pub players: Vec<PublicPlayerProjection>,
    pub global_territory: Option<CardInstance>,
    /// Populated with legal reaction IDs ONLY if `viewer` is the active responder.
    pub reaction_prompt: Option<(ReactionTrigger, Vec<EntityInstanceId>)>,
}

/// Spectator projection (supports delayed live broadcast with hidden hands or authorized replay mode).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpectatorView {
    pub match_id: String,
    pub state_version: u64,
    pub turn_number: u32,
    pub active_player: PlayerId,
    pub status: MatchStatus,
    pub players: Vec<PublicPlayerProjection>,
    pub revealed_hands: Option<Vec<Vec<CardInstance>>>,
    pub global_territory: Option<CardInstance>,
    pub reaction_pending: bool,
}

impl MatchState {
    fn public_projection(p: &PlayerState) -> PublicPlayerProjection {
        PublicPlayerProjection {
            id: p.id,
            sovereign_id: p.sovereign_id.clone(),
            health: p.health,
            max_health: p.max_health,
            armor: p.armor,
            natural_energy: p.natural_energy,
            current_energy: p.current_energy,
            reaction_reserve: p.reaction_reserve,
            deck_count: p.deck.len(),
            hand_count: p.hand.len(),
            trap_count: p.traps.len(),
            board: p.board.clone(),
            graveyard: p.graveyard.clone(),
            exile: p.exile.clone(),
            weapon: p.weapon.clone(),
            artifacts: p.artifacts.clone(),
            sovereign_statuses: p.sovereign_statuses.clone(),
            mulligan_done: p.mulligan_done,
        }
    }

    /// Generates an anti-cheat `PlayerView` guaranteed to never leak hidden opponent information or RNG seed.
    pub fn project_for_player(&self, viewer: PlayerId) -> PlayerView {
        let me = &self.players[viewer as usize];
        let can_reorg = self.ruleset.allow_hand_reorganize
            && !me.used_reorganize
            && me.own_turns_taken >= self.ruleset.reorganize_min_own_turn
            && me.own_turns_taken <= self.ruleset.reorganize_max_own_turn
            && me.current_energy >= self.ruleset.reorganize_energy_cost
            && !me.hand.is_empty()
            && !me.deck.is_empty();

        let reaction_prompt = self.reaction_window.as_ref().and_then(|rw| {
            if rw.responder == viewer {
                Some((rw.trigger, rw.legal_reaction_ids.clone()))
            } else {
                None
            }
        });

        PlayerView {
            viewer,
            match_id: self.match_id.clone(),
            state_version: self.state_version,
            turn_number: self.turn_number,
            active_player: self.active_player,
            status: self.status.clone(),
            seed_commitment: self.seed_commitment.clone(),
            own_hand: me.hand.clone(),
            own_traps: me.traps.clone(),
            own_has_initiative_token: me.has_initiative_token,
            own_can_reorganize: can_reorg,
            own_sovereign_power_available: !me.sovereign_power_used_this_turn
                && me.current_energy >= self.ruleset.sovereign_power_cost,
            players: self.players.iter().map(Self::public_projection).collect(),
            global_territory: self.global_territory.clone(),
            reaction_prompt,
        }
    }

    /// Generates a `SpectatorView` for live delayed broadcast (`reveal_hands = false`) or replays (`true`).
    pub fn project_for_spectator(&self, reveal_hands: bool) -> SpectatorView {
        SpectatorView {
            match_id: self.match_id.clone(),
            state_version: self.state_version,
            turn_number: self.turn_number,
            active_player: self.active_player,
            status: self.status.clone(),
            players: self.players.iter().map(Self::public_projection).collect(),
            revealed_hands: if reveal_hands {
                Some(self.players.iter().map(|p| p.hand.clone()).collect())
            } else {
                None
            },
            global_territory: self.global_territory.clone(),
            reaction_pending: self.reaction_window.is_some(),
        }
    }
}
