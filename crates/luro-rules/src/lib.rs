//! `luro-rules` — Generic deterministic rules engine addon for CCGs, deckbuilders, auto-battlers,
//! and turn-based strategy games built on Luro Engine.
//!
//! Zero GPU, UI, filesystem, or network dependencies: runs identically in the Luro game client,
//! headless balance simulators, CI tests, WASM builds, and authoritative multiplayer servers.

pub mod catalog;
pub mod commands;
pub mod engine;
pub mod rng;
pub mod state;
pub mod types;

#[cfg(test)]
mod tests;

pub use catalog::{CardAssetsMeta, CardCatalog, CardDefinition, EffectSpec, RuleOp, SovereignDefinition};
pub use commands::{MatchReplay, RuleCommand, RuleCommandEnvelope, RuleEvent, RuleEventKind};
pub use engine::RuleEngine;
pub use rng::DeterministicRng;
pub use state::{
    CardInstance, MatchOutcome, MatchState, MatchStatus, PendingAction, PlayerState, PlayerView,
    PublicPlayerProjection, ReactionWindow, ScheduledEffect, SpectatorView, WeaponState,
};
pub use types::{
    CardDefId, CardType, EntityInstanceId, Keyword, PlayerId, Rarity, ReactionTrigger, RuleError,
    RulesetConfig, StatusKind, TargetFilter, TargetRef, TriggerKind, UsageScope, ZoneKind,
};
