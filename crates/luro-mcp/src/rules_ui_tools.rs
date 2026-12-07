//! Sprint v5.7 MCP Tools for `luro-rules` and `luro-ui`:
//! - `luro_rules_define_card`
//! - `luro_rules_validate_catalog`
//! - `luro_rules_simulate_matches`
//! - `luro_rules_inspect_replay`
//! - `luro_ui_generate_screen`

use luro_rules::{
    BalanceSimulator, BotDifficulty, CardAssetsMeta, CardCatalog, CardDefinition, CardType,
    DeckList, DeterministicRng, EffectSpec, GameFormat, Keyword, MatchReplay, MatchStatus, Rarity,
    ReactionTrigger, RuleBot, RuleCommandEnvelope, RuleEngine, RulesetConfig, SovereignDefinition,
    TargetFilter,
};
use luro_ui::{I18nCatalog, ScreenId, ScreenNode, UiScreenDocument};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub fn rules_ui_tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "luro_rules_define_card",
            "description": "Creates or updates a declarative card (and optionally a Sovereign) inside a versioned luro-rules CardCatalog (.json/.ron) and validates schema consistency.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "catalog_path": { "type": "string", "description": "Path to cards catalog .json or .ron file (created if missing)" },
                    "card": { "type": "object", "description": "Optional full CardDefinition JSON object" },
                    "sovereign": { "type": "object", "description": "Optional SovereignDefinition JSON object to register/update" },
                    "id": { "type": "string", "description": "Card ID when using shorthand fields" },
                    "name_key": { "type": "string" },
                    "description_key": { "type": "string" },
                    "faction": { "type": "string" },
                    "card_type": { "type": "string", "enum": ["Creature", "Spell", "Weapon", "Artifact", "Enchantment", "Trap", "Reaction", "Ritual", "Territory", "Quest", "Transformation", "Relic"] },
                    "rarity": { "type": "string", "enum": ["Common", "Uncommon", "Rare", "Epic", "Legendary"] },
                    "expansion": { "type": "string" },
                    "cost": { "type": "integer" },
                    "attack": { "type": "integer" },
                    "health": { "type": "integer" },
                    "durability": { "type": "integer" },
                    "tribes": { "type": "array", "items": { "type": "string" } },
                    "keywords": { "type": "array", "items": { "type": "string" } },
                    "reaction_triggers": { "type": "array", "items": { "type": "string" } },
                    "play_target": { "type": "object" },
                    "effects": { "type": "array", "items": { "type": "object" } },
                    "assets": { "type": "object" },
                    "collectible": { "type": "boolean" },
                    "enabled": { "type": "boolean" },
                    "bump_catalog_version": { "type": "boolean" },
                    "defer_validation": { "type": "boolean", "description": "Save even if cross-referenced token cards have not been created yet" }
                },
                "required": ["catalog_path"]
            }
        }),
        json!({
            "name": "luro_rules_validate_catalog",
            "description": "Audits a luro-rules CardCatalog (.json/.ron) for structural integrity, broken cross-references, missing artwork paths, balance anomalies, and optional deck legality.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "catalog_path": { "type": "string" },
                    "project_root": { "type": "string", "description": "Optional root folder to verify card artwork asset paths exist on disk" },
                    "ruleset": { "type": "object", "description": "Optional RulesetConfig override" },
                    "decks": { "type": "array", "items": { "type": "object" }, "description": "Optional DeckList objects to validate against the catalog" }
                },
                "required": ["catalog_path"]
            }
        }),
        json!({
            "name": "luro_rules_simulate_matches",
            "description": "Runs parallel deterministic bot-vs-bot balance simulations on a CardCatalog using luro-rules BalanceSimulator, returning a MatchupMatrix, first-player winrate, balance alerts, and an optional sample MatchReplay.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "catalog_path": { "type": "string" },
                    "ruleset": { "type": "object", "description": "Optional RulesetConfig override" },
                    "decks": { "type": "array", "items": { "type": "object" }, "description": "Optional list of DeckList JSON objects (if omitted, auto-generates faction decks from the catalog)" },
                    "difficulty": { "type": "string", "enum": ["beginner", "easy", "normal", "hard", "expert", "legendary"] },
                    "matches_per_pair": { "type": "integer", "description": "Number of matches per deck pair (default 20, max 2000)" },
                    "seed": { "type": "integer" },
                    "save_sample_replay": { "type": "string", "description": "Optional path to save one deterministic MatchReplay JSON from the simulation" }
                },
                "required": ["catalog_path"]
            }
        }),
        json!({
            "name": "luro_rules_inspect_replay",
            "description": "Inspects a deterministic MatchReplay JSON file step-by-step, optionally verifying bit-for-bit determinism against the CardCatalog and returning full board/hand state at a specific command index.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "replay_path": { "type": "string" },
                    "catalog_path": { "type": "string", "description": "Optional CardCatalog path for deterministic re-execution and state inspection" },
                    "step_start": { "type": "integer" },
                    "step_count": { "type": "integer" },
                    "inspect_at_command": { "type": "integer", "description": "Optional command index (0..=commands.len()) at which to snapshot full MatchState" },
                    "verify_determinism": { "type": "boolean" }
                },
                "required": ["replay_path"]
            }
        }),
        json!({
            "name": "luro_ui_generate_screen",
            "description": "Creates or updates a declarative luro-ui UiScreenDocument (.json/.ron) from explicit ScreenNode widgets or a commercial preset (main_menu, deck_builder, combat_board, collection, store, results, campaign_story, settings).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "output_path": { "type": "string" },
                    "screen_id": { "type": "string", "description": "ScreenId name (e.g. MainMenu, DeckBuilder, CombatBoard, Collection, Store, Results, Campaign, Settings, or custom name)" },
                    "title_key": { "type": "string" },
                    "preset": { "type": "string", "enum": ["main_menu", "deck_builder", "combat_board", "collection", "store", "results", "campaign_story", "settings"] },
                    "version": { "type": "integer" },
                    "nodes": { "type": "array", "items": { "type": "object" }, "description": "Optional explicit ScreenNode array (overrides preset)" },
                    "i18n_output_path": { "type": "string", "description": "Optional path to write/merge matching default ES/EN I18nCatalog JSON" }
                },
                "required": ["output_path"]
            }
        }),
    ]
}

fn req_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("Missing required string argument '{key}'"))
}

fn load_catalog_raw(path: &Path) -> Result<CardCatalog, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed reading catalog '{}': {e}", path.display()))?;
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("ron"))
    {
        ron::from_str(&raw).map_err(|e| format!("Invalid RON catalog: {e}"))
    } else {
        serde_json::from_str(&raw).map_err(|e| format!("Invalid JSON catalog: {e}"))
    }
}

fn save_catalog(path: &Path, catalog: &CardCatalog) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let is_ron = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("ron"));
    let text = if is_ron {
        catalog.to_ron_pretty().map_err(|e| e.to_string())?
    } else {
        catalog.to_json_pretty().map_err(|e| e.to_string())?
    };
    std::fs::write(path, text).map_err(|e| e.to_string())
}

fn parse_card_type(s: &str) -> Result<CardType, String> {
    serde_json::from_value(Value::String(s.to_string()))
        .or_else(|_| match s.to_lowercase().as_str() {
            "creature" => Ok(CardType::Creature),
            "spell" => Ok(CardType::Spell),
            "weapon" => Ok(CardType::Weapon),
            "artifact" => Ok(CardType::Artifact),
            "enchantment" => Ok(CardType::Enchantment),
            "trap" => Ok(CardType::Trap),
            "reaction" => Ok(CardType::Reaction),
            "ritual" => Ok(CardType::Ritual),
            "territory" => Ok(CardType::Territory),
            "quest" => Ok(CardType::Quest),
            "transformation" => Ok(CardType::Transformation),
            "relic" => Ok(CardType::Relic),
            _ => Err(format!("Unknown card_type '{s}'")),
        })
}

fn parse_rarity(s: &str) -> Result<Rarity, String> {
    serde_json::from_value(Value::String(s.to_string())).or_else(|_| match s.to_lowercase().as_str()
    {
        "common" => Ok(Rarity::Common),
        "uncommon" => Ok(Rarity::Uncommon),
        "rare" => Ok(Rarity::Rare),
        "epic" => Ok(Rarity::Epic),
        "legendary" => Ok(Rarity::Legendary),
        _ => Err(format!("Unknown rarity '{s}'")),
    })
}

fn parse_bot_difficulty(s: &str) -> BotDifficulty {
    match s.to_lowercase().as_str() {
        "beginner" => BotDifficulty::Beginner,
        "easy" | "novice" => BotDifficulty::Easy,
        "normal" | "standard" => BotDifficulty::Normal,
        "hard" | "tactical" => BotDifficulty::Hard,
        "expert" => BotDifficulty::Expert,
        "legendary" => BotDifficulty::Legendary,
        _ => BotDifficulty::Normal,
    }
}

pub fn tool_rules_define_card(args: &Value) -> Result<Value, String> {
    let catalog_path_str = req_str(args, "catalog_path")?;
    let catalog_path = Path::new(catalog_path_str);

    let mut catalog = if catalog_path.exists() {
        load_catalog_raw(catalog_path)?
    } else {
        CardCatalog::new(1)
    };

    let mut defined_card_id: Option<String> = None;
    let mut defined_sovereign_id: Option<String> = None;

    if let Some(sov_val) = args.get("sovereign") {
        let sov: SovereignDefinition = serde_json::from_value(sov_val.clone())
            .map_err(|e| format!("Invalid sovereign definition: {e}"))?;
        defined_sovereign_id = Some(sov.id.clone());
        catalog.register_sovereign(sov);
    }

    if let Some(card_val) = args.get("card") {
        let card: CardDefinition = serde_json::from_value(card_val.clone())
            .map_err(|e| format!("Invalid CardDefinition JSON: {e}"))?;
        defined_card_id = Some(card.id.clone());
        catalog.register_card(card);
    } else if let Some(id) = args.get("id").and_then(Value::as_str) {
        let faction = args
            .get("faction")
            .and_then(Value::as_str)
            .unwrap_or("Neutral")
            .to_string();
        let card_type = match args.get("card_type").and_then(Value::as_str) {
            Some(ct) => parse_card_type(ct)?,
            None => CardType::Creature,
        };
        let rarity = match args.get("rarity").and_then(Value::as_str) {
            Some(r) => parse_rarity(r)?,
            None => Rarity::Common,
        };
        let expansion = args
            .get("expansion")
            .and_then(Value::as_str)
            .unwrap_or("Core")
            .to_string();
        let cost = args.get("cost").and_then(Value::as_u64).unwrap_or(1) as u32;
        let attack = args.get("attack").and_then(Value::as_i64).unwrap_or(0) as i32;
        let health = args
            .get("health")
            .and_then(Value::as_i64)
            .unwrap_or(if card_type == CardType::Creature { 1 } else { 0 })
            as i32;
        let durability = args.get("durability").and_then(Value::as_u64).unwrap_or(0) as u32;

        let tribes: Vec<String> = args
            .get("tribes")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();

        let mut keywords = BTreeSet::new();
        if let Some(kw_arr) = args.get("keywords").and_then(Value::as_array) {
            for kw_val in kw_arr {
                let kw: Keyword = serde_json::from_value(kw_val.clone())
                    .map_err(|e| format!("Invalid keyword '{kw_val}': {e}"))?;
                keywords.insert(kw);
            }
        }

        let mut reaction_triggers = Vec::new();
        if let Some(rt_arr) = args.get("reaction_triggers").and_then(Value::as_array) {
            for rt_val in rt_arr {
                let rt: ReactionTrigger = serde_json::from_value(rt_val.clone())
                    .map_err(|e| format!("Invalid reaction_trigger '{rt_val}': {e}"))?;
                reaction_triggers.push(rt);
            }
        }

        let play_target: TargetFilter = match args.get("play_target") {
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("Invalid play_target: {e}"))?,
            None => TargetFilter::None,
        };

        let effects: Vec<EffectSpec> = match args.get("effects") {
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("Invalid effects array: {e}"))?,
            None => Vec::new(),
        };

        let assets: CardAssetsMeta = match args.get("assets") {
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("Invalid assets metadata: {e}"))?,
            None => CardAssetsMeta::default(),
        };

        let card = CardDefinition {
            id: id.to_string(),
            version: args.get("version").and_then(Value::as_u64).unwrap_or(1) as u32,
            name_key: args
                .get("name_key")
                .and_then(Value::as_str)
                .map(String::from)
                .unwrap_or_else(|| format!("cards.{id}.name")),
            description_key: args
                .get("description_key")
                .and_then(Value::as_str)
                .map(String::from)
                .unwrap_or_else(|| format!("cards.{id}.desc")),
            faction,
            card_type,
            rarity,
            expansion,
            cost,
            attack,
            health,
            durability,
            tribes,
            keywords,
            reaction_triggers,
            play_target,
            effects,
            assets,
            collectible: args
                .get("collectible")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            enabled: args.get("enabled").and_then(Value::as_bool).unwrap_or(true),
        };
        defined_card_id = Some(card.id.clone());
        catalog.register_card(card);
    }

    if defined_card_id.is_none() && defined_sovereign_id.is_none() {
        return Err("Provide 'card', shorthand 'id', and/or 'sovereign' to define.".into());
    }

    if args
        .get("bump_catalog_version")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        catalog.catalog_version = catalog.catalog_version.saturating_add(1);
    }

    let defer_validation = args
        .get("defer_validation")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let validation = catalog.validate();
    if let Err(ref err) = validation {
        if !defer_validation {
            return Err(format!("Catalog validation failed (pass defer_validation=true to save work-in-progress): {err}"));
        }
    }

    save_catalog(catalog_path, &catalog)?;

    Ok(json!({
        "catalog_path": catalog_path_str,
        "catalog_version": catalog.catalog_version,
        "defined_card_id": defined_card_id,
        "defined_sovereign_id": defined_sovereign_id,
        "total_cards": catalog.cards.len(),
        "total_sovereigns": catalog.sovereigns.len(),
        "valid": validation.is_ok(),
        "validation_error": validation.err().map(|e| e.to_string()),
    }))
}

pub fn tool_rules_validate_catalog(args: &Value) -> Result<Value, String> {
    let catalog_path_str = req_str(args, "catalog_path")?;
    let catalog = load_catalog_raw(Path::new(catalog_path_str))?;
    let project_root = args.get("project_root").and_then(Value::as_str).map(Path::new);
    let ruleset: RulesetConfig = match args.get("ruleset") {
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|e| format!("Invalid ruleset override: {e}"))?,
        None => RulesetConfig::default(),
    };

    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    if let Err(err) = catalog.validate() {
        errors.push(err.to_string());
    }

    let mut by_faction: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_type: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_rarity: BTreeMap<String, usize> = BTreeMap::new();
    let mut cost_curve = [0u32; 11];
    let mut collectible_count = 0usize;

    for (id, card) in &catalog.cards {
        *by_faction.entry(card.faction.clone()).or_insert(0) += 1;
        *by_type.entry(format!("{:?}", card.card_type)).or_insert(0) += 1;
        *by_rarity.entry(format!("{:?}", card.rarity)).or_insert(0) += 1;
        cost_curve[(card.cost as usize).min(10)] += 1;
        if card.collectible {
            collectible_count += 1;
        }

        // Balance & content hygiene warnings
        if card.card_type == CardType::Creature && card.cost == 0 && (card.attack + card.health) > 3
        {
            warnings.push(format!(
                "Card '{id}' is 0-cost with {} total stats (potential aggro outlier)",
                card.attack + card.health
            ));
        }
        if card.cost > ruleset.max_natural_energy {
            warnings.push(format!(
                "Card '{id}' costs {} which exceeds max_natural_energy ({})",
                card.cost, ruleset.max_natural_energy
            ));
        }
        if let Some(root) = project_root {
            if !card.assets.artwork.is_empty() && !root.join(&card.assets.artwork).exists() {
                warnings.push(format!(
                    "Card '{id}' artwork missing on disk: '{}'",
                    card.assets.artwork
                ));
            }
        }
    }

    let mut deck_reports = Vec::new();
    if let Some(decks_arr) = args.get("decks").and_then(Value::as_array) {
        for d_val in decks_arr {
            let deck: DeckList = serde_json::from_value(d_val.clone())
                .map_err(|e| format!("Invalid DeckList in 'decks': {e}"))?;
            match deck.validate(&catalog, &ruleset) {
                Ok(analytics) => deck_reports.push(json!({
                    "deck_name": deck.name,
                    "valid": true,
                    "analytics": analytics,
                })),
                Err(deck_errs) => {
                    errors.extend(deck_errs.iter().map(|e| format!("[Deck {}] {e}", deck.name)));
                    deck_reports.push(json!({
                        "deck_name": deck.name,
                        "valid": false,
                        "errors": deck_errs,
                    }));
                }
            }
        }
    }

    Ok(json!({
        "catalog_path": catalog_path_str,
        "catalog_version": catalog.catalog_version,
        "valid": errors.is_empty(),
        "errors": errors,
        "warnings": warnings,
        "stats": {
            "total_cards": catalog.cards.len(),
            "collectible_cards": collectible_count,
            "total_sovereigns": catalog.sovereigns.len(),
            "by_faction": by_faction,
            "by_type": by_type,
            "by_rarity": by_rarity,
            "cost_curve": cost_curve,
        },
        "deck_reports": deck_reports,
    }))
}

/// Auto-constructs legal test decks per faction when a user runs simulation without passing explicit decks.
pub fn auto_build_faction_decks(catalog: &CardCatalog, ruleset: &RulesetConfig) -> Vec<DeckList> {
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
        let mut copy_counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut idx = 0usize;
        let mut safety = 0usize;
        while cards.len() < ruleset.deck_size && safety < ruleset.deck_size * 8 {
            safety += 1;
            let def = pool[idx % pool.len()];
            idx += 1;
            let limit = if def.rarity == Rarity::Legendary {
                ruleset.max_copies_legendary
            } else {
                ruleset.max_copies_ordinary
            };
            let current = *copy_counts.get(&def.id).unwrap_or(&0);
            if current < limit {
                cards.push(def.id.clone());
                copy_counts.insert(def.id.clone(), current + 1);
            } else if safety > pool.len() * 3 {
                // Fallback if small test catalog has fewer unique cards than deck_size/2
                cards.push(def.id.clone());
            }
        }

        decks.push(DeckList {
            name: format!("{faction} Auto-Deck"),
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

fn record_sample_replay(
    catalog: &CardCatalog,
    ruleset: &RulesetConfig,
    deck_a: &DeckList,
    deck_b: &DeckList,
    difficulty: BotDifficulty,
    seed: u64,
) -> Result<MatchReplay, String> {
    let mut engine = RuleEngine::new_match(
        format!("sim_replay_{seed}"),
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
            if !engine.state.players[0].mulligan_done {
                0
            } else {
                1
            }
        } else if let Some(rw) = &engine.state.reaction_window {
            rw.responder
        } else {
            engine.state.active_player
        };

        let view = engine.state.project_for_player(actor);
        let cmd = bots[actor as usize].choose_command(&view, catalog, ruleset, &mut rngs[actor as usize]);
        step += 1;
        let env = RuleCommandEnvelope {
            command_id: format!("sample_{seed}_{step}"),
            match_id: engine.state.match_id.clone(),
            expected_state_version: Some(engine.state.state_version),
            actor,
            command: cmd,
        };
        if engine.apply_command(env).is_err() {
            // Clean fallback to end turn / pass reaction if bot picked an edge action
            let fallback = if engine.state.reaction_window.is_some() {
                luro_rules::RuleCommand::PassReaction
            } else if engine.state.status == MatchStatus::Mulligan {
                luro_rules::RuleCommand::SubmitMulligan {
                    replace_instance_ids: vec![],
                }
            } else {
                luro_rules::RuleCommand::EndTurn
            };
            step += 1;
            let _ = engine.apply_command(RuleCommandEnvelope {
                command_id: format!("sample_{seed}_{step}"),
                match_id: engine.state.match_id.clone(),
                expected_state_version: Some(engine.state.state_version),
                actor,
                command: fallback,
            });
        }
    }

    Ok(engine.replay)
}

pub fn tool_rules_simulate_matches(args: &Value) -> Result<Value, String> {
    let catalog_path_str = req_str(args, "catalog_path")?;
    let catalog = load_catalog_raw(Path::new(catalog_path_str))?;
    catalog.validate().map_err(|e| e.to_string())?;

    let ruleset: RulesetConfig = match args.get("ruleset") {
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|e| format!("Invalid ruleset: {e}"))?,
        None => RulesetConfig::default(),
    };

    let decks: Vec<DeckList> = match args.get("decks") {
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|e| format!("Invalid decks array: {e}"))?,
        None => auto_build_faction_decks(&catalog, &ruleset),
    };
    if decks.len() < 2 {
        return Err("At least 2 decks (or a catalog with collectible cards) are required to simulate matches.".into());
    }

    let difficulty = args
        .get("difficulty")
        .and_then(Value::as_str)
        .map(parse_bot_difficulty)
        .unwrap_or(BotDifficulty::Normal);
    let matches_per_pair = args
        .get("matches_per_pair")
        .and_then(Value::as_u64)
        .unwrap_or(20)
        .clamp(1, 2000) as usize;
    let seed = args.get("seed").and_then(Value::as_u64).unwrap_or(2026);

    let matrix = BalanceSimulator::build_matchup_matrix(
        &catalog,
        &ruleset,
        &decks,
        difficulty,
        matches_per_pair,
        seed,
    );

    let mut sample_replay_saved: Option<String> = None;
    if let Some(replay_path_str) = args.get("save_sample_replay").and_then(Value::as_str) {
        let replay = record_sample_replay(&catalog, &ruleset, &decks[0], &decks[1], difficulty, seed)?;
        let out_path = Path::new(replay_path_str);
        if let Some(parent) = out_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        let json_str = serde_json::to_string_pretty(&replay).map_err(|e| e.to_string())?;
        std::fs::write(out_path, json_str).map_err(|e| e.to_string())?;
        sample_replay_saved = Some(replay_path_str.to_string());
    }

    Ok(json!({
        "catalog_path": catalog_path_str,
        "difficulty": format!("{difficulty:?}"),
        "matches_per_pair": matches_per_pair,
        "seed": seed,
        "matchup_matrix": matrix,
        "sample_replay_path": sample_replay_saved,
    }))
}

pub fn tool_rules_inspect_replay(args: &Value) -> Result<Value, String> {
    let replay_path_str = req_str(args, "replay_path")?;
    let raw = std::fs::read_to_string(replay_path_str)
        .map_err(|e| format!("Failed reading replay '{replay_path_str}': {e}"))?;
    let replay: MatchReplay =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid MatchReplay JSON: {e}"))?;

    let step_start = args.get("step_start").and_then(Value::as_u64).unwrap_or(0) as usize;
    let step_count = args
        .get("step_count")
        .and_then(Value::as_u64)
        .unwrap_or(25)
        .clamp(1, 200) as usize;
    let verify_determinism = args
        .get("verify_determinism")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let inspect_at = args
        .get("inspect_at_command")
        .and_then(Value::as_u64)
        .map(|n| n as usize);

    let commands_slice: Vec<&RuleCommandEnvelope> = replay
        .commands
        .iter()
        .skip(step_start)
        .take(step_count)
        .collect();
    let events_slice: Vec<_> = replay
        .events
        .iter()
        .skip(step_start)
        .take(step_count)
        .collect();

    let mut determinism_verified: Option<bool> = None;
    let mut state_snapshot: Option<Value> = None;

    if let Some(catalog_path_str) = args.get("catalog_path").and_then(Value::as_str) {
        let catalog = load_catalog_raw(Path::new(catalog_path_str))?;

        if verify_determinism {
            let replayed = RuleEngine::replay_from_scratch(&replay, &catalog)
                .map_err(|e| format!("Replay determinism error: {e}"))?;
            determinism_verified = Some(replayed.replay.events == replay.events);
        }

        if let Some(target_idx) = inspect_at {
            let clamped = target_idx.min(replay.commands.len());
            let mut engine = RuleEngine::new_match(
                replay.match_id.clone(),
                replay.ruleset.clone(),
                catalog,
                replay.seed,
                replay.player_sovereigns[0].clone(),
                replay.initial_decks[0].clone(),
                replay.player_sovereigns[1].clone(),
                replay.initial_decks[1].clone(),
            )
            .map_err(|e| e.to_string())?;
            for cmd in replay.commands.iter().take(clamped) {
                engine
                    .apply_command(cmd.clone())
                    .map_err(|e| format!("Replay failed at command '{}': {e}", cmd.command_id))?;
            }
            let players_summary: Vec<Value> = engine
                .state
                .players
                .iter()
                .map(|p| {
                    json!({
                        "id": p.id,
                        "sovereign_id": p.sovereign_id,
                        "health": p.health,
                        "armor": p.armor,
                        "current_energy": p.current_energy,
                        "natural_energy": p.natural_energy,
                        "reaction_reserve": p.reaction_reserve,
                        "deck_count": p.deck.len(),
                        "hand_count": p.hand.len(),
                        "board": p.board.iter().map(|c| json!({
                            "instance_id": c.instance_id,
                            "def_id": c.def_id,
                            "attack": c.attack,
                            "health": c.health,
                            "keywords": c.keywords,
                        })).collect::<Vec<_>>(),
                        "graveyard_count": p.graveyard.len(),
                        "exile_count": p.exile.len(),
                    })
                })
                .collect();
            state_snapshot = Some(json!({
                "command_index": clamped,
                "turn_number": engine.state.turn_number,
                "active_player": engine.state.active_player,
                "status": engine.state.status,
                "reaction_window_open": engine.state.reaction_window.is_some(),
                "players": players_summary,
            }));
        }
    }

    Ok(json!({
        "replay_path": replay_path_str,
        "match_id": replay.match_id,
        "catalog_version": replay.catalog_version,
        "seed": replay.seed,
        "seed_commitment": replay.seed_commitment,
        "player_sovereigns": replay.player_sovereigns,
        "total_commands": replay.commands.len(),
        "total_events": replay.events.len(),
        "outcome": replay.outcome,
        "determinism_verified": determinism_verified,
        "step_start": step_start,
        "commands": commands_slice,
        "events": events_slice,
        "state_snapshot": state_snapshot,
    }))
}

fn parse_screen_id(s: &str) -> ScreenId {
    match s.to_lowercase().as_str() {
        "splash" => ScreenId::Splash,
        "login" => ScreenId::Login,
        "mainmenu" | "main_menu" => ScreenId::MainMenu,
        "modeselect" | "mode_select" => ScreenId::ModeSelect,
        "collection" => ScreenId::Collection,
        "deckbuilder" | "deck_builder" => ScreenId::DeckBuilder,
        "store" => ScreenId::Store,
        "packopening" | "pack_opening" => ScreenId::PackOpening,
        "matchmaking" => ScreenId::Matchmaking,
        "combatboard" | "combat_board" => ScreenId::CombatBoard,
        "results" => ScreenId::Results,
        "replayviewer" | "replay_viewer" => ScreenId::ReplayViewer,
        "campaign" | "campaign_story" => ScreenId::Campaign,
        "expeditionmap" | "expedition_map" => ScreenId::ExpeditionMap,
        "tournaments" => ScreenId::Tournaments,
        "clans" => ScreenId::Clans,
        "settings" => ScreenId::Settings,
        _ => ScreenId::Custom(s.to_string()),
    }
}

fn preset_screen_nodes(preset: &str) -> (ScreenId, String, Vec<ScreenNode>) {
    match preset.to_lowercase().as_str() {
        "deck_builder" => (
            ScreenId::DeckBuilder,
            "ui.deck_builder.title".into(),
            vec![
                ScreenNode::Header {
                    title_key: "ui.deck_builder.title".into(),
                    subtitle_key: Some("ui.deck_builder.subtitle".into()),
                    show_back_button: true,
                },
                ScreenNode::EnergyCurveSlot {
                    slot_id: "active_deck_curve".into(),
                },
                ScreenNode::CardGridSlot {
                    slot_id: "collection_catalog_grid".into(),
                    columns: 4,
                },
                ScreenNode::HorizontalRow {
                    children: vec![
                        ScreenNode::ActionButton {
                            label_key: "ui.deck_builder.export_code".into(),
                            action_id: "deck_export_code".into(),
                            primary: false,
                        },
                        ScreenNode::ActionButton {
                            label_key: "ui.deck_builder.save".into(),
                            action_id: "deck_save".into(),
                            primary: true,
                        },
                    ],
                },
            ],
        ),
        "combat_board" => (
            ScreenId::CombatBoard,
            "ui.combat.title".into(),
            vec![
                ScreenNode::TurnClockSlot {
                    slot_id: "match_turn_clock".into(),
                },
                ScreenNode::HorizontalRow {
                    children: vec![
                        ScreenNode::ActionButton {
                            label_key: "ui.combat.sovereign_power".into(),
                            action_id: "use_sovereign_power".into(),
                            primary: false,
                        },
                        ScreenNode::ActionButton {
                            label_key: "ui.combat.end_turn".into(),
                            action_id: "end_turn".into(),
                            primary: true,
                        },
                    ],
                },
            ],
        ),
        "collection" => (
            ScreenId::Collection,
            "ui.collection.title".into(),
            vec![
                ScreenNode::Header {
                    title_key: "ui.collection.title".into(),
                    subtitle_key: Some("ui.collection.subtitle".into()),
                    show_back_button: true,
                },
                ScreenNode::CardGridSlot {
                    slot_id: "collection_virtual_grid".into(),
                    columns: 5,
                },
            ],
        ),
        "store" => (
            ScreenId::Store,
            "ui.store.title".into(),
            vec![
                ScreenNode::Header {
                    title_key: "ui.store.title".into(),
                    subtitle_key: Some("ui.store.subtitle".into()),
                    show_back_button: true,
                },
                ScreenNode::RichParagraph {
                    text_key: "ui.store.featured_banner".into(),
                },
                ScreenNode::HorizontalRow {
                    children: vec![
                        ScreenNode::ActionButton {
                            label_key: "ui.store.buy_pack".into(),
                            action_id: "store_buy_core_pack".into(),
                            primary: true,
                        },
                        ScreenNode::ActionButton {
                            label_key: "ui.store.cosmetics".into(),
                            action_id: "store_open_cosmetics".into(),
                            primary: false,
                        },
                    ],
                },
            ],
        ),
        "results" => (
            ScreenId::Results,
            "ui.results.title".into(),
            vec![
                ScreenNode::Header {
                    title_key: "ui.results.title".into(),
                    subtitle_key: Some("ui.results.subtitle".into()),
                    show_back_button: false,
                },
                ScreenNode::ProgressTrack {
                    label_key: "ui.results.rank_progress".into(),
                    value: 65.0,
                    max_value: 100.0,
                },
                ScreenNode::HorizontalRow {
                    children: vec![
                        ScreenNode::ActionButton {
                            label_key: "ui.results.watch_replay".into(),
                            action_id: "open_replay".into(),
                            primary: false,
                        },
                        ScreenNode::ActionButton {
                            label_key: "ui.results.continue".into(),
                            action_id: "return_main_menu".into(),
                            primary: true,
                        },
                    ],
                },
            ],
        ),
        "campaign_story" => (
            ScreenId::Campaign,
            "ui.campaign.title".into(),
            vec![
                ScreenNode::Header {
                    title_key: "ui.campaign.title".into(),
                    subtitle_key: Some("ui.campaign.chapter".into()),
                    show_back_button: true,
                },
                ScreenNode::DialogueSlot {
                    slot_id: "campaign_dialogue_runner".into(),
                },
            ],
        ),
        "settings" => (
            ScreenId::Settings,
            "ui.settings.title".into(),
            vec![
                ScreenNode::Header {
                    title_key: "ui.settings.title".into(),
                    subtitle_key: Some("ui.settings.accessibility".into()),
                    show_back_button: true,
                },
                ScreenNode::RichParagraph {
                    text_key: "ui.settings.accessibility_summary".into(),
                },
                ScreenNode::ActionButton {
                    label_key: "ui.settings.save".into(),
                    action_id: "settings_save".into(),
                    primary: true,
                },
            ],
        ),
        _ => (
            ScreenId::MainMenu,
            "ui.main_menu.title".into(),
            vec![
                ScreenNode::Header {
                    title_key: "ui.main_menu.title".into(),
                    subtitle_key: Some("ui.main_menu.tagline".into()),
                    show_back_button: false,
                },
                ScreenNode::RichParagraph {
                    text_key: "ui.main_menu.news".into(),
                },
                ScreenNode::HorizontalRow {
                    children: vec![
                        ScreenNode::ActionButton {
                            label_key: "ui.main_menu.play".into(),
                            action_id: "nav_mode_select".into(),
                            primary: true,
                        },
                        ScreenNode::ActionButton {
                            label_key: "ui.main_menu.decks".into(),
                            action_id: "nav_deck_builder".into(),
                            primary: false,
                        },
                        ScreenNode::ActionButton {
                            label_key: "ui.main_menu.store".into(),
                            action_id: "nav_store".into(),
                            primary: false,
                        },
                    ],
                },
            ],
        ),
    }
}

pub fn tool_ui_generate_screen(args: &Value) -> Result<Value, String> {
    let output_path_str = req_str(args, "output_path")?;
    let output_path = Path::new(output_path_str);

    let preset = args
        .get("preset")
        .and_then(Value::as_str)
        .unwrap_or("main_menu");
    let (default_screen_id, default_title, default_nodes) = preset_screen_nodes(preset);

    let screen_id = args
        .get("screen_id")
        .and_then(Value::as_str)
        .map(parse_screen_id)
        .unwrap_or(default_screen_id);
    let title_key = args
        .get("title_key")
        .and_then(Value::as_str)
        .map(String::from)
        .unwrap_or(default_title);
    let version = args.get("version").and_then(Value::as_u64).unwrap_or(1) as u32;

    let nodes: Vec<ScreenNode> = match args.get("nodes") {
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|e| format!("Invalid ScreenNode array: {e}"))?,
        None => default_nodes,
    };

    let doc = UiScreenDocument {
        screen_id,
        version,
        title_key,
        nodes,
    };

    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }

    let is_ron = output_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("ron"));
    let serialized = if is_ron {
        doc.to_ron_pretty()?
    } else {
        doc.to_json_pretty()?
    };
    std::fs::write(output_path, &serialized).map_err(|e| e.to_string())?;

    let mut i18n_saved: Option<String> = None;
    if let Some(i18n_path_str) = args.get("i18n_output_path").and_then(Value::as_str) {
        let i18n_path = Path::new(i18n_path_str);
        let mut i18n = if i18n_path.exists() {
            let raw = std::fs::read_to_string(i18n_path).map_err(|e| e.to_string())?;
            I18nCatalog::from_json(&raw).unwrap_or_else(|_| I18nCatalog::with_default_ccg_keywords())
        } else {
            I18nCatalog::with_default_ccg_keywords()
        };
        i18n.insert("es", &doc.title_key, &format!("Pantalla {:?}", doc.screen_id));
        i18n.insert("en", &doc.title_key, &format!("{:?} Screen", doc.screen_id));
        if let Some(parent) = i18n_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        std::fs::write(i18n_path, i18n.to_json_pretty()?).map_err(|e| e.to_string())?;
        i18n_saved = Some(i18n_path_str.to_string());
    }

    Ok(json!({
        "output_path": output_path_str,
        "format": if is_ron { "ron" } else { "json" },
        "screen_id": doc.screen_id,
        "title_key": doc.title_key,
        "version": doc.version,
        "node_count": doc.nodes.len(),
        "i18n_output_path": i18n_saved,
    }))
}
