//! Declarative card, sovereign, and effect catalog with the 26 atomic engine operations.
//!
//! Card definitions are pure versioned data (JSON/RON) — zero arbitrary code execution.

use crate::types::{
    CardDefId, CardType, Keyword, Rarity, ReactionTrigger, RuleError, StatusKind, TargetFilter,
    TriggerKind, UsageScope,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The 26 atomic, validated engine operations usable by declarative card & sovereign effects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleOp {
    /// 1. Inflict damage to resolved target(s).
    DealDamage { amount: i32, pierce_armor: bool },
    /// 2. Heal target(s) up to max health.
    Heal { amount: i32 },
    /// 3. Summon a creature by card definition ID onto owner's board.
    Summon { card_def_id: CardDefId, count: u8 },
    /// 4. Destroy target creature(s) (moves to graveyard and triggers OnDeath).
    Destroy,
    /// 5. Exile target creature(s) (removes permanently without graveyard or OnDeath).
    Exile,
    /// 6. Owner draws `count` cards from their deck.
    DrawCard { count: u8 },
    /// 7. Owner discards `count` cards (deterministic selection from hand).
    DiscardCard { count: u8 },
    /// 8. Generate a new card instance directly into owner's hand.
    CreateCard { card_def_id: CardDefId, count: u8 },
    /// 9. Copy target entity's definition into owner's hand.
    CopyCard,
    /// 10. Modify attack and/or health of target creature(s).
    ModifyStats { attack_delta: i32, health_delta: i32 },
    /// 11. Apply a status effect to target(s).
    ApplyStatus { status: StatusKind },
    /// 12. Remove negative/removable statuses (Purify).
    RemoveStatus { only_negative: bool },
    /// 13. Silence target creature(s): strip keywords, buffs, triggers, and statuses.
    Silence,
    /// 14. Transform target creature into another card definition.
    Transform { into_card_def_id: CardDefId },
    /// 15. Resurrect the most recently destroyed friendly creature from graveyard (never from Exile).
    Resurrect { count: u8 },
    /// 16. Grant temporary or permanent energy (capped by ruleset).
    ModifyEnergy { delta: i32, permanent: bool },
    /// 17. Modify the energy cost of the next matching card in hand.
    ModifyCost { delta: i32, card_type: Option<CardType> },
    /// 18. Equip a weapon onto owner's Sovereign.
    EquipWeapon { attack: i32, durability: u32 },
    /// 19. Shuffle a generated card definition into owner's deck.
    ShuffleIntoDeck { card_def_id: CardDefId, count: u8 },
    /// 20. Choose one branch from a declarative list of sub-operations (index selected by command).
    ChooseOne { options: Vec<Box<RuleOp>> },
    /// 21. Apply a sub-operation to a deterministically chosen random legal target.
    SelectRandomTarget { filter: TargetFilter, op: Box<RuleOp> },
    /// 22. Schedule a delayed effect (Ritual / Channeling) to fire after `delay_own_turns`.
    ScheduleEffect { delay_own_turns: u32, op: Box<RuleOp> },
    /// 23. Prevent up to `amount` incoming damage on the currently pending action (Reaction / Shield).
    PreventDamage { amount: i32 },
    /// 24. Redirect the currently pending action's target to a legal ally/self.
    RedirectDamage,
    /// 25. Prevent lethal death and keep entity alive at `remaining_health` (e.g. Aurelius).
    PreventDeath { remaining_health: i32 },
    /// 26. Force an immediate win/draw condition evaluation (or grant Sovereign armor).
    CheckWinCondition { bonus_armor: i32 },
}

/// A declarative triggered ability attached to a card or Sovereign power.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectSpec {
    pub trigger: TriggerKind,
    pub target: TargetFilter,
    pub op: RuleOp,
    #[serde(default = "default_usage_scope")]
    pub usage_scope: UsageScope,
    #[serde(default = "default_usage_limit")]
    pub usage_limit: u32,
}

fn default_usage_scope() -> UsageScope {
    UsageScope::Unlimited
}

fn default_usage_limit() -> u32 {
    1
}

/// Optional asset metadata references for the client renderer/audio (ignored by headless rules).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardAssetsMeta {
    pub artwork: String,
    pub summon_vfx: String,
    pub voice_set: String,
}

/// Declarative, versioned definition of a card in any game built on `luro-rules`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardDefinition {
    pub id: CardDefId,
    pub version: u32,
    pub name_key: String,
    pub description_key: String,
    pub faction: String,
    pub card_type: CardType,
    pub rarity: Rarity,
    pub expansion: String,
    pub cost: u32,
    pub attack: i32,
    pub health: i32,
    #[serde(default)]
    pub durability: u32,
    #[serde(default)]
    pub tribes: Vec<String>,
    #[serde(default)]
    pub keywords: BTreeSet<Keyword>,
    /// If `card_type == Reaction`, specifies which reaction triggers this card can answer.
    #[serde(default)]
    pub reaction_triggers: Vec<ReactionTrigger>,
    /// Target required when playing this card from hand (`TargetFilter::None` if untargeted).
    #[serde(default = "default_none_target")]
    pub play_target: TargetFilter,
    #[serde(default)]
    pub effects: Vec<EffectSpec>,
    #[serde(default)]
    pub assets: CardAssetsMeta,
    #[serde(default = "default_true")]
    pub collectible: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_none_target() -> TargetFilter {
    TargetFilter::None
}

fn default_true() -> bool {
    true
}

impl CardDefinition {
    pub fn creature(
        id: impl Into<String>,
        faction: impl Into<String>,
        rarity: Rarity,
        cost: u32,
        attack: i32,
        health: i32,
    ) -> Self {
        let id_s = id.into();
        Self {
            name_key: format!("cards.{id_s}.name"),
            description_key: format!("cards.{id_s}.desc"),
            id: id_s,
            version: 1,
            faction: faction.into(),
            card_type: CardType::Creature,
            rarity,
            expansion: "Core".into(),
            cost,
            attack,
            health,
            durability: 0,
            tribes: Vec::new(),
            keywords: BTreeSet::new(),
            reaction_triggers: Vec::new(),
            play_target: TargetFilter::None,
            effects: Vec::new(),
            assets: CardAssetsMeta::default(),
            collectible: true,
            enabled: true,
        }
    }

    pub fn spell(
        id: impl Into<String>,
        faction: impl Into<String>,
        rarity: Rarity,
        cost: u32,
        play_target: TargetFilter,
        op: RuleOp,
    ) -> Self {
        let id_s = id.into();
        Self {
            name_key: format!("cards.{id_s}.name"),
            description_key: format!("cards.{id_s}.desc"),
            id: id_s,
            version: 1,
            faction: faction.into(),
            card_type: CardType::Spell,
            rarity,
            expansion: "Core".into(),
            cost,
            attack: 0,
            health: 0,
            durability: 0,
            tribes: Vec::new(),
            keywords: BTreeSet::new(),
            reaction_triggers: Vec::new(),
            play_target,
            effects: vec![EffectSpec {
                trigger: TriggerKind::OnPlay,
                target: play_target,
                op,
                usage_scope: UsageScope::Unlimited,
                usage_limit: 1,
            }],
            assets: CardAssetsMeta::default(),
            collectible: true,
            enabled: true,
        }
    }

    pub fn reaction(
        id: impl Into<String>,
        faction: impl Into<String>,
        rarity: Rarity,
        cost: u32,
        triggers: Vec<ReactionTrigger>,
        op: RuleOp,
    ) -> Self {
        let id_s = id.into();
        Self {
            name_key: format!("cards.{id_s}.name"),
            description_key: format!("cards.{id_s}.desc"),
            id: id_s,
            version: 1,
            faction: faction.into(),
            card_type: CardType::Reaction,
            rarity,
            expansion: "Core".into(),
            cost,
            attack: 0,
            health: 0,
            durability: 0,
            tribes: Vec::new(),
            keywords: BTreeSet::new(),
            reaction_triggers: triggers,
            play_target: TargetFilter::None,
            effects: vec![EffectSpec {
                trigger: TriggerKind::OnReaction,
                target: TargetFilter::PendingActionTarget,
                op,
                usage_scope: UsageScope::Unlimited,
                usage_limit: 1,
            }],
            assets: CardAssetsMeta::default(),
            collectible: true,
            enabled: true,
        }
    }

    pub fn with_keyword(mut self, kw: Keyword) -> Self {
        self.keywords.insert(kw);
        self
    }

    pub fn with_effect(mut self, eff: EffectSpec) -> Self {
        self.effects.push(eff);
        self
    }

    pub fn with_play_target(mut self, target: TargetFilter) -> Self {
        self.play_target = target;
        self
    }
}

/// Declarative definition of a Sovereign / Hero and its once-per-turn special power.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SovereignDefinition {
    pub id: String,
    pub name_key: String,
    pub faction: String,
    pub power_cost: u32,
    pub power_target: TargetFilter,
    pub power_op: RuleOp,
}

/// Versioned declarative catalog holding all cards and Sovereigns for a game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardCatalog {
    pub catalog_version: u32,
    pub cards: BTreeMap<CardDefId, CardDefinition>,
    pub sovereigns: BTreeMap<String, SovereignDefinition>,
}

impl CardCatalog {
    pub fn new(catalog_version: u32) -> Self {
        Self {
            catalog_version,
            cards: BTreeMap::new(),
            sovereigns: BTreeMap::new(),
        }
    }

    pub fn register_card(&mut self, def: CardDefinition) {
        self.cards.insert(def.id.clone(), def);
    }

    pub fn register_sovereign(&mut self, sov: SovereignDefinition) {
        self.sovereigns.insert(sov.id.clone(), sov);
    }

    pub fn get_card(&self, id: &str) -> Result<&CardDefinition, RuleError> {
        self.cards
            .get(id)
            .ok_or_else(|| RuleError::UnknownCardDef(id.to_string()))
    }

    pub fn get_sovereign(&self, id: &str) -> Option<&SovereignDefinition> {
        self.sovereigns.get(id)
    }

    /// Validates all cross-references (e.g. `Summon` / `Transform` / `CreateCard` targets exist,
    /// creatures have positive health, reactions declare triggers).
    pub fn validate(&self) -> Result<(), RuleError> {
        for (id, card) in &self.cards {
            if id.is_empty() {
                return Err(RuleError::InvalidCatalog("empty card id".into()));
            }
            if card.card_type == CardType::Creature && card.health <= 0 {
                return Err(RuleError::InvalidCatalog(format!(
                    "creature '{id}' must have positive health"
                )));
            }
            if card.card_type == CardType::Reaction && card.reaction_triggers.is_empty() {
                return Err(RuleError::InvalidCatalog(format!(
                    "reaction card '{id}' must declare at least one reaction_trigger"
                )));
            }
            for eff in &card.effects {
                self.validate_op(&eff.op, id)?;
            }
        }
        for (sid, sov) in &self.sovereigns {
            self.validate_op(&sov.power_op, sid)?;
        }
        Ok(())
    }

    fn validate_op(&self, op: &RuleOp, owner: &str) -> Result<(), RuleError> {
        match op {
            RuleOp::Summon { card_def_id, .. }
            | RuleOp::CreateCard { card_def_id, .. }
            | RuleOp::Transform { into_card_def_id: card_def_id }
            | RuleOp::ShuffleIntoDeck { card_def_id, .. } => {
                if !self.cards.contains_key(card_def_id) {
                    return Err(RuleError::InvalidCatalog(format!(
                        "'{owner}' references missing card_def_id '{card_def_id}'"
                    )));
                }
            }
            RuleOp::ChooseOne { options } => {
                if options.is_empty() {
                    return Err(RuleError::InvalidCatalog(format!(
                        "'{owner}' has empty ChooseOne options"
                    )));
                }
                for sub in options {
                    self.validate_op(sub, owner)?;
                }
            }
            RuleOp::SelectRandomTarget { op: sub, .. } | RuleOp::ScheduleEffect { op: sub, .. } => {
                self.validate_op(sub, owner)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Serializes the catalog to pretty JSON for versioned CDN manifests and editors.
    pub fn to_json_pretty(&self) -> Result<String, RuleError> {
        serde_json::to_string_pretty(self).map_err(|e| RuleError::InvalidCatalog(e.to_string()))
    }

    /// Deserializes and validates a catalog from JSON.
    pub fn from_json(raw: &str) -> Result<Self, RuleError> {
        let cat: Self =
            serde_json::from_str(raw).map_err(|e| RuleError::InvalidCatalog(e.to_string()))?;
        cat.validate()?;
        Ok(cat)
    }

    /// Serializes the catalog to pretty RON (matching Luro's native `.lscene` / `.lmat` format).
    pub fn to_ron_pretty(&self) -> Result<String, RuleError> {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|e| RuleError::InvalidCatalog(e.to_string()))
    }

    /// Deserializes and validates a catalog from RON.
    pub fn from_ron(raw: &str) -> Result<Self, RuleError> {
        let cat: Self =
            ron::from_str(raw).map_err(|e| RuleError::InvalidCatalog(e.to_string()))?;
        cat.validate()?;
        Ok(cat)
    }
}
