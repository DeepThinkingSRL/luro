//! Comprehensive deterministic & edge-case test suite (Eternum GDD Chapter 25).

use crate::*;

fn sample_catalog() -> CardCatalog {
    let mut cat = CardCatalog::new(1);

    // Sovereigns
    cat.register_sovereign(SovereignDefinition {
        id: "aurelia".into(),
        name_key: "sov.aurelia".into(),
        faction: "Celestial".into(),
        power_cost: 2,
        power_target: TargetFilter::AnyAlly,
        power_op: RuleOp::Heal { amount: 2 },
    });
    cat.register_sovereign(SovereignDefinition {
        id: "malachar".into(),
        name_key: "sov.malachar".into(),
        faction: "Undead".into(),
        power_cost: 2,
        power_target: TargetFilter::None,
        power_op: RuleOp::Summon {
            card_def_id: "skeleton_token".into(),
            count: 1,
        },
    });

    // Tokens & Core Creatures
    cat.register_card(CardDefinition::creature("skeleton_token", "Undead", Rarity::Common, 1, 1, 1));
    cat.register_card(
        CardDefinition::creature("dawn_recruit", "Celestial", Rarity::Common, 1, 1, 2)
            .with_keyword(Keyword::Guard),
    );
    cat.register_card(
        CardDefinition::creature("gaia_wolf", "Gaia", Rarity::Common, 1, 2, 1)
            .with_keyword(Keyword::Assault),
    );
    cat.register_card(
        CardDefinition::creature("veil_assassin", "Shadow", Rarity::Uncommon, 2, 3, 1)
            .with_keyword(Keyword::Stealth),
    );
    cat.register_card(
        CardDefinition::creature("venom_viper", "Shadow", Rarity::Common, 2, 1, 2)
            .with_keyword(Keyword::Poison)
            .with_keyword(Keyword::Charge),
    );
    cat.register_card(
        CardDefinition::creature("vampire_knight", "Undead", Rarity::Rare, 3, 3, 4)
            .with_keyword(Keyword::Drain)
            .with_keyword(Keyword::Charge),
    );
    cat.register_card(
        CardDefinition::creature("undying_ghoul", "Undead", Rarity::Common, 2, 2, 1)
            .with_keyword(Keyword::Reborn),
    );
    cat.register_card(
        CardDefinition::creature("stone_golem", "Neutral", Rarity::Common, 3, 2, 8)
            .with_keyword(Keyword::Shield),
    );
    cat.register_card(
        CardDefinition::creature("wandering_necromancer", "Undead", Rarity::Rare, 4, 3, 4)
            .with_effect(EffectSpec {
                trigger: TriggerKind::OnDeath,
                target: TargetFilter::None,
                op: RuleOp::Summon {
                    card_def_id: "skeleton_token".into(),
                    count: 1,
                },
                usage_scope: UsageScope::Unlimited,
                usage_limit: 1,
            }),
    );

    // Aurelius, the Immortal (Guard, Shield, once-per-match PreventDeath at 1 HP)
    cat.register_card(
        CardDefinition::creature("celestial_aurelius_001", "Celestial", Rarity::Legendary, 6, 5, 7)
            .with_keyword(Keyword::Guard)
            .with_keyword(Keyword::Shield)
            .with_effect(EffectSpec {
                trigger: TriggerKind::BeforeDamageDeath,
                target: TargetFilter::SelfEntity,
                op: RuleOp::PreventDeath { remaining_health: 1 },
                usage_scope: UsageScope::PerMatch,
                usage_limit: 1,
            }),
    );

    // Spells & Reactions
    cat.register_card(CardDefinition::spell(
        "infernal_blast",
        "Infernal",
        Rarity::Rare,
        3,
        TargetFilter::AnyCharacter,
        RuleOp::DealDamage {
            amount: 6,
            pierce_armor: false,
        },
    ));
    cat.register_card(CardDefinition::reaction(
        "celestial_shield",
        "Celestial",
        Rarity::Uncommon,
        2,
        vec![ReactionTrigger::SpellCast, ReactionTrigger::AttackDeclared],
        RuleOp::PreventDamage { amount: 4 },
    ));
    cat.register_card(CardDefinition::reaction(
        "vanish_ally",
        "Void",
        Rarity::Rare,
        1,
        vec![ReactionTrigger::SpellCast, ReactionTrigger::AllyTargeted],
        RuleOp::Exile,
    ));
    cat.register_card(CardDefinition::spell(
        "silence_wave",
        "Celestial",
        Rarity::Common,
        1,
        TargetFilter::AnyCreature,
        RuleOp::Silence,
    ));
    cat.register_card(CardDefinition::spell(
        "exile_bolt",
        "Void",
        Rarity::Rare,
        2,
        TargetFilter::AnyCreature,
        RuleOp::Exile,
    ));
    cat.register_card(CardDefinition::spell(
        "dark_resurrect",
        "Undead",
        Rarity::Rare,
        2,
        TargetFilter::None,
        RuleOp::Resurrect { count: 1 },
    ));
    cat.register_card(CardDefinition::spell(
        "mutual_cataclysm",
        "Infernal",
        Rarity::Epic,
        1,
        TargetFilter::OwnSovereign,
        RuleOp::DealDamage {
            amount: 50,
            pierce_armor: true,
        },
    ).with_effect(EffectSpec {
        trigger: TriggerKind::OnPlay,
        target: TargetFilter::EnemySovereign,
        op: RuleOp::DealDamage {
            amount: 50,
            pierce_armor: true,
        },
        usage_scope: UsageScope::Unlimited,
        usage_limit: 1,
    }));

    cat
}

fn cmd(seq: usize, actor: PlayerId, command: RuleCommand) -> RuleCommandEnvelope {
    RuleCommandEnvelope {
        command_id: format!("cmd_{seq}"),
        match_id: "m1".into(),
        expected_state_version: None,
        actor,
        command,
    }
}

fn finish_mulligans(engine: &mut RuleEngine) {
    engine
        .apply_command(cmd(
            9001,
            0,
            RuleCommand::SubmitMulligan {
                replace_instance_ids: vec![],
            },
        ))
        .expect("p0 mulligan");
    engine
        .apply_command(cmd(
            9002,
            1,
            RuleCommand::SubmitMulligan {
                replace_instance_ids: vec![],
            },
        ))
        .expect("p1 mulligan");
}

#[test]
fn catalog_json_ron_roundtrip_and_cross_reference_validation() {
    let cat = sample_catalog();
    cat.validate().expect("valid catalog");

    let json = cat.to_json_pretty().expect("to json");
    let from_j = CardCatalog::from_json(&json).expect("from json");
    assert_eq!(cat, from_j);

    let ron = cat.to_ron_pretty().expect("to ron");
    let from_r = CardCatalog::from_ron(&ron).expect("from ron");
    assert_eq!(cat, from_r);

    // Broken Summon reference must be rejected
    let mut bad = CardCatalog::new(1);
    bad.register_card(
        CardDefinition::creature("bad_card", "Undead", Rarity::Common, 1, 1, 1).with_effect(
            EffectSpec {
                trigger: TriggerKind::OnDeath,
                target: TargetFilter::None,
                op: RuleOp::Summon {
                    card_def_id: "does_not_exist".into(),
                    count: 1,
                },
                usage_scope: UsageScope::Unlimited,
                usage_limit: 1,
            },
        ),
    );
    assert!(matches!(bad.validate(), Err(RuleError::InvalidCatalog(_))));
}

#[test]
fn tactical_reaction_reduces_spell_damage_and_auto_passes_without_reserve() {
    let cat = sample_catalog();
    let d0 = vec!["infernal_blast".to_string(); 12];
    let d1 = vec!["celestial_shield".to_string(); 12];
    let mut eng = RuleEngine::new_match("m1", RulesetConfig::default(), cat, 42, "aurelia", d0, "malachar", d1)
        .expect("new match");
    finish_mulligans(&mut eng);

    // Give P0 6 energy, give P1 a creature on board (3/5) and 2 reaction reserve!
    eng.state.players[0].current_energy = 6;
    let golem_id = eng.state.next_entity_id;
    eng.state.next_entity_id += 1;
    let mut target_creature = CardInstance {
        instance_id: golem_id,
        def_id: "wandering_necromancer".into(),
        owner: 1,
        controller: 1,
        cost: 4,
        attack: 3,
        base_attack: 3,
        health: 5,
        max_health: 5,
        keywords: Default::default(),
        statuses: vec![],
        summoned_on_turn: 1,
        attacks_used_this_turn: 0,
        silenced: false,
        reborn_spent: false,
        frenzy_triggered: false,
        effect_uses_match: Default::default(),
        effect_uses_turn: Default::default(),
    };
    eng.state.players[1].board.push(target_creature.clone());
    eng.state.players[1].reaction_reserve = 2;

    // P0 casts Infernal Blast (6 dmg) on P1's creature -> opens ReactionWindow for P1!
    let blast_id = eng.state.players[0].hand[0].instance_id;
    let evs = eng
        .apply_command(cmd(
            1,
            0,
            RuleCommand::PlayCard {
                card_instance_id: blast_id,
                board_position: None,
                target: Some(TargetRef::Entity(golem_id)),
                choose_option: None,
            },
        ))
        .expect("cast blast");
    assert!(evs.iter().any(|e| matches!(e.kind, RuleEventKind::ReactionWindowOpened { responder: 1, .. })));
    assert!(eng.state.reaction_window.is_some());

    // Anti-cheat: P0's PlayerView must NOT see P1's legal reaction card IDs!
    assert!(eng.state.project_for_player(0).reaction_prompt.is_none());
    assert!(eng.state.project_for_player(1).reaction_prompt.is_some());

    // P1 responds with Celestial Shield (cost 2 reserve -> reduces 4 dmg -> creature takes 2 -> 5-2 = 3 HP!)
    let shield_id = eng.state.players[1].hand[0].instance_id;
    eng.apply_command(cmd(
        2,
        1,
        RuleCommand::RespondReaction {
            card_instance_id: shield_id,
        },
    ))
    .expect("respond reaction");
    assert!(eng.state.reaction_window.is_none());
    assert_eq!(eng.state.players[1].reaction_reserve, 0);
    assert_eq!(eng.state.players[1].board[0].health, 3);

    // Second cast with 0 reserve auto-passes immediately (no reaction window!) and kills the 3 HP creature!
    target_creature.health = 3;
    let blast2 = eng.state.players[0].hand[0].instance_id;
    let evs2 = eng
        .apply_command(cmd(
            3,
            0,
            RuleCommand::PlayCard {
                card_instance_id: blast2,
                board_position: None,
                target: Some(TargetRef::Entity(golem_id)),
                choose_option: None,
            },
        ))
        .expect("cast blast 2");
    assert!(!evs2.iter().any(|e| matches!(e.kind, RuleEventKind::ReactionWindowOpened { .. })));
    assert!(eng.state.reaction_window.is_none());
    // Necromancer died and summoned a 1/1 skeleton via OnDeath!
    assert_eq!(eng.state.players[1].board.len(), 1);
    assert_eq!(eng.state.players[1].board[0].def_id, "skeleton_token");
}

#[test]
fn reaction_cancels_spell_when_target_vanishes_without_energy_refund() {
    let cat = sample_catalog();
    let d0 = vec!["infernal_blast".to_string(); 10];
    let d1 = vec!["vanish_ally".to_string(); 10];
    let mut eng = RuleEngine::new_match("m1", RulesetConfig::default(), cat, 7, "aurelia", d0, "malachar", d1)
        .expect("match");
    finish_mulligans(&mut eng);

    eng.state.players[0].current_energy = 5;
    eng.state.players[1].reaction_reserve = 2;
    let target_id = eng.state.next_entity_id;
    eng.state.next_entity_id += 1;
    eng.state.players[1].board.push(CardInstance {
        instance_id: target_id,
        def_id: "dawn_recruit".into(),
        owner: 1,
        controller: 1,
        cost: 1,
        attack: 1,
        base_attack: 1,
        health: 2,
        max_health: 2,
        keywords: Default::default(),
        statuses: vec![],
        summoned_on_turn: 1,
        attacks_used_this_turn: 0,
        silenced: false,
        reborn_spent: false,
        frenzy_triggered: false,
        effect_uses_match: Default::default(),
        effect_uses_turn: Default::default(),
    });

    let blast = eng.state.players[0].hand[0].instance_id;
    eng.apply_command(cmd(
        1,
        0,
        RuleCommand::PlayCard {
            card_instance_id: blast,
            board_position: None,
            target: Some(TargetRef::Entity(target_id)),
            choose_option: None,
        },
    ))
    .expect("cast");
    assert_eq!(eng.state.players[0].current_energy, 2); // Paid 3

    let vanish = eng.state.players[1].hand[0].instance_id;
    let evs = eng
        .apply_command(cmd(
            2,
            1,
            RuleCommand::RespondReaction {
                card_instance_id: vanish,
            },
        ))
        .expect("react banish");
    assert!(evs.iter().any(|e| matches!(e.kind, RuleEventKind::ActionCancelled { .. })));
    // Energy was NOT refunded!
    assert_eq!(eng.state.players[0].current_energy, 2);
    assert_eq!(eng.state.players[1].exile.len(), 1);
}

#[test]
fn combat_guard_stealth_shield_poison_drain_and_reborn_work_formally() {
    let cat = sample_catalog();
    let d0 = vec!["venom_viper".to_string(), "vampire_knight".to_string(), "dawn_recruit".to_string(), "dawn_recruit".to_string(), "dawn_recruit".to_string()];
    let d1 = vec!["stone_golem".to_string(), "dawn_recruit".to_string(), "veil_assassin".to_string(), "undying_ghoul".to_string(), "dawn_recruit".to_string()];
    let mut eng = RuleEngine::new_match("m1", RulesetConfig::default(), cat, 99, "aurelia", d0, "malachar", d1)
        .expect("match");
    finish_mulligans(&mut eng);

    // Place Guard + Shielded Stone Golem + Stealthed Assassin + Reborn Ghoul on P1's board
    let make = |eng: &mut RuleEngine, def_id: &str, owner: PlayerId| -> EntityInstanceId {
        let def = eng.catalog.get_card(def_id).unwrap().clone();
        let id = eng.state.next_entity_id;
        eng.state.next_entity_id += 1;
        let mut c = CardInstance {
            instance_id: id,
            def_id: def.id,
            owner,
            controller: owner,
            cost: def.cost,
            attack: def.attack,
            base_attack: def.attack,
            health: def.health,
            max_health: def.health,
            keywords: def.keywords.clone(),
            statuses: vec![],
            summoned_on_turn: 0,
            attacks_used_this_turn: 0,
            silenced: false,
            reborn_spent: false,
            frenzy_triggered: false,
            effect_uses_match: Default::default(),
            effect_uses_turn: Default::default(),
        };
        if c.keywords.contains(&Keyword::Shield) {
            c.statuses.push(StatusKind::Shield);
        }
        if c.keywords.contains(&Keyword::Stealth) {
            c.statuses.push(StatusKind::Stealth);
        }
        eng.state.players[owner as usize].board.push(c);
        id
    };

    let guard_id = make(&mut eng, "dawn_recruit", 1);
    let golem_id = make(&mut eng, "stone_golem", 1);
    let stealth_id = make(&mut eng, "veil_assassin", 1);
    let ghoul_id = make(&mut eng, "undying_ghoul", 1);

    let viper1 = make(&mut eng, "venom_viper", 0);
    let viper2 = make(&mut eng, "venom_viper", 0);
    let vamp = make(&mut eng, "vampire_knight", 0);
    eng.state.players[0].health = 25;

    // 1. Guard must block attacking enemy Sovereign or non-Guard golem
    assert!(matches!(
        eng.apply_command(cmd(
            1,
            0,
            RuleCommand::Attack {
                attacker: TargetRef::Entity(vamp),
                target: TargetRef::Sovereign(1),
            }
        )),
        Err(RuleError::InvalidTarget(_))
    ));

    // 2. Vampire Knight (3/4 Drain) kills Guard (1/2) and heals P0 by 3 (25 -> 28)
    eng.apply_command(cmd(
        2,
        0,
        RuleCommand::Attack {
            attacker: TargetRef::Entity(vamp),
            target: TargetRef::Entity(guard_id),
        },
    ))
    .expect("vamp kills guard");
    assert_eq!(eng.state.players[0].health, 28);

    // 3. Stealthed Veil Assassin cannot be directly attacked
    assert!(matches!(
        eng.apply_command(cmd(
            3,
            0,
            RuleCommand::Attack {
                attacker: TargetRef::Entity(viper1),
                target: TargetRef::Entity(stealth_id),
            }
        )),
        Err(RuleError::InvalidTarget(_))
    ));

    // 4. Poison vs Shield: Viper #1 (1/2 Poison) attacks Stone Golem (2/8 Shield) -> Shield blocks damage AND Poison!
    eng.apply_command(cmd(
        4,
        0,
        RuleCommand::Attack {
            attacker: TargetRef::Entity(viper1),
            target: TargetRef::Entity(golem_id),
        },
    ))
    .expect("viper1 hits shield");
    let golem = eng.state.players[1].board.iter().find(|c| c.instance_id == golem_id).expect("golem survived!");
    assert_eq!(golem.health, 8);
    assert!(!golem.has_shield());

    // 5. Viper #2 hits now-unshielded Stone Golem -> effective damage = 1 -> Poison destroys 8 HP golem!
    eng.apply_command(cmd(
        5,
        0,
        RuleCommand::Attack {
            attacker: TargetRef::Entity(viper2),
            target: TargetRef::Entity(golem_id),
        },
    ))
    .expect("viper2 poisons golem");
    assert!(!eng.state.players[1].board.iter().any(|c| c.instance_id == golem_id));

    // 6. Reborn Ghoul dies and revives once with 1 HP!
    let killer = make(&mut eng, "vampire_knight", 0);
    eng.apply_command(cmd(
        6,
        0,
        RuleCommand::Attack {
            attacker: TargetRef::Entity(killer),
            target: TargetRef::Entity(ghoul_id),
        },
    ))
    .expect("kill reborn ghoul");
    let reborn_ghoul = eng.state.players[1]
        .board
        .iter()
        .find(|c| c.def_id == "undying_ghoul")
        .expect("reborn ghoul returned");
    assert_eq!(reborn_ghoul.health, 1);
    assert!(reborn_ghoul.reborn_spent);
}

#[test]
fn aurelius_prevent_death_once_and_exile_vs_resurrect_and_silence() {
    let cat = sample_catalog();
    let d0 = vec!["infernal_blast".to_string(), "silence_wave".to_string(), "exile_bolt".to_string(), "dark_resurrect".to_string(), "infernal_blast".to_string()];
    let d1 = vec!["dawn_recruit".to_string(); 6];
    let mut eng = RuleEngine::new_match("m1", RulesetConfig::default(), cat, 12, "aurelia", d0, "malachar", d1)
        .expect("match");
    finish_mulligans(&mut eng);

    eng.state.players[0].current_energy = 10;
    // Put Aurelius (5/7 Guard Shield PreventDeath(1)) on P1's board without Shield so 2 blasts test PreventDeath
    let aur_id = eng.state.next_entity_id;
    eng.state.next_entity_id += 1;
    eng.state.players[1].board.push(CardInstance {
        instance_id: aur_id,
        def_id: "celestial_aurelius_001".into(),
        owner: 1,
        controller: 1,
        cost: 6,
        attack: 5,
        base_attack: 5,
        health: 5,
        max_health: 7,
        keywords: [Keyword::Guard].into_iter().collect(),
        statuses: vec![],
        summoned_on_turn: 0,
        attacks_used_this_turn: 0,
        silenced: false,
        reborn_spent: false,
        frenzy_triggered: false,
        effect_uses_match: Default::default(),
        effect_uses_turn: Default::default(),
    });

    // Ensure P0 has two Infernal Blasts in hand
    let add_hand = |eng: &mut RuleEngine, def_id: &str, owner: PlayerId| -> EntityInstanceId {
        let def = eng.catalog.get_card(def_id).unwrap().clone();
        let id = eng.state.next_entity_id;
        eng.state.next_entity_id += 1;
        eng.state.players[owner as usize].hand.push(CardInstance {
            instance_id: id,
            def_id: def.id,
            owner,
            controller: owner,
            cost: def.cost,
            attack: def.attack,
            base_attack: def.attack,
            health: def.health,
            max_health: def.health,
            keywords: def.keywords,
            statuses: vec![],
            summoned_on_turn: 0,
            attacks_used_this_turn: 0,
            silenced: false,
            reborn_spent: false,
            frenzy_triggered: false,
            effect_uses_match: Default::default(),
            effect_uses_turn: Default::default(),
        });
        id
    };

    let b1 = add_hand(&mut eng, "infernal_blast", 0);
    let b2 = add_hand(&mut eng, "infernal_blast", 0);

    // Blast #1 deals 6 to 5 HP Aurelius -> PreventDeath keeps Aurelius alive at 1 HP!
    let evs1 = eng
        .apply_command(cmd(
            1,
            0,
            RuleCommand::PlayCard {
                card_instance_id: b1,
                board_position: None,
                target: Some(TargetRef::Entity(aur_id)),
                choose_option: None,
            },
        ))
        .expect("blast 1");
    assert!(evs1.iter().any(|e| matches!(e.kind, RuleEventKind::DeathPrevented { remaining_health: 1, .. })));
    assert_eq!(eng.state.players[1].board[0].health, 1);

    // Blast #2 deals 6 to 1 HP Aurelius -> PerMatch limit exhausted -> Aurelius dies!
    eng.apply_command(cmd(
        2,
        0,
        RuleCommand::PlayCard {
            card_instance_id: b2,
            board_position: None,
            target: Some(TargetRef::Entity(aur_id)),
            choose_option: None,
        },
    ))
    .expect("blast 2");
    assert!(eng.state.players[1].board.is_empty());

    // Exile vs Resurrect: exile a friendly necromancer -> OnDeath does NOT fire AND Resurrect cannot bring it back!
    eng.state.players[0].current_energy = 10;
    let necro_id = eng.state.next_entity_id;
    eng.state.next_entity_id += 1;
    eng.state.players[0].board.push(CardInstance {
        instance_id: necro_id,
        def_id: "wandering_necromancer".into(),
        owner: 0,
        controller: 0,
        cost: 4,
        attack: 3,
        base_attack: 3,
        health: 4,
        max_health: 4,
        keywords: Default::default(),
        statuses: vec![],
        summoned_on_turn: 0,
        attacks_used_this_turn: 0,
        silenced: false,
        reborn_spent: false,
        frenzy_triggered: false,
        effect_uses_match: Default::default(),
        effect_uses_turn: Default::default(),
    });
    let ex_id = add_hand(&mut eng, "exile_bolt", 0);
    let res_id = add_hand(&mut eng, "dark_resurrect", 0);
    eng.apply_command(cmd(
        3,
        0,
        RuleCommand::PlayCard {
            card_instance_id: ex_id,
            board_position: None,
            target: Some(TargetRef::Entity(necro_id)),
            choose_option: None,
        },
    ))
    .expect("exile");
    assert!(eng.state.players[0].board.is_empty()); // OnDeath did NOT summon a skeleton!
    assert_eq!(eng.state.players[0].exile.len(), 1);
    assert!(!eng.state.players[0].graveyard.iter().any(|c| c.def_id == "wandering_necromancer"));

    eng.apply_command(cmd(
        4,
        0,
        RuleCommand::PlayCard {
            card_instance_id: res_id,
            board_position: None,
            target: None,
            choose_option: None,
        },
    ))
    .expect("resurrect");
    assert!(eng.state.players[0].board.is_empty(), "Exiled creature must NEVER be resurrected");

    // Silence strips keywords and buffed stats back to base
    let g_id = eng.state.next_entity_id;
    eng.state.next_entity_id += 1;
    eng.state.players[1].board.push(CardInstance {
        instance_id: g_id,
        def_id: "dawn_recruit".into(),
        owner: 1,
        controller: 1,
        cost: 1,
        attack: 9,
        base_attack: 1,
        health: 9,
        max_health: 9,
        keywords: [Keyword::Guard, Keyword::Shield].into_iter().collect(),
        statuses: vec![StatusKind::Shield],
        summoned_on_turn: 0,
        attacks_used_this_turn: 0,
        silenced: false,
        reborn_spent: false,
        frenzy_triggered: false,
        effect_uses_match: Default::default(),
        effect_uses_turn: Default::default(),
    });
    let sil_id = add_hand(&mut eng, "silence_wave", 0);
    eng.apply_command(cmd(
        5,
        0,
        RuleCommand::PlayCard {
            card_instance_id: sil_id,
            board_position: None,
            target: Some(TargetRef::Entity(g_id)),
            choose_option: None,
        },
    ))
    .expect("silence");
    let silenced = &eng.state.players[1].board[0];
    assert!(silenced.silenced);
    assert!(silenced.keywords.is_empty());
    assert_eq!(silenced.attack, 1);
    assert_eq!(silenced.health, 2);
}

#[test]
fn full_board_full_hand_burn_fatigue_initiative_idempotency_and_replay_determinism() {
    let cat = sample_catalog();
    let d0 = vec!["dawn_recruit".to_string(); 4]; // Small deck to hit fatigue quickly!
    let d1 = vec!["dawn_recruit".to_string(); 14];
    let mut eng = RuleEngine::new_match("m1", RulesetConfig::default(), cat.clone(), 2026, "aurelia", d0, "malachar", d1)
        .expect("match");
    finish_mulligans(&mut eng);

    // Anti-cheat PlayerView hides opponent hand & seed; SpectatorView hides hands unless revealed
    let pv0 = eng.state.project_for_player(0);
    assert_eq!(pv0.own_hand.len(), 4); // 3 opening + 1 turn-1 draw
    assert_eq!(pv0.players[1].hand_count, 4);
    assert!(eng.state.project_for_spectator(false).revealed_hands.is_none());
    assert!(eng.state.project_for_spectator(true).revealed_hands.is_some());

    // Optimistic version check rejects wrong version
    let bad_ver = RuleCommandEnvelope {
        command_id: "bad_ver".into(),
        match_id: "m1".into(),
        expected_state_version: Some(999),
        actor: 0,
        command: RuleCommand::EndTurn,
    };
    assert!(matches!(eng.apply_command(bad_ver), Err(RuleError::StateVersionMismatch { .. })));

    // P0 ends turn (idempotent replay of same command_id returns same events without advancing again!)
    let end_cmd = RuleCommandEnvelope {
        command_id: "end_t1".into(),
        match_id: "m1".into(),
        expected_state_version: Some(eng.state.state_version),
        actor: 0,
        command: RuleCommand::EndTurn,
    };
    let evs_first = eng.apply_command(end_cmd.clone()).expect("end turn 1");
    let ver_after = eng.state.state_version;
    let evs_dup = eng.apply_command(end_cmd).expect("idempotent retry");
    assert_eq!(evs_first, evs_dup);
    assert_eq!(eng.state.state_version, ver_after);

    // Player 2 uses Initiative Token (+1 temp energy)
    assert_eq!(eng.state.active_player, 1);
    assert_eq!(eng.state.players[1].current_energy, 1);
    eng.apply_command(cmd(10, 1, RuleCommand::UseInitiativeToken))
        .expect("use initiative token");
    assert_eq!(eng.state.players[1].current_energy, 2);
    assert!(!eng.state.players[1].has_initiative_token);

    // End P1 turn -> P0's deck is empty -> Fatigue #1 deals 1 damage (30 -> 29)!
    eng.apply_command(cmd(11, 1, RuleCommand::EndTurn)).expect("end p1");
    assert_eq!(eng.state.players[0].fatigue_counter, 1);
    assert_eq!(eng.state.players[0].health, 29);

    // End P0, End P1 -> Fatigue #2 deals 2 damage (29 -> 27)!
    eng.apply_command(cmd(12, 0, RuleCommand::EndTurn)).expect("end p0");
    eng.apply_command(cmd(13, 1, RuleCommand::EndTurn)).expect("end p1");
    assert_eq!(eng.state.players[0].fatigue_counter, 2);
    assert_eq!(eng.state.players[0].health, 27);

    // Full replay from scratch reproduces EXACT state bit-for-bit!
    let replayed = RuleEngine::replay_from_scratch(&eng.replay, &cat).expect("replay");
    assert_eq!(replayed.state, eng.state);
    assert_eq!(replayed.replay.events, eng.replay.events);
}

#[test]
fn simultaneous_sovereign_death_produces_draw_and_loop_limit_rolls_back() {
    let mut cat = sample_catalog();
    // Add a deliberate infinite-loop card (OnSummon -> Destroy Self, OnDeath -> Summon Self)
    cat.register_card(
        CardDefinition::creature("infinite_imp", "Infernal", Rarity::Common, 1, 1, 1)
            .with_effect(EffectSpec {
                trigger: TriggerKind::OnSummon,
                target: TargetFilter::SelfEntity,
                op: RuleOp::Destroy,
                usage_scope: UsageScope::Unlimited,
                usage_limit: 1,
            })
            .with_effect(EffectSpec {
                trigger: TriggerKind::OnDeath,
                target: TargetFilter::None,
                op: RuleOp::Summon {
                    card_def_id: "infinite_imp".into(),
                    count: 1,
                },
                usage_scope: UsageScope::Unlimited,
                usage_limit: 1,
            }),
    );

    let d0 = vec!["infinite_imp".to_string(), "mutual_cataclysm".to_string(), "mutual_cataclysm".to_string(), "mutual_cataclysm".to_string(), "mutual_cataclysm".to_string()];
    let d1 = vec!["dawn_recruit".to_string(); 5];
    let mut eng = RuleEngine::new_match("m1", RulesetConfig::default(), cat, 5, "aurelia", d0, "malachar", d1)
        .expect("match");
    finish_mulligans(&mut eng);
    eng.state.players[0].current_energy = 5;

    // 1. Infinite loop triggers LoopLimitExceeded and rolls back state atomically!
    let imp_id = eng.state.players[0]
        .hand
        .iter()
        .find(|c| c.def_id == "infinite_imp")
        .unwrap()
        .instance_id;
    let ver_before = eng.state.state_version;
    let res = eng.apply_command(cmd(
        1,
        0,
        RuleCommand::PlayCard {
            card_instance_id: imp_id,
            board_position: None,
            target: None,
            choose_option: None,
        },
    ));
    assert!(matches!(res, Err(RuleError::LoopLimitExceeded(_))));
    assert_eq!(eng.state.state_version, ver_before);
    assert!(eng.state.players[0].board.is_empty());

    // 2. Mutual Cataclysm kills both Sovereigns simultaneously -> MatchOutcome::Draw!
    let cat_id = eng.state.players[0]
        .hand
        .iter()
        .find(|c| c.def_id == "mutual_cataclysm")
        .unwrap()
        .instance_id;
    eng.apply_command(cmd(
        2,
        0,
        RuleCommand::PlayCard {
            card_instance_id: cat_id,
            board_position: None,
            target: None,
            choose_option: None,
        },
    ))
    .expect("mutual cataclysm");
    assert_eq!(
        eng.state.status,
        MatchStatus::Finished(MatchOutcome::Draw {
            reason: "simultaneous_sovereign_death".into()
        })
    );
}

fn build_legal_test_deck(name: &str, sovereign: &str, faction: &str, card_pool: &[&str]) -> DeckList {
    let mut cards = Vec::with_capacity(30);
    let mut idx = 0;
    while cards.len() < 30 {
        cards.push(card_pool[idx % card_pool.len()].to_string());
        idx += 1;
    }
    DeckList {
        name: name.into(),
        sovereign_id: sovereign.into(),
        faction: faction.into(),
        format: GameFormat::Eternal,
        cards,
    }
}

#[test]
fn deck_validation_formats_analytics_and_deck_code_roundtrip() {
    let mut cat = sample_catalog();
    // Register 15 distinct Neutral/Celestial cards so we can build a strict 30-card (max 2 copies) legal deck
    for i in 0..14 {
        let cost = ((i % 6) + 1) as u32;
        cat.register_card(CardDefinition::creature(
            format!("celestial_unit_{i}"),
            "Celestial",
            Rarity::Common,
            cost,
            cost as i32,
            (cost as i32) + 1,
        ));
    }
    let mut cards = Vec::new();
    for i in 0..14 {
        cards.push(format!("celestial_unit_{i}"));
        cards.push(format!("celestial_unit_{i}"));
    }
    cards.push("celestial_aurelius_001".into()); // 1 Legendary
    cards.push("dawn_recruit".into()); // 1 Common -> total 30!

    let deck = DeckList {
        name: "Celestial Midrange".into(),
        sovereign_id: "aurelia".into(),
        faction: "Celestial".into(),
        format: GameFormat::Standard {
            allowed_expansions: vec!["Core".into()],
        },
        cards,
    };

    let ruleset = RulesetConfig::default();
    let analytics = deck.validate(&cat, &ruleset).expect("deck must be valid");
    assert_eq!(analytics.total_cards, 30);
    assert_eq!(analytics.legendary_count, 1);
    assert!(analytics.average_cost > 2.5 && analytics.average_cost < 4.5);

    // CommonOnly rejects Legendary Aurelius; Singleton rejects 2x copies
    let mut common_deck = deck.clone();
    common_deck.format = GameFormat::CommonOnly;
    assert!(common_deck.validate(&cat, &ruleset).is_err());

    let mut singleton_deck = deck.clone();
    singleton_deck.format = GameFormat::Singleton;
    assert!(singleton_deck.validate(&cat, &ruleset).is_err());

    // Wrong faction card rejected
    let mut bad_fac = deck.clone();
    bad_fac.cards[0] = "vampire_knight".into(); // Undead in Celestial deck!
    assert!(bad_fac.validate(&cat, &ruleset).is_err());

    // DeckCode encode/decode roundtrip + tamper detection
    let code = deck.encode_deck_code().expect("encode deck code");
    assert!(code.starts_with("LURO1-"));
    let decoded = DeckList::decode_deck_code(&code).expect("decode deck code");
    assert_eq!(decoded.name, deck.name);
    assert_eq!(decoded.sovereign_id, deck.sovereign_id);
    assert_eq!(decoded.cards.len(), 30);

    let mut tampered = code.clone();
    tampered.push('A');
    assert!(DeckList::decode_deck_code(&tampered).is_err());
}

#[test]
fn rule_bot_detects_immediate_lethal_and_completes_games_on_all_6_tiers() {
    let cat = sample_catalog();
    let ruleset = RulesetConfig::default();
    let d0 = vec!["vampire_knight".to_string(); 8];
    let d1 = vec!["dawn_recruit".to_string(); 8];
    let mut eng = RuleEngine::new_match("m1", ruleset.clone(), cat.clone(), 11, "aurelia", d0, "malachar", d1)
        .expect("match");
    finish_mulligans(&mut eng);

    // Put a 5/5 creature on P0's board and set P1 Sovereign HP to 4 (immediate lethal!)
    let id = eng.state.next_entity_id;
    eng.state.next_entity_id += 1;
    eng.state.players[0].board.push(CardInstance {
        instance_id: id,
        def_id: "vampire_knight".into(),
        owner: 0,
        controller: 0,
        cost: 3,
        attack: 5,
        base_attack: 5,
        health: 5,
        max_health: 5,
        keywords: Default::default(),
        statuses: vec![],
        summoned_on_turn: 0,
        attacks_used_this_turn: 0,
        silenced: false,
        reborn_spent: false,
        frenzy_triggered: false,
        effect_uses_match: Default::default(),
        effect_uses_turn: Default::default(),
    });
    eng.state.players[1].health = 4;

    let view = eng.state.project_for_player(0);
    let mut rng = DeterministicRng::from_seed(77);
    let bot = RuleBot::new(BotDifficulty::Normal);
    let chosen = bot.choose_command(&view, &cat, &ruleset, &mut rng);
    assert_eq!(
        chosen,
        RuleCommand::Attack {
            attacker: TargetRef::Entity(id),
            target: TargetRef::Sovereign(1),
        }
    );

    // Every single difficulty tier plays a clean complete game with zero errors!
    let deck_a = build_legal_test_deck("Celestial", "aurelia", "Celestial", &["dawn_recruit", "stone_golem", "celestial_shield", "vampire_knight"]);
    let deck_b = build_legal_test_deck("Undead", "malachar", "Undead", &["undying_ghoul", "wandering_necromancer", "venom_viper", "infernal_blast"]);
    for (idx, diff) in [
        BotDifficulty::Beginner,
        BotDifficulty::Easy,
        BotDifficulty::Normal,
        BotDifficulty::Hard,
        BotDifficulty::Expert,
        BotDifficulty::Legendary,
    ]
    .into_iter()
    .enumerate()
    {
        let m = BalanceSimulator::run_single_match(&cat, &ruleset, &deck_a, &deck_b, diff, diff, 100 + idx as u64);
        assert!(m.error.is_none(), "Difficulty {diff:?} failed: {:?}", m.error);
        assert!(m.turns > 0);
    }
}

#[test]
fn parallel_balance_simulator_and_matchup_matrix_are_deterministic_and_fast() {
    let cat = sample_catalog();
    let ruleset = RulesetConfig::default();

    let aggro = build_legal_test_deck(
        "Aggro",
        "malachar",
        "Undead",
        &["gaia_wolf", "venom_viper", "undying_ghoul", "vampire_knight", "infernal_blast"],
    );
    let midrange = build_legal_test_deck(
        "Midrange",
        "aurelia",
        "Celestial",
        &["dawn_recruit", "stone_golem", "vampire_knight", "wandering_necromancer", "celestial_shield"],
    );
    let control = build_legal_test_deck(
        "Control",
        "aurelia",
        "Celestial",
        &["dawn_recruit", "stone_golem", "celestial_aurelius_001", "infernal_blast", "celestial_shield", "silence_wave"],
    );

    // 1. Parallel simulation determinism check
    let rep1 = BalanceSimulator::simulate_matchup(
        &cat,
        &ruleset,
        &midrange,
        &aggro,
        BotDifficulty::Hard,
        BotDifficulty::Beginner,
        16,
        555,
    );
    let rep2 = BalanceSimulator::simulate_matchup(
        &cat,
        &ruleset,
        &midrange,
        &aggro,
        BotDifficulty::Hard,
        BotDifficulty::Beginner,
        16,
        555,
    );
    assert_eq!(rep1.errors, 0);
    assert_eq!(rep1.completed_cleanly, 16);
    assert_eq!(rep1.deck_a_wins, rep2.deck_a_wins);
    assert_eq!(rep1.deck_b_wins, rep2.deck_b_wins);
    assert!(rep1.total_reaction_windows > 0, "Expected tactical reactions to trigger in simulation");

    // 2. 3x3 Archetype Matchup Matrix
    let matrix = BalanceSimulator::build_matchup_matrix(
        &cat,
        &ruleset,
        &[aggro, midrange, control],
        BotDifficulty::Normal,
        8,
        1234,
    );
    assert_eq!(matrix.deck_names.len(), 3);
    assert_eq!(matrix.win_rates.len(), 3);
    for i in 0..3 {
        for j in 0..3 {
            let sym = (matrix.win_rates[i][j] + matrix.win_rates[j][i] - 1.0).abs();
            assert!(sym < 1e-4, "Matrix asymmetry at ({i},{j}): {}", sym);
        }
    }
}
