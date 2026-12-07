//! Core data types, configurable ruleset parameters, zones, keywords, and error types for `luro-rules`.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Stable index of a player in a match (`0`, `1`, ...).
pub type PlayerId = u8;

/// Monotonic match-scoped runtime ID for card instances, creatures, weapons, artifacts, and traps.
pub type EntityInstanceId = u64;

/// Stable string identifier for a card definition (e.g. `"celestial_aurelius_001"`).
pub type CardDefId = String;

/// Errors returned by rule validation, catalog verification, or command execution.
#[derive(Debug, Error, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleError {
    #[error("invalid catalog: {0}")]
    InvalidCatalog(String),
    #[error("unknown card definition '{0}'")]
    UnknownCardDef(String),
    #[error("unknown entity instance {0}")]
    UnknownEntity(EntityInstanceId),
    #[error("match is not in expected phase: {0}")]
    InvalidPhase(String),
    #[error("not player {0}'s turn or priority")]
    NotYourTurn(PlayerId),
    #[error("state version mismatch: expected {expected}, actual {actual}")]
    StateVersionMismatch { expected: u64, actual: u64 },
    #[error("insufficient energy: need {required}, have {available}")]
    InsufficientEnergy { required: u32, available: u32 },
    #[error("board is full (max {0} slots)")]
    BoardFull(usize),
    #[error("invalid board position {0}")]
    InvalidBoardPosition(usize),
    #[error("invalid target: {0}")]
    InvalidTarget(String),
    #[error("illegal action: {0}")]
    IllegalAction(String),
    #[error("effect resolution safety limit exceeded: {0}")]
    LoopLimitExceeded(String),
}

/// Configurable ruleset for any turn-based card/strategy game built on `luro-rules`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RulesetConfig {
    pub ruleset_id: String,
    pub ruleset_version: u32,
    pub player_count: u8,
    pub starting_health: i32,
    pub deck_size: usize,
    pub max_copies_ordinary: usize,
    pub max_copies_legendary: usize,
    pub max_board_slots: usize,
    pub max_hand_size: usize,
    pub max_artifacts: usize,
    pub max_traps: usize,
    pub starting_energy: u32,
    pub max_natural_energy: u32,
    pub max_total_energy_cap: u32,
    /// Max unspent energy converted into reaction reserve at end of turn (default 2).
    pub max_reaction_reserve: u32,
    /// Max manual reactions a player may cast during a single enemy turn (default 2).
    pub max_reactions_per_enemy_turn: u32,
    /// Starting hand size for Player 0 (first) and Player 1 (second).
    pub starting_hand_first: usize,
    pub starting_hand_second: usize,
    /// Whether second player receives a non-card consumable +1 temp energy initiative token.
    pub second_player_initiative_token: bool,
    /// Experimental hand reorganization window (inclusive own turn range, e.g. turns 2..=5, cost 1 energy, once per match).
    pub allow_hand_reorganize: bool,
    pub reorganize_min_own_turn: u32,
    pub reorganize_max_own_turn: u32,
    pub reorganize_energy_cost: u32,
    /// Sovereign/Hero power base energy cost (default 2) and uses per own turn (default 1).
    pub sovereign_power_cost: u32,
    /// Turn clock in seconds (stored for authoritative server & UI timers).
    pub turn_clock_seconds: u32,
    /// Reaction decision window in seconds.
    pub reaction_clock_seconds: u32,
    /// Absolute turn limit (individual turns) before a match ends in a draw.
    pub max_total_turns: u32,
    /// Hard safety limits against infinite trigger loops.
    pub max_effect_depth: u32,
    pub max_events_per_command: usize,
}

impl Default for RulesetConfig {
    fn default() -> Self {
        Self {
            ruleset_id: "luro.ccg.standard".into(),
            ruleset_version: 1,
            player_count: 2,
            starting_health: 30,
            deck_size: 30,
            max_copies_ordinary: 2,
            max_copies_legendary: 1,
            max_board_slots: 7,
            max_hand_size: 10,
            max_artifacts: 2,
            max_traps: 3,
            starting_energy: 1,
            max_natural_energy: 10,
            max_total_energy_cap: 12,
            max_reaction_reserve: 2,
            max_reactions_per_enemy_turn: 2,
            starting_hand_first: 3,
            starting_hand_second: 4,
            second_player_initiative_token: true,
            allow_hand_reorganize: true,
            reorganize_min_own_turn: 2,
            reorganize_max_own_turn: 5,
            reorganize_energy_cost: 1,
            sovereign_power_cost: 2,
            turn_clock_seconds: 60,
            reaction_clock_seconds: 8,
            max_total_turns: 60,
            max_effect_depth: 16,
            max_events_per_command: 256,
        }
    }
}

/// Logical zone where an entity/card can reside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ZoneKind {
    Deck,
    Hand,
    Board,
    Graveyard,
    Exile,
    Weapon,
    Artifacts,
    Traps,
    Quest,
    Territory,
    Sovereign,
}

/// Card archetypes supported natively by the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CardType {
    Creature,
    Spell,
    Weapon,
    Artifact,
    Enchantment,
    Trap,
    Reaction,
    Ritual,
    Territory,
    Quest,
    Transformation,
    Relic,
}

/// Card rarity tiers (never grants raw combat superiority; drives deck copy limits & crafting).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Rarity {
    Common,
    Uncommon,
    Rare,
    Epic,
    Legendary,
}

/// Built-in combat & strategic keywords with formal deterministic semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Keyword {
    /// Enemies must prioritize attacking creatures with Guard.
    Guard,
    /// Absorbs the next positive damage instance (also blocks Poison from that hit).
    Shield,
    /// May attack enemy creatures on the turn it is summoned.
    Assault,
    /// May attack any legal target (including Sovereign) immediately on summon.
    Charge,
    /// May attack twice per own turn.
    DoubleAttack,
    /// Cannot be directly targeted by enemy attacks or spells until it attacks or is revealed.
    Stealth,
    /// Destroys any creature that takes positive combat damage from this entity.
    Poison,
    /// Heals owner's Sovereign by the effective damage dealt.
    Drain,
    /// Skips its next opportunity to attack.
    Frozen,
    /// Deals burn damage at the end of its owner's turn.
    Burn,
    /// Deals periodic bleed damage for a defined duration.
    Bleed,
    /// Heals at the start of its owner's turn.
    Regeneration,
    /// Cannot take damage while active.
    Immune,
    /// Re-summons once with 1 health after dying.
    Reborn,
    /// Triggers bonus on killing a creature in combat.
    Execute,
    /// Ignores armor when damaging a Sovereign.
    Pierce,
    /// Triggers when surviving damage for the first time.
    Frenzy,
}

/// Removable or timed status effects tracked on creatures or Sovereigns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StatusKind {
    Frozen { turns_remaining: u8 },
    Burn { damage: i32, turns_remaining: u8 },
    Bleed { damage: i32, turns_remaining: u8 },
    Regeneration { amount: i32 },
    Immune { turns_remaining: u8 },
    Stealth,
    Shield,
    Poison,
    Sealed { turns_remaining: u8 },
    Curse { damage: i32, turns_remaining: u8 },
    Barrier { amount: i32 },
}

/// Event hooks that activate declarative card effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TriggerKind {
    /// Activated when played from hand (Battlecry / Spell resolution).
    OnPlay,
    /// Activated when summoned onto the board by any means (Landing).
    OnSummon,
    /// Activated when this entity declares an attack.
    OnAttack,
    /// Activated immediately before lethal damage would destroy this entity.
    BeforeDamageDeath,
    /// Activated when this entity dies (Last Breath / Deathrattle).
    OnDeath,
    /// Activated when owner starts their turn.
    OnTurnStart,
    /// Activated when owner ends their turn.
    OnTurnEnd,
    /// Activated when owner casts a spell.
    OnSpellCast,
    /// Activated when this reaction card responds during a ReactionWindow.
    OnReaction,
    /// Activated after surviving non-lethal damage (Frenzy / Retaliate).
    OnSurviveDamage,
    /// Activated when destroying an enemy creature in combat (Execute).
    OnKill,
}

/// Usage cap for triggered abilities (e.g. Aurelius survives death once per match).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UsageScope {
    Unlimited,
    PerTurn,
    PerMatch,
}

/// Legal target reference for commands and effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TargetRef {
    Sovereign(PlayerId),
    Entity(EntityInstanceId),
}

/// Target filter declared on a card or effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TargetFilter {
    None,
    SelfEntity,
    OwnSovereign,
    EnemySovereign,
    AnyCharacter,
    AnyEnemy,
    AnyAlly,
    AnyCreature,
    EnemyCreature,
    FriendlyCreature,
    AllEnemyCreatures,
    AllFriendlyCreatures,
    AllCreatures,
    PendingActionTarget,
    PendingActionSource,
}

/// What kind of reaction window is currently open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReactionTrigger {
    SpellCast,
    AttackDeclared,
    AllyTargeted,
}
