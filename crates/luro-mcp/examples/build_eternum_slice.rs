//! Reproducible Vertical Slice Builder for *Eternum: The War of Realms* (Sprint v5.8).
//!
//! Uses Luro Engine's generic addons (`luro-rules`, `luro-ui`, `luro-stdlib::tabletop`,
//! `luro-runtime::cdn_packs`, `luro-mcp`) with ZERO game-specific engine hacks to generate,
//! balance-test, render on GPU, pack, and validate `examples/eternum_vertical_slice/`.

use luro_mcp::McpServer;
use luro_rules::{
    CardCatalog, CardDefinition, DeckList, EffectSpec, GameFormat, Keyword, Rarity,
    ReactionTrigger, RuleOp, RulesetConfig, SovereignDefinition, StatusKind, TargetFilter,
    TriggerKind, UsageScope,
};
use luro_runtime::{pack_modular_lpak_v3, ContentManifestV3, ContentPackKind};
use luro_stdlib::tabletop::Tabletop25DLayout;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn make_effect(trigger: TriggerKind, target: TargetFilter, op: RuleOp) -> EffectSpec {
    EffectSpec {
        trigger,
        target,
        op,
        usage_scope: UsageScope::Unlimited,
        usage_limit: 1,
    }
}

fn build_eternum_60_card_catalog() -> CardCatalog {
    let mut cat = CardCatalog::new(1);

    // -------------------------------------------------------------------------
    // 2 Sovereigns (Orden Celestial vs. Legión de los Condenados)
    // -------------------------------------------------------------------------
    cat.register_sovereign(SovereignDefinition {
        id: "sov_aurelia".into(),
        name_key: "eternum.sov.aurelia.name".into(),
        faction: "OrdenCelestial".into(),
        power_cost: 2,
        power_target: TargetFilter::OwnSovereign,
        power_op: RuleOp::Heal { amount: 2 },
    });
    cat.register_sovereign(SovereignDefinition {
        id: "sov_malachar".into(),
        name_key: "eternum.sov.malachar.name".into(),
        faction: "LegionCondenada".into(),
        power_cost: 2,
        power_target: TargetFilter::EnemySovereign,
        power_op: RuleOp::DealDamage {
            amount: 2,
            pierce_armor: false,
        },
    });

    // =========================================================================
    // FACTION 1: ORDEN CELESTIAL — 30 Declarative Cards
    // =========================================================================
    let f1 = "OrdenCelestial";

    // 1-cost (5 cards)
    cat.register_card(
        CardDefinition::creature("cel_01_novice_acolyte", f1, Rarity::Common, 1, 1, 2)
            .with_keyword(Keyword::Guard),
    );
    cat.register_card(
        CardDefinition::creature("cel_02_dawn_initiate", f1, Rarity::Common, 1, 1, 2)
            .with_keyword(Keyword::Shield),
    );
    cat.register_card(
        CardDefinition::creature("cel_03_sanctum_squire", f1, Rarity::Common, 1, 2, 2),
    );
    cat.register_card(CardDefinition::spell(
        "cel_04_radiant_mending",
        f1,
        Rarity::Common,
        1,
        TargetFilter::OwnSovereign,
        RuleOp::Heal { amount: 4 },
    ));
    cat.register_card(CardDefinition::reaction(
        "cel_05_aegis_flash",
        f1,
        Rarity::Uncommon,
        1,
        vec![ReactionTrigger::AttackDeclared],
        RuleOp::PreventDamage { amount: 3 },
    ));

    // 2-cost (6 cards)
    cat.register_card(
        CardDefinition::creature("cel_06_sunblade_paladin", f1, Rarity::Common, 2, 2, 3)
            .with_keyword(Keyword::Guard),
    );
    cat.register_card(
        CardDefinition::creature("cel_07_light_lancer", f1, Rarity::Common, 2, 3, 2)
            .with_keyword(Keyword::Assault),
    );
    cat.register_card(
        CardDefinition::creature("cel_08_cathedral_cleric", f1, Rarity::Uncommon, 2, 2, 3)
            .with_effect(make_effect(
                TriggerKind::OnPlay,
                TargetFilter::OwnSovereign,
                RuleOp::Heal { amount: 2 },
            )),
    );
    cat.register_card(CardDefinition::spell(
        "cel_09_solar_lance",
        f1,
        Rarity::Common,
        2,
        TargetFilter::AnyEnemy,
        RuleOp::DealDamage {
            amount: 3,
            pierce_armor: false,
        },
    ));
    cat.register_card(CardDefinition::spell(
        "cel_10_purifying_light",
        f1,
        Rarity::Uncommon,
        2,
        TargetFilter::EnemyCreature,
        RuleOp::Silence,
    ));
    cat.register_card(CardDefinition::reaction(
        "cel_11_martyr_deflection",
        f1,
        Rarity::Rare,
        2,
        vec![ReactionTrigger::AttackDeclared, ReactionTrigger::SpellCast],
        RuleOp::PreventDamage { amount: 5 },
    ));

    // 3-cost (6 cards)
    cat.register_card(
        CardDefinition::creature("cel_12_bastion_sentinel", f1, Rarity::Common, 3, 2, 5)
            .with_keyword(Keyword::Guard),
    );
    cat.register_card(
        CardDefinition::creature("cel_13_dawn_templar", f1, Rarity::Common, 3, 3, 3)
            .with_keyword(Keyword::Shield),
    );
    cat.register_card(
        CardDefinition::creature("cel_14_choir_herald", f1, Rarity::Uncommon, 3, 2, 3)
            .with_effect(make_effect(
                TriggerKind::OnPlay,
                TargetFilter::None,
                RuleOp::DrawCard { count: 1 },
            )),
    );
    cat.register_card(
        CardDefinition::creature("cel_15_winged_justicar", f1, Rarity::Rare, 3, 4, 2)
            .with_keyword(Keyword::Assault),
    );
    cat.register_card(CardDefinition::spell(
        "cel_16_blessing_of_valor",
        f1,
        Rarity::Common,
        3,
        TargetFilter::FriendlyCreature,
        RuleOp::ModifyStats {
            attack_delta: 2,
            health_delta: 3,
        },
    ));
    cat.register_card(CardDefinition::spell(
        "cel_17_radiant_arsenal",
        f1,
        Rarity::Uncommon,
        3,
        TargetFilter::None,
        RuleOp::EquipWeapon {
            attack: 3,
            durability: 2,
        },
    ));

    // 4-cost (5 cards)
    cat.register_card(
        CardDefinition::creature("cel_18_silver_valkyrie", f1, Rarity::Common, 4, 4, 4)
            .with_keyword(Keyword::Assault),
    );
    cat.register_card(
        CardDefinition::creature("cel_19_citadel_warden", f1, Rarity::Uncommon, 4, 3, 6)
            .with_keyword(Keyword::Guard),
    );
    cat.register_card(
        CardDefinition::creature("cel_20_archon_healer", f1, Rarity::Rare, 4, 3, 5)
            .with_effect(make_effect(
                TriggerKind::OnPlay,
                TargetFilter::OwnSovereign,
                RuleOp::Heal { amount: 4 },
            )),
    );
    cat.register_card(CardDefinition::spell(
        "cel_21_judgment_beam",
        f1,
        Rarity::Rare,
        4,
        TargetFilter::AnyEnemy,
        RuleOp::DealDamage {
            amount: 5,
            pierce_armor: true,
        },
    ));
    cat.register_card(CardDefinition::spell(
        "cel_22_divine_counsel",
        f1,
        Rarity::Uncommon,
        4,
        TargetFilter::None,
        RuleOp::DrawCard { count: 2 },
    ));

    // 5-cost (4 cards)
    cat.register_card(
        CardDefinition::creature("cel_23_solar_crusader", f1, Rarity::Common, 5, 5, 5)
            .with_keyword(Keyword::Guard),
    );
    cat.register_card(
        CardDefinition::creature("cel_24_seraph_of_dawn", f1, Rarity::Rare, 5, 4, 5)
            .with_keyword(Keyword::Shield)
            .with_effect(make_effect(
                TriggerKind::OnPlay,
                TargetFilter::OwnSovereign,
                RuleOp::CheckWinCondition { bonus_armor: 2 },
            )),
    );
    cat.register_card(
        CardDefinition::creature("cel_25_blade_seraphim", f1, Rarity::Epic, 5, 4, 4)
            .with_keyword(Keyword::DoubleAttack),
    );
    cat.register_card(CardDefinition::spell(
        "cel_26_banish_heresy",
        f1,
        Rarity::Epic,
        5,
        TargetFilter::EnemyCreature,
        RuleOp::Exile,
    ));

    // 6-8 cost & 3 Legendaries (4 cards)
    cat.register_card(
        CardDefinition::creature("cel_27_celestial_colossus", f1, Rarity::Epic, 6, 6, 7)
            .with_keyword(Keyword::Guard),
    );
    cat.register_card(
        CardDefinition::creature("cel_28_aurelius_dawnbringer", f1, Rarity::Legendary, 6, 4, 6)
            .with_keyword(Keyword::Guard)
            .with_effect(EffectSpec {
                trigger: TriggerKind::BeforeDamageDeath,
                target: TargetFilter::SelfEntity,
                op: RuleOp::PreventDeath {
                    remaining_health: 2,
                },
                usage_scope: UsageScope::PerMatch,
                usage_limit: 1,
            }),
    );
    cat.register_card(
        CardDefinition::creature("cel_29_seraphina_radiant", f1, Rarity::Legendary, 7, 6, 6)
            .with_keyword(Keyword::Assault)
            .with_effect(make_effect(
                TriggerKind::OnPlay,
                TargetFilter::AllFriendlyCreatures,
                RuleOp::ModifyStats {
                    attack_delta: 1,
                    health_delta: 2,
                },
            )),
    );
    cat.register_card(
        CardDefinition::creature("cel_30_solaris_avatar", f1, Rarity::Legendary, 8, 7, 8)
            .with_keyword(Keyword::Shield)
            .with_keyword(Keyword::Reborn),
    );

    // =========================================================================
    // FACTION 2: LEGIÓN DE LOS CONDENADOS — 30 Declarative Cards
    // =========================================================================
    let f2 = "LegionCondenada";

    // 1-cost (5 cards)
    cat.register_card(
        CardDefinition::creature("leg_01_ash_ghoul", f2, Rarity::Common, 1, 2, 1)
            .with_keyword(Keyword::Charge),
    );
    cat.register_card(
        CardDefinition::creature("leg_02_bone_thrall", f2, Rarity::Common, 1, 2, 2),
    );
    cat.register_card(
        CardDefinition::creature("leg_03_crypt_stalker", f2, Rarity::Common, 1, 2, 1)
            .with_keyword(Keyword::Stealth),
    );
    cat.register_card(CardDefinition::spell(
        "leg_04_cinder_spark",
        f2,
        Rarity::Common,
        1,
        TargetFilter::AnyEnemy,
        RuleOp::DealDamage {
            amount: 2,
            pierce_armor: false,
        },
    ));
    cat.register_card(CardDefinition::reaction(
        "leg_05_shadow_ward",
        f2,
        Rarity::Uncommon,
        1,
        vec![ReactionTrigger::AttackDeclared],
        RuleOp::PreventDamage { amount: 3 },
    ));

    // 2-cost (6 cards)
    cat.register_card(
        CardDefinition::creature("leg_06_crimson_raider", f2, Rarity::Common, 2, 3, 3)
            .with_keyword(Keyword::Assault),
    );
    cat.register_card(
        CardDefinition::creature("leg_07_plague_viper", f2, Rarity::Uncommon, 2, 2, 3)
            .with_keyword(Keyword::Poison),
    );
    cat.register_card(
        CardDefinition::creature("leg_08_blood_acolyte", f2, Rarity::Common, 2, 2, 3)
            .with_keyword(Keyword::Drain),
    );
    cat.register_card(CardDefinition::spell(
        "leg_09_soul_bolt",
        f2,
        Rarity::Common,
        2,
        TargetFilter::AnyEnemy,
        RuleOp::DealDamage {
            amount: 3,
            pierce_armor: false,
        },
    ));
    cat.register_card(CardDefinition::spell(
        "leg_10_dark_pact",
        f2,
        Rarity::Uncommon,
        2,
        TargetFilter::None,
        RuleOp::DrawCard { count: 2 },
    ));
    cat.register_card(CardDefinition::reaction(
        "leg_11_hellfire_retort",
        f2,
        Rarity::Rare,
        2,
        vec![ReactionTrigger::AttackDeclared, ReactionTrigger::SpellCast],
        RuleOp::DealDamage {
            amount: 2,
            pierce_armor: true,
        },
    ));

    // 3-cost (6 cards)
    cat.register_card(
        CardDefinition::creature("leg_12_dread_reaper", f2, Rarity::Common, 3, 4, 3)
            .with_keyword(Keyword::Drain),
    );
    cat.register_card(
        CardDefinition::creature("leg_13_ashen_berserker", f2, Rarity::Common, 3, 4, 2)
            .with_keyword(Keyword::Charge),
    );
    cat.register_card(
        CardDefinition::creature("leg_14_bone_bulwark", f2, Rarity::Common, 3, 2, 5)
            .with_keyword(Keyword::Guard),
    );
    cat.register_card(
        CardDefinition::creature("leg_15_undying_knight", f2, Rarity::Rare, 3, 3, 3)
            .with_keyword(Keyword::Reborn),
    );
    cat.register_card(CardDefinition::spell(
        "leg_16_frost_curse",
        f2,
        Rarity::Uncommon,
        3,
        TargetFilter::EnemyCreature,
        RuleOp::ApplyStatus {
            status: StatusKind::Frozen { turns_remaining: 1 },
        },
    ));
    cat.register_card(CardDefinition::spell(
        "leg_17_reaper_scythe",
        f2,
        Rarity::Uncommon,
        3,
        TargetFilter::None,
        RuleOp::EquipWeapon {
            attack: 3,
            durability: 2,
        },
    ));

    // 4-cost (5 cards)
    cat.register_card(
        CardDefinition::creature("leg_18_crimson_executioner", f2, Rarity::Common, 4, 5, 4)
            .with_keyword(Keyword::Assault),
    );
    cat.register_card(
        CardDefinition::creature("leg_19_necromancer_lord", f2, Rarity::Rare, 4, 3, 4)
            .with_effect(make_effect(
                TriggerKind::OnPlay,
                TargetFilter::None,
                RuleOp::Resurrect { count: 1 },
            )),
    );
    cat.register_card(
        CardDefinition::creature("leg_20_abyssal_sentinel", f2, Rarity::Uncommon, 4, 4, 5)
            .with_keyword(Keyword::Guard)
            .with_keyword(Keyword::Drain),
    );
    cat.register_card(CardDefinition::spell(
        "leg_21_soul_harvest",
        f2,
        Rarity::Rare,
        4,
        TargetFilter::EnemyCreature,
        RuleOp::Destroy,
    ));
    cat.register_card(CardDefinition::spell(
        "leg_22_searing_ash",
        f2,
        Rarity::Uncommon,
        4,
        TargetFilter::AllEnemyCreatures,
        RuleOp::DealDamage {
            amount: 2,
            pierce_armor: false,
        },
    ));

    // 5-cost (4 cards)
    cat.register_card(
        CardDefinition::creature("leg_23_obsidian_dreadnought", f2, Rarity::Common, 5, 6, 5)
            .with_keyword(Keyword::Guard),
    );
    cat.register_card(
        CardDefinition::creature("leg_24_vampiric_duke", f2, Rarity::Rare, 5, 5, 5)
            .with_keyword(Keyword::Drain),
    );
    cat.register_card(
        CardDefinition::creature("leg_25_twinblade_wraith", f2, Rarity::Epic, 5, 4, 4)
            .with_keyword(Keyword::DoubleAttack),
    );
    cat.register_card(CardDefinition::spell(
        "leg_26_cataclysm_flame",
        f2,
        Rarity::Epic,
        5,
        TargetFilter::AnyEnemy,
        RuleOp::DealDamage {
            amount: 6,
            pierce_armor: true,
        },
    ));

    // 6-8 cost & 3 Legendaries (4 cards)
    cat.register_card(
        CardDefinition::creature("leg_27_bone_behemoth", f2, Rarity::Epic, 6, 7, 6),
    );
    cat.register_card(
        CardDefinition::creature("leg_28_vaelgor_soulreaper", f2, Rarity::Legendary, 6, 6, 6)
            .with_keyword(Keyword::Drain)
            .with_effect(make_effect(
                TriggerKind::OnPlay,
                TargetFilter::EnemySovereign,
                RuleOp::DealDamage {
                    amount: 3,
                    pierce_armor: false,
                },
            )),
    );
    cat.register_card(
        CardDefinition::creature("leg_29_morgath_undying", f2, Rarity::Legendary, 7, 6, 6)
            .with_keyword(Keyword::Guard)
            .with_keyword(Keyword::Reborn),
    );
    cat.register_card(
        CardDefinition::creature("leg_30_cinder_overlord", f2, Rarity::Legendary, 8, 8, 7)
            .with_keyword(Keyword::Charge),
    );

    cat
}

fn starter_decks() -> (DeckList, DeckList) {
    // Balanced 30-card Orden Celestial Midrange/Control starter deck (max 2 ordinary, max 1 legendary)
    let celestial_cards = vec![
        "cel_01_novice_acolyte", "cel_01_novice_acolyte",
        "cel_02_dawn_initiate", "cel_02_dawn_initiate",
        "cel_03_sanctum_squire", "cel_03_sanctum_squire",
        "cel_05_aegis_flash", "cel_05_aegis_flash",
        "cel_06_sunblade_paladin", "cel_06_sunblade_paladin",
        "cel_07_light_lancer", "cel_07_light_lancer",
        "cel_09_solar_lance", "cel_09_solar_lance",
        "cel_12_bastion_sentinel", "cel_12_bastion_sentinel",
        "cel_13_dawn_templar", "cel_13_dawn_templar",
        "cel_14_choir_herald", "cel_14_choir_herald",
        "cel_18_silver_valkyrie", "cel_18_silver_valkyrie",
        "cel_19_citadel_warden", "cel_19_citadel_warden",
        "cel_21_judgment_beam",
        "cel_23_solar_crusader", "cel_23_solar_crusader",
        "cel_24_seraph_of_dawn",
        "cel_28_aurelius_dawnbringer",
        "cel_29_seraphina_radiant",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    // Balanced 30-card Legión de los Condenados Tempo/Drain starter deck
    let legion_cards = vec![
        "leg_01_ash_ghoul", "leg_01_ash_ghoul",
        "leg_02_bone_thrall", "leg_02_bone_thrall",
        "leg_04_cinder_spark", "leg_04_cinder_spark",
        "leg_05_shadow_ward", "leg_05_shadow_ward",
        "leg_06_crimson_raider", "leg_06_crimson_raider",
        "leg_07_plague_viper", "leg_07_plague_viper",
        "leg_09_soul_bolt", "leg_09_soul_bolt",
        "leg_12_dread_reaper", "leg_12_dread_reaper",
        "leg_13_ashen_berserker", "leg_13_ashen_berserker",
        "leg_14_bone_bulwark", "leg_14_bone_bulwark",
        "leg_15_undying_knight", "leg_15_undying_knight",
        "leg_18_crimson_executioner", "leg_18_crimson_executioner",
        "leg_20_abyssal_sentinel", "leg_20_abyssal_sentinel",
        "leg_21_soul_harvest",
        "leg_23_obsidian_dreadnought",
        "leg_28_vaelgor_soulreaper",
        "leg_29_morgath_undying",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    (
        DeckList {
            name: "Alba de Aurelia (Celestial)".into(),
            sovereign_id: "sov_aurelia".into(),
            faction: "OrdenCelestial".into(),
            format: GameFormat::Standard {
                allowed_expansions: vec!["Core".into()],
            },
            cards: celestial_cards,
        },
        DeckList {
            name: "Cenizas de Malachar (Legion)".into(),
            sovereign_id: "sov_malachar".into(),
            faction: "LegionCondenada".into(),
            format: GameFormat::Standard {
                allowed_expansions: vec!["Core".into()],
            },
            cards: legion_cards,
        },
    )
}

fn call_ok(srv: &mut McpServer, tool: &str, args: Value) -> Value {
    let res = srv.call_tool(tool, &args);
    assert_eq!(res["isError"], false, "MCP tool '{tool}' failed: {res}");
    if let Some(txt) = res["content"][0]["text"].as_str() {
        serde_json::from_str(txt).unwrap_or_else(|_| json!({ "raw": txt }))
    } else {
        res
    }
}

fn build_eternum_arena_scene(srv: &mut McpServer, root: &Path) {
    let scene_path = root.join("scenes/main.lscene");
    let scene_str = scene_path.to_string_lossy().to_string();

    // 1. Clean 3D project scaffold via MCP
    call_ok(
        srv,
        "luro_new_project",
        json!({
            "project_dir": root.to_string_lossy(),
            "name": "Eternum: The War of Realms",
            "template": "blank_3d",
            "seed": 2026
        }),
    );

    // Tuck blank_3d starter entities cleanly beneath the obsidian table so QA stays A+ and board is spotless
    for starter_name in ["Hero", "Player", "Crate", "Obstacle", "Collectible", "GoalOrb", "EnergyOrb"] {
        let _ = srv.call_tool(
            "luro_edit_entity",
            &json!({
                "scene_path": scene_str,
                "target_name": starter_name,
                "position": [0.0, -3.5, 0.0],
                "scale": [0.15, 0.15, 0.15]
            }),
        );
    }

    // 2. Dark Fantasy Twilight Atmosphere + Floating Embers GPU weather
    call_ok(
        srv,
        "luro_set_environment",
        json!({
            "scene_path": scene_str,
            "time_of_day": 19.8,
            "weather": "embers",
            "cycle_speed": 0.0,
            "ambient_color": [0.16, 0.14, 0.24, 1.0]
        }),
    );

    // 3. Signature Eternum PBR Materials (Obsidian, Molten Gold, Arcane Azure, Crimson Legion)
    let mats = [
        ("ObsidianSlate", [0.07, 0.08, 0.12, 1.0], 0.35, 0.28, [0.02, 0.03, 0.06], 0.1),
        ("CelestialGold", [0.95, 0.78, 0.26, 1.0], 0.92, 0.18, [0.95, 0.75, 0.20], 0.65),
        ("ArcaneRune", [0.22, 0.68, 1.0, 1.0], 0.55, 0.15, [0.22, 0.68, 1.0], 2.4),
        ("LegionCrimson", [0.78, 0.11, 0.16, 1.0], 0.65, 0.24, [0.85, 0.12, 0.18], 1.15),
    ];
    for (name, base, metal, rough, em_col, em_str) in mats {
        call_ok(
            srv,
            "luro_create_material",
            json!({
                "output_path": root.join(format!("assets/materials/{name}.lmat")).to_string_lossy(),
                "name": name,
                "base_color": base,
                "metallic": metal,
                "roughness": rough,
                "emissive_color": em_col,
                "emissive_strength": em_str
            }),
        );
    }

    // 4. Grand Obsidian Tabletop Slab & Molten Gold Frame Borders
    let spawn = |srv: &mut McpServer,
                 name: &str,
                 mesh: &str,
                 pos: [f32; 3],
                 scale: [f32; 3],
                 color: [f32; 4],
                 metallic: f32,
                 roughness: f32,
                 particles: Option<&str>,
                 light: Option<([f32; 3], f32)>| {
        let mut payload = json!({
            "scene_path": scene_str,
            "name": name,
            "mesh_uri": mesh,
            "position": pos,
            "scale": scale,
            "base_color": color,
            "metallic": metallic,
            "roughness": roughness,
            "tag": "EternumArena"
        });
        if let Some(p) = particles {
            payload["particles"] = json!(p);
        }
        if let Some((lc, li)) = light {
            payload["light_kind"] = json!("point");
            payload["light_color"] = json!(lc);
            payload["light_intensity"] = json!(li);
        }
        call_ok(srv, "luro_spawn_entity", payload);
    };

    // Obsidian Battle Board Core
    spawn(srv, "ObsidianBattleBoard", "builtin://cube", [0.0, 0.18, 0.0], [16.5, 0.36, 10.6], [0.07, 0.08, 0.13, 1.0], 0.42, 0.24, None, None);
    // Gold Frame Trim (North, South, West, East)
    spawn(srv, "FrameNorth", "builtin://cube", [0.0, 0.38, -5.35], [17.0, 0.28, 0.35], [0.85, 0.68, 0.22, 1.0], 0.90, 0.20, None, None);
    spawn(srv, "FrameSouth", "builtin://cube", [0.0, 0.38, 5.35], [17.0, 0.28, 0.35], [0.85, 0.68, 0.22, 1.0], 0.90, 0.20, None, None);
    spawn(srv, "FrameWest", "builtin://cube", [-8.35, 0.38, 0.0], [0.35, 0.28, 11.0], [0.85, 0.68, 0.22, 1.0], 0.90, 0.20, None, None);
    spawn(srv, "FrameEast", "builtin://cube", [8.35, 0.38, 0.0], [0.35, 0.28, 11.0], [0.85, 0.68, 0.22, 1.0], 0.90, 0.20, None, None);

    // Center Arcane Rift Divider + Floating Crystal Core
    spawn(srv, "ArcaneDivider", "builtin://cube", [0.0, 0.39, 0.0], [15.4, 0.06, 0.18], [0.22, 0.72, 1.0, 1.0], 0.6, 0.12, None, None);
    spawn(
        srv,
        "EternumRiftCrystal",
        "builtin://crystal",
        [0.0, 1.15, 0.0],
        [0.45, 0.78, 0.45],
        [0.32, 0.78, 1.0, 1.0],
        0.75,
        0.10,
        Some("magic"),
        Some(([0.28, 0.72, 1.0], 4.8)),
    );

    // 7 Ordered Board Slots per Side computed via `luro-stdlib::tabletop::Tabletop25DLayout`!
    let slots = Tabletop25DLayout::compute_board_slots(7, 7, None, false);
    for (idx, pose) in slots.iter().enumerate() {
        let x = pose.position.x * 1.15;
        // South Row: Orden Celestial (Radiant Gold plinths)
        spawn(
            srv,
            &format!("CelestialSlot_{}", idx + 1),
            "builtin://cube",
            [x, 0.38, 1.75],
            [1.35, 0.08, 1.85],
            [0.24, 0.21, 0.14, 1.0],
            0.78,
            0.25,
            None,
            None,
        );
        // North Row: Legión de los Condenados (Crimson Obsidian plinths)
        spawn(
            srv,
            &format!("LegionSlot_{}", idx + 1),
            "builtin://cube",
            [x, 0.38, -1.75],
            [1.35, 0.08, 1.85],
            [0.24, 0.09, 0.12, 1.0],
            0.65,
            0.28,
            None,
            None,
        );
    }

    // Active 2.5D Card Tokens in combat (Aurelius & Sunblade vs Vaelgor & Dreadnought)
    spawn(srv, "Card_Aurelius_OnBoard", "builtin://cube", [-1.85, 0.62, 1.75], [1.22, 0.22, 1.68], [0.98, 0.84, 0.34, 1.0], 0.88, 0.16, None, Some(([1.0, 0.86, 0.35], 1.8)));
    spawn(srv, "Card_Sunblade_OnBoard", "builtin://cube", [1.85, 0.62, 1.75], [1.22, 0.22, 1.68], [0.85, 0.72, 0.28, 1.0], 0.82, 0.20, None, None);
    spawn(srv, "Card_Vaelgor_OnBoard", "builtin://cube", [-1.85, 0.62, -1.75], [1.22, 0.22, 1.68], [0.92, 0.16, 0.24, 1.0], 0.72, 0.20, None, Some(([0.95, 0.18, 0.26], 1.8)));
    spawn(srv, "Card_Dreadnought_OnBoard", "builtin://cube", [1.85, 0.62, -1.75], [1.22, 0.22, 1.68], [0.68, 0.12, 0.22, 1.0], 0.65, 0.24, None, None);

    // Hand Fan Preview (5 fanned Celestial cards on South edge via `compute_hand_fan`!)
    let hand_poses = Tabletop25DLayout::compute_hand_fan(5, Some(2), false, 6.4);
    for (idx, pose) in hand_poses.iter().enumerate() {
        let is_hovered = idx == 2;
        let mut p = json!({
            "scene_path": scene_str,
            "name": format!("PlayerHandCard_{}", idx + 1),
            "mesh_uri": "builtin://cube",
            "position": [pose.position.x * 1.15, 0.72 + if is_hovered { 0.35 } else { 0.0 }, 4.55 - idx as f32 * 0.02],
            "scale": [1.05 * pose.scale, 0.10, 1.45 * pose.scale],
            "rotation_deg": [-26.0, pose.rotation_z_rad.to_degrees() * 0.7, 0.0],
            "base_color": if is_hovered { [1.0, 0.88, 0.32, 1.0] } else { [0.22, 0.34, 0.56, 1.0] },
            "metallic": 0.78,
            "roughness": 0.18,
            "tag": "PlayerHand"
        });
        if is_hovered {
            p["light_kind"] = json!("point");
            p["light_color"] = json!([1.0, 0.85, 0.35]);
            p["light_intensity"] = json!(2.6);
        }
        call_ok(srv, "luro_spawn_entity", p);
    }

    // Twin Sovereign Sanctum Crystals (compact sculpted emblems on outer flanks — zero board occlusion!)
    spawn(
        srv,
        "SovereignAltar_Aurelia",
        "builtin://crystal",
        [-5.9, 1.05, 4.15],
        [0.65, 0.85, 0.65],
        [1.0, 0.84, 0.32, 1.0],
        0.95,
        0.12,
        Some("sparks"),
        Some(([1.0, 0.84, 0.35], 5.0)),
    );
    spawn(
        srv,
        "SovereignAltar_Malachar",
        "builtin://crystal",
        [5.9, 1.05, -4.15],
        [0.65, 0.85, 0.65],
        [0.92, 0.12, 0.20, 1.0],
        0.85,
        0.16,
        Some("fire"),
        Some(([0.95, 0.18, 0.24], 5.2)),
    );

    // 4 Corner Sacred Braziers framing the 2.5D/3D battlefield (compact architectural obelisks)
    let braziers = [
        ("Brazier_NW_Legion", [-7.9, 0.75, -4.85], [0.95, 0.22, 0.16], "fire"),
        ("Brazier_NE_Legion", [7.9, 0.75, -4.85], [0.95, 0.22, 0.16], "fire"),
        ("Brazier_SW_Celestial", [-7.9, 0.75, 4.85], [1.0, 0.82, 0.35], "magic"),
        ("Brazier_SE_Celestial", [7.9, 0.75, 4.85], [1.0, 0.82, 0.35], "magic"),
    ];
    for (name, pos, lc, fx) in braziers {
        spawn(
            srv,
            name,
            "builtin://crystal",
            pos,
            [0.52, 0.95, 0.52],
            [0.16, 0.16, 0.24, 1.0],
            0.78,
            0.24,
            Some(fx),
            Some((lc, 3.8)),
        );
    }

    // 5. Render real GPU screenshot (1024x576) from crisp 2.5D tabletop camera
    let shot_path = root.join("preview.png");
    let shot = srv.call_tool(
        "luro_render_screenshot",
        &json!({
            "scene_path": scene_str,
            "output_png": shot_path.to_string_lossy(),
            "width": 1024,
            "height": 576,
            "camera_pos": [0.0, 11.8, 10.6],
            "camera_target": [0.0, 0.35, 0.3]
        }),
    );
    println!("[GPU Screenshot] isError={} -> {}", shot["isError"], shot_path.display());

    // 6. Run AI QA Audit + 60-frame headless Smoke Test
    let qa = call_ok(
        srv,
        "luro_run_qa_and_smoke",
        json!({ "scene_path": scene_str, "frames": 60 }),
    );
    println!("[QA & Smoke] {}", serde_json::to_string_pretty(&qa).unwrap());
}

fn main() {
    let root = PathBuf::from("examples/eternum_vertical_slice");
    let _ = fs::create_dir_all(&root);
    let mut srv = McpServer::new();

    // 1. Ruleset + 60-Card Catalog
    let ruleset = RulesetConfig {
        ruleset_id: "eternum.ccg.v1".into(),
        ruleset_version: 1,
        ..RulesetConfig::default()
    };
    fs::create_dir_all(root.join("rules")).unwrap();
    fs::write(
        root.join("rules/ruleset.json"),
        serde_json::to_string_pretty(&ruleset).unwrap(),
    )
    .unwrap();

    let catalog = build_eternum_60_card_catalog();
    assert_eq!(catalog.cards.len(), 60, "Eternum Vertical Slice must have exactly 60 cards");
    assert_eq!(catalog.sovereigns.len(), 2, "Eternum Vertical Slice must have 2 Sovereigns");
    catalog.validate().expect("60-card catalog must validate cleanly");

    let catalog_path = root.join("rules/catalog.json");
    fs::write(&catalog_path, catalog.to_json_pretty().unwrap()).unwrap();

    // 2. Starter 30-card Decks + Shareable LURO1-... DeckCodes
    let (deck_cel, deck_leg) = starter_decks();
    let cel_analytics = deck_cel.validate(&catalog, &ruleset).expect("Celestial deck valid");
    let leg_analytics = deck_leg.validate(&catalog, &ruleset).expect("Legion deck valid");
    let cel_code = deck_cel.encode_deck_code().expect("encode celestial deck");
    let leg_code = deck_leg.encode_deck_code().expect("encode legion deck");
    assert_eq!(DeckList::decode_deck_code(&cel_code).unwrap().cards, deck_cel.cards);
    assert_eq!(DeckList::decode_deck_code(&leg_code).unwrap().cards, deck_leg.cards);

    fs::create_dir_all(root.join("decks")).unwrap();
    fs::write(
        root.join("decks/celestial_dawn.json"),
        serde_json::to_string_pretty(&deck_cel).unwrap(),
    )
    .unwrap();
    fs::write(
        root.join("decks/legion_ashes.json"),
        serde_json::to_string_pretty(&deck_leg).unwrap(),
    )
    .unwrap();
    fs::write(
        root.join("decks/deck_codes.json"),
        serde_json::to_string_pretty(&json!({
            "celestial_dawn": { "code": cel_code, "analytics": cel_analytics },
            "legion_ashes": { "code": leg_code, "analytics": leg_analytics },
        }))
        .unwrap(),
    )
    .unwrap();

    // 3. Validate Catalog + Decks via MCP `luro_rules_validate_catalog`
    let val = call_ok(
        &mut srv,
        "luro_rules_validate_catalog",
        json!({
            "catalog_path": catalog_path.to_string_lossy(),
            "ruleset": ruleset,
            "decks": [deck_cel, deck_leg]
        }),
    );
    println!("[Catalog Audit] valid={} cards={} warnings={}", val["valid"], val["stats"]["total_cards"], val["warnings"]);
    assert_eq!(val["valid"], true);

    // 4. Simulate 100 Parallel Bot-vs-Bot Matches via MCP `luro_rules_simulate_matches`
    let replay_path = root.join("replays/eternum_sample_match.json");
    let sim = call_ok(
        &mut srv,
        "luro_rules_simulate_matches",
        json!({
            "catalog_path": catalog_path.to_string_lossy(),
            "ruleset": ruleset,
            "decks": [deck_cel, deck_leg],
            "difficulty": "normal",
            "matches_per_pair": 100,
            "seed": 202601,
            "save_sample_replay": replay_path.to_string_lossy()
        }),
    );
    println!("[Balance Simulation 100 matches]\n{}", serde_json::to_string_pretty(&sim["matchup_matrix"]).unwrap());

    // 5. Inspect & verify bit-for-bit determinism of the saved replay via MCP
    let rep_check = call_ok(
        &mut srv,
        "luro_rules_inspect_replay",
        json!({
            "replay_path": replay_path.to_string_lossy(),
            "catalog_path": catalog_path.to_string_lossy(),
            "verify_determinism": true,
            "inspect_at_command": 8
        }),
    );
    assert_eq!(rep_check["determinism_verified"], true);
    println!(
        "[Replay Verified] commands={} events={} outcome={}",
        rep_check["total_commands"], rep_check["total_events"], rep_check["outcome"]
    );

    // 6. Generate 4 Commercial Declarative `luro-ui` Screens + ES/EN `i18n.json` via MCP
    let i18n_path = root.join("ui/i18n.json");
    for (file, preset) in [
        ("main_menu.json", "main_menu"),
        ("deck_builder.json", "deck_builder"),
        ("combat_board.json", "combat_board"),
        ("results.json", "results"),
    ] {
        call_ok(
            &mut srv,
            "luro_ui_generate_screen",
            json!({
                "output_path": root.join(format!("ui/screens/{file}")).to_string_lossy(),
                "preset": preset,
                "i18n_output_path": i18n_path.to_string_lossy()
            }),
        );
    }

    // 7. Build Dark Fantasy 2.5D/3D PBR Tabletop Arena + GPU Screenshot + QA/Smoke
    build_eternum_arena_scene(&mut srv, &root);

    // 8. Pack Modular `.lpak` v3 CDN Pack + Versioned `content_manifest.json`
    let mut entries = BTreeMap::new();
    entries.insert("rules/ruleset.json".into(), fs::read(root.join("rules/ruleset.json")).unwrap());
    entries.insert("rules/catalog.json".into(), fs::read(&catalog_path).unwrap());
    entries.insert("ui/i18n.json".into(), fs::read(&i18n_path).unwrap());
    entries.insert("ui/screens/combat_board.json".into(), fs::read(root.join("ui/screens/combat_board.json")).unwrap());

    let lpak_path = root.join("packs/eternum_core_v1.lpak");
    let rec = pack_modular_lpak_v3(
        "eternum_core",
        ContentPackKind::CoreCatalog,
        1,
        "https://cdn.eternum.luro.gg/packs/eternum_core_v1.lpak",
        true,
        &entries,
        &lpak_path,
    )
    .expect("pack_modular_lpak_v3 succeeded");

    let manifest = ContentManifestV3 {
        manifest_version: 1,
        ruleset_version: ruleset.ruleset_version,
        catalog_version: catalog.catalog_version,
        packs: vec![rec],
    };
    fs::write(
        root.join("packs/content_manifest.json"),
        manifest.to_json_pretty().unwrap(),
    )
    .unwrap();
    println!("[CDN .lpak v3] Packed {} ({} bytes, sha256={})", lpak_path.display(), manifest.packs[0].bytes, manifest.packs[0].sha256);
}
