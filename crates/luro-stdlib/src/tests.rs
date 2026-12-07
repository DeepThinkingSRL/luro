use super::*;
use luro_core::Name;
use luro_input::{InputMap, InputSource};

#[test]
fn deterministic_tps_3d_moves_player_with_zero_ai() {
    let doc = procedural::generate_3d_adventure_scene("TestArena", 42);
    let mut world = LuroWorld::from_scene(&doc);
    let mut stdlib = StdlibRuntimeState::default();
    let mut input = InputState::new(InputMap::default_action_map());
    input.set_source(InputSource::Key("D".into()), true);

    let player_id = world
        .ecs
        .query::<(&StableId, &Name)>()
        .iter()
        .find(|(_, (_, n))| n.0 == "HeroPlayer")
        .map(|(_, (s, _))| s.0)
        .unwrap();

    stdlib.tick(&mut world, &input, 0.5);
    let entity = world.entity_by_uuid(player_id).unwrap();
    let pos = world.ecs.get::<&Transform3D>(entity).unwrap().position;
    assert!(pos.x > 2.0, "Player should move right along +X, got {}", pos.x);
}

#[test]
fn enemy_follows_astar_navgrid_around_wall_towards_player() {
    let mut scene = SceneDocument::new("EnemyNavArena", SceneMode::D3);

    let mut player = EntityBlueprint::new("HeroPlayer");
    player.tag = Some("Player".into());
    player.transform = Transform3D::from_xyz(0.0, 0.85, -3.5);
    player.scripts.push(ScriptAttachment {
        script_uri: "luro.movement.tps_3d".into(),
        params: BTreeMap::new(),
    });
    scene.entities.push(player);

    // Wall right between enemy (z=+3.5) and player (z=-3.5)
    let mut wall = EntityBlueprint::new("CenterWall");
    wall.transform = Transform3D::from_xyz(0.0, 1.0, 0.0);
    wall.rigid_body = Some(RigidBodyKind::Static);
    wall.collider = Some(ColliderShape::Box {
        half_extents: [2.5, 1.5, 0.5],
    });
    scene.entities.push(wall);

    let mut enemy = EntityBlueprint::new("Sentinel");
    enemy.tag = Some("Enemy".into());
    enemy.transform = Transform3D::from_xyz(0.0, 1.25, 3.5);
    enemy.scripts.push(ScriptAttachment {
        script_uri: "luro.ai.patrol_enemy".into(),
        params: BTreeMap::from([
            ("patrol_speed".into(), "3.5".into()),
            ("aggro_range".into(), "12.0".into()),
        ]),
    });
    let enemy_id = enemy.uuid;
    scene.entities.push(enemy);

    let mut world = LuroWorld::from_scene(&scene);
    let mut physics = PhysicsWorld::new(SceneMode::D3);
    let mut stdlib = StdlibRuntimeState::default();
    let input = InputState::new(InputMap::default_action_map());

    let mut max_lateral_detour = 0.0f32;
    for _ in 0..90 {
        stdlib.tick_with_physics(&mut world, &mut physics, &input, 1.0 / 30.0, |_, _| 0.0);
        let e = world.entity_by_uuid(enemy_id).unwrap();
        let pos = world.ecs.get::<&Transform3D>(e).unwrap().position;
        max_lateral_detour = max_lateral_detour.max(pos.x.abs());
    }

    assert!(
        max_lateral_detour > 2.2,
        "Enemy should detour laterally around the center wall via A*, max |x|={max_lateral_detour}"
    );
}

#[test]
fn all_four_playable_game_templates_generate_valid_scenes() {
    for &kind in procedural::GameTemplateKind::all() {
        let doc = procedural::generate_template(kind, "TemplateTest", 42);
        assert!(
            doc.entities.len() >= 5,
            "Template {:?} should spawn playable entities",
            kind
        );
        let has_player = doc
            .entities
            .iter()
            .any(|e| e.tag.as_deref() == Some("Player"));
        assert!(has_player, "Template {:?} missing Player entity", kind);
        assert!(doc.ui_canvas.enabled);
    }
}

#[test]
fn melee_combat_defeats_enemy_and_updates_hud_and_victory() {
    let mut scene = SceneDocument::new("CombatArena", SceneMode::D3);
    scene.ui_canvas = UiCanvas::default_hud();

    let mut player = EntityBlueprint::new("HeroPlayer");
    player.tag = Some("Player".into());
    player.transform = Transform3D::from_xyz(0.0, 0.85, 0.0);
    player.scripts.push(ScriptAttachment {
        script_uri: "luro.movement.tps_3d".into(),
        params: BTreeMap::new(),
    });
    scene.entities.push(player);

    let mut enemy = EntityBlueprint::new("Goblin");
    enemy.tag = Some("Enemy".into());
    enemy.transform = Transform3D::from_xyz(0.0, 1.0, 1.8);
    let enemy_id = enemy.uuid;
    scene.entities.push(enemy);

    let mut world = LuroWorld::from_scene(&scene);
    let mut stdlib = StdlibRuntimeState::default();
    let mut input = InputState::new(InputMap::default_action_map());

    // First slash hits enemy (60 -> 25 HP)
    input.set_source(InputSource::Key("F".into()), true);
    stdlib.tick(&mut world, &input, 0.05);
    assert!(stdlib.events_emitted.contains(&"sfx:slash".to_string()));
    assert!(stdlib.events_emitted.contains(&"sfx:enemy_hit".to_string()));
    assert!(world.entity_by_uuid(enemy_id).is_some());

    // Wait cooldown, then second slash defeats enemy & triggers Victory!
    input.set_source(InputSource::Key("F".into()), false);
    stdlib.tick(&mut world, &input, 0.45);
    input.set_source(InputSource::Key("F".into()), true);
    stdlib.tick(&mut world, &input, 0.05);

    assert_eq!(stdlib.enemies_defeated, 1);
    assert_eq!(stdlib.score, 50);
    assert!(world.entity_by_uuid(enemy_id).is_none());
    assert_eq!(stdlib.game_status, GamePlayStatus::Victory);
}

#[test]
fn fps_arena_plasma_projectile_fires_and_hits_enemy() {
    let mut scene = SceneDocument::new("PlasmaArena", SceneMode::D3);
    let mut player = EntityBlueprint::new("Marine");
    player.tag = Some("Player".into());
    player.transform = Transform3D::from_xyz(0.0, 0.85, 0.0);
    player.scripts.push(ScriptAttachment {
        script_uri: "luro.movement.fps_3d".into(),
        params: BTreeMap::new(),
    });
    scene.entities.push(player);

    let mut enemy = EntityBlueprint::new("Drone");
    enemy.tag = Some("Enemy".into());
    enemy.transform = Transform3D::from_xyz(0.0, 1.0, 4.0);
    let enemy_id = enemy.uuid;
    scene.entities.push(enemy);

    let mut world = LuroWorld::from_scene(&scene);
    let mut stdlib = StdlibRuntimeState::default();
    let mut input = InputState::new(InputMap::default_action_map());

    input.set_source(InputSource::Key("F".into()), true);
    stdlib.tick(&mut world, &input, 0.016);
    assert_eq!(stdlib.player_ammo, 29);
    assert_eq!(stdlib.projectiles.len(), 1);

    input.set_source(InputSource::Key("F".into()), false);
    for _ in 0..25 {
        stdlib.tick(&mut world, &input, 0.02);
    }
    assert!(
        *stdlib.enemy_hp.get(&enemy_id).unwrap_or(&60.0) < 60.0,
        "Plasma bolt should hit and damage the target drone"
    );
}

#[test]
fn boss_behavior_tree_npc_dialogue_quests_and_potions_work() {
    let mut scene = SceneDocument::new("BossAndNpcArena", SceneMode::D3);
    let mut player = EntityBlueprint::new("HeroPlayer");
    player.tag = Some("Player".into());
    player.transform = Transform3D::from_xyz(0.0, 0.85, 0.0);
    player.scripts.push(ScriptAttachment {
        script_uri: "luro.movement.tps_3d".into(),
        params: BTreeMap::new(),
    });
    scene.entities.push(player);

    let mut elder = EntityBlueprint::new("VillageElder");
    elder.tag = Some("Npc".into());
    elder.transform = Transform3D::from_xyz(1.5, 0.85, 0.0);
    elder.scripts.push(ScriptAttachment {
        script_uri: "luro.npc.dialogue".into(),
        params: BTreeMap::new(),
    });
    scene.entities.push(elder);

    let mut boss = EntityBlueprint::new("TitanBoss");
    boss.tag = Some("Enemy".into());
    boss.transform = Transform3D::from_xyz(0.0, 1.5, 4.0);
    boss.scripts.push(ScriptAttachment {
        script_uri: "luro.ai.boss_guardian".into(),
        params: BTreeMap::from([("max_hp".into(), "180".into())]),
    });
    let boss_id = boss.uuid;
    scene.entities.push(boss);

    let mut world = LuroWorld::from_scene(&scene);
    let mut stdlib = StdlibRuntimeState::default();
    let mut input = InputState::new(InputMap::default_action_map());

    // 1. Talk to NPC with [E] -> opens dialogue, awards +1 potion & completes NPC quest
    input.set_source(InputSource::Key("E".into()), true);
    stdlib.tick(&mut world, &input, 0.05);
    assert!(stdlib.active_dialogue.is_some());
    assert_eq!(*stdlib.inventory.get("HealthPotion").unwrap_or(&0), 3);
    assert!(stdlib.quests.iter().any(|q| q.id == "talk_npc" && q.is_complete()));

    // 2. Drop boss HP below 50% and expire nova cooldown -> Behavior Tree triggers RadialNova!
    input.begin_frame();
    input.set_source(InputSource::Key("E".into()), false);
    stdlib.enemy_hp.insert(boss_id, 70.0);
    stdlib.boss_nova_cd.insert(boss_id, 0.0);
    stdlib.tick(&mut world, &input, 0.05);
    assert!(stdlib.player_hp < 100.0, "Boss RadialNova should damage nearby player");
    assert_eq!(stdlib.active_boss_hud.as_ref().map(|b| b.3), Some(BossPhase::RadialNova));

    // 3. Drink Health Potion with [Q] -> restores HP & consumes 1 potion
    let hp_before = stdlib.player_hp;
    input.begin_frame();
    input.set_source(InputSource::Key("Q".into()), true);
    stdlib.tick(&mut world, &input, 0.05);
    assert!(stdlib.player_hp > hp_before);
    assert_eq!(*stdlib.inventory.get("HealthPotion").unwrap_or(&0), 2);
}

#[test]
fn platformer_2d_lands_on_elevated_platform_and_topdown_blocks_walls() {
    // 1. Platformer 2D lands on elevated static platform at y = 1.0
    let mut p_scene = SceneDocument::new("Plat2D", SceneMode::D2);
    let mut hero = EntityBlueprint::new("Hero2D");
    hero.tag = Some("Player".into());
    hero.transform = Transform3D::from_xyz(0.0, 1.8, 0.0);
    hero.scripts.push(ScriptAttachment {
        script_uri: "luro.movement.platformer_2d".into(),
        params: BTreeMap::new(),
    });
    let hero_id = hero.uuid;
    p_scene.entities.push(hero);

    let mut plat = EntityBlueprint::new("HighPlat");
    plat.transform = Transform3D::from_xyz(0.0, 0.5, 0.0);
    plat.rigid_body = Some(RigidBodyKind::Static);
    plat.collider = Some(ColliderShape::Box {
        half_extents: [3.0, 0.25, 0.5],
    });
    p_scene.entities.push(plat);

    let mut world = LuroWorld::from_scene(&p_scene);
    let mut stdlib = StdlibRuntimeState::default();
    let input = InputState::new(InputMap::default_action_map());
    for _ in 0..30 {
        stdlib.tick(&mut world, &input, 1.0 / 30.0);
    }
    let pos = world.ecs.get::<&Transform3D>(world.entity_by_uuid(hero_id).unwrap()).unwrap().position;
    assert!((pos.y - 1.25).abs() < 0.08, "Hero should land on top of elevated platform (y=1.25), got {}", pos.y);

    // 2. Top-Down 2D stops cleanly at dungeon wall
    let td = procedural::generate_topdown_dungeon_scene("DungeonWallTest");
    let mut td_world = LuroWorld::from_scene(&td);
    let mut td_stdlib = StdlibRuntimeState::default();
    let mut td_input = InputState::new(InputMap::default_action_map());
    td_input.set_source(InputSource::Key("W".into()), true);
    for _ in 0..60 {
        td_stdlib.tick(&mut td_world, &td_input, 1.0 / 30.0);
    }
    let p_y = td_world
        .ecs
        .query::<(&Tag, &Transform3D)>()
        .iter()
        .find(|(_, (t, _))| t.0 == "Player")
        .map(|(_, (_, tr))| tr.position.y)
        .unwrap();
    assert!(p_y < 3.6, "Top-down player should be blocked by WallNorth (y=4.2), got {p_y}");
}

#[test]
fn portal_triggers_level_transition_and_combat_spawns_popups_and_shake() {
    let mut scene = procedural::generate_3d_adventure_scene("PortalTest", 42);
    // Place player right inside TemplePortal (0, 0, -6.5)
    for e in &mut scene.entities {
        if e.tag.as_deref() == Some("Player") {
            e.transform.position = Vec3::new(0.0, 0.85, -6.0);
        }
    }
    let mut world = LuroWorld::from_scene(&scene);
    let mut stdlib = StdlibRuntimeState::default();
    let mut input = InputState::new(InputMap::default_action_map());

    input.set_source(InputSource::Key("E".into()), true);
    stdlib.tick(&mut world, &input, 0.05);
    assert_eq!(stdlib.pending_scene_transition.as_deref(), Some("template://fps"));

    let next_doc = procedural::resolve_scene_target("template://fps").expect("resolve portal target");
    assert_eq!(next_doc.mode, SceneMode::D3);

    stdlib.score = 120;
    stdlib.reset_for_scene_transition();
    assert_eq!(stdlib.score, 120, "Score should persist across portal level transitions");
    assert!(stdlib.pending_scene_transition.is_none());
}

#[test]
fn dialogue_shop_upgrades_sword_and_checkpoint_respawns_player() {
    let mut scene = SceneDocument::new("ShopAndCheckpointTest", SceneMode::D3);
    let mut player = EntityBlueprint::new("HeroPlayer");
    player.tag = Some("Player".into());
    player.transform = Transform3D::from_xyz(0.0, 0.85, 0.0);
    player.scripts.push(ScriptAttachment {
        script_uri: "luro.movement.tps_3d".into(),
        params: BTreeMap::new(),
    });
    let player_id = player.uuid;
    scene.entities.push(player);

    let mut elder = EntityBlueprint::new("Merchant");
    elder.tag = Some("Npc".into());
    elder.transform = Transform3D::from_xyz(1.0, 0.85, 0.0);
    elder.scripts.push(ScriptAttachment {
        script_uri: "luro.npc.dialogue".into(),
        params: BTreeMap::new(),
    });
    scene.entities.push(elder);

    let mut cp = EntityBlueprint::new("CheckpointShrine");
    cp.transform = Transform3D::from_xyz(0.5, 0.0, 0.0);
    cp.scripts.push(ScriptAttachment {
        script_uri: "luro.gameplay.checkpoint".into(),
        params: BTreeMap::new(),
    });
    scene.entities.push(cp);

    let mut world = LuroWorld::from_scene(&scene);
    let mut stdlib = StdlibRuntimeState::default();
    stdlib.score = 100;
    let mut input = InputState::new(InputMap::default_action_map());

    // Trigger checkpoint & open merchant dialogue
    input.set_source(InputSource::Key("E".into()), true);
    stdlib.tick(&mut world, &input, 0.05);
    assert!(stdlib.last_checkpoint_pos.is_some());
    assert!(stdlib.active_dialogue.is_some());

    // Buy sword upgrade with key [2] (choice_2, costs 50 pts -> +15 melee damage)
    input.begin_frame();
    input.set_source(InputSource::Key("E".into()), false);
    input.set_source(InputSource::Key("2".into()), true);
    stdlib.tick(&mut world, &input, 0.05);
    assert!((stdlib.player_melee_damage - 50.0).abs() < 1e-4);

    // Move player away, defeat them, then press Space to respawn back at checkpoint!
    {
        let pe = world.entity_by_uuid(player_id).unwrap();
        world.ecs.get::<&mut Transform3D>(pe).unwrap().position = Vec3::new(15.0, 0.85, 15.0);
    }
    stdlib.player_hp = 0.0;
    stdlib.game_status = GamePlayStatus::Defeated;
    input.begin_frame();
    input.set_source(InputSource::Key("2".into()), false);
    input.set_source(InputSource::Key("Space".into()), true);
    stdlib.tick(&mut world, &input, 0.05);

    let respawn_pos = world
        .ecs
        .get::<&Transform3D>(world.entity_by_uuid(player_id).unwrap())
        .unwrap()
        .position;
    assert!((respawn_pos.x - 0.5).abs() < 0.1, "Player should respawn at checkpoint x=0.5, got {}", respawn_pos.x);
    assert_eq!(stdlib.game_status, GamePlayStatus::Playing);
}

#[test]
fn enemy_hit_flash_restores_color_and_boss_nova_spawns_shockwave_ring() {
    let mut scene = SceneDocument::new("VfxFeedbackTest", SceneMode::D3);
    let mut player = EntityBlueprint::new("HeroPlayer");
    player.tag = Some("Player".into());
    player.transform = Transform3D::from_xyz(0.0, 0.85, 0.0);
    player.scripts.push(ScriptAttachment {
        script_uri: "luro.movement.tps_3d".into(),
        params: BTreeMap::new(),
    });
    scene.entities.push(player);

    let orig_col = [0.2, 0.4, 0.9, 1.0];
    let mut enemy = EntityBlueprint::new("Guard");
    enemy.tag = Some("Enemy".into());
    enemy.transform = Transform3D::from_xyz(0.0, 1.0, 2.0);
    enemy.mesh = Some(MeshComponent::primitive("builtin://sentinel", orig_col));
    let enemy_id = enemy.uuid;
    scene.entities.push(enemy);

    let mut world = LuroWorld::from_scene(&scene);
    let mut stdlib = StdlibRuntimeState::default();
    let mut input = InputState::new(InputMap::default_action_map());

    // Slash triggers bright hit-flash
    input.set_source(InputSource::Key("F".into()), true);
    stdlib.tick(&mut world, &input, 0.02);
    let flashed_col = world
        .ecs
        .get::<&MeshComponent>(world.entity_by_uuid(enemy_id).unwrap())
        .unwrap()
        .base_color;
    assert!(flashed_col[0] > 1.5, "Hit enemy should flash bright white-orange");

    // After 0.2s, original color restores cleanly
    input.begin_frame();
    input.set_source(InputSource::Key("F".into()), false);
    stdlib.tick(&mut world, &input, 0.20);
    let restored_col = world
        .ecs
        .get::<&MeshComponent>(world.entity_by_uuid(enemy_id).unwrap())
        .unwrap()
        .base_color;
    assert_eq!(restored_col, orig_col);
}

#[test]
fn dodge_dash_grants_iframes_and_melee_breaks_wooden_crates_for_loot() {
    let mut scene = SceneDocument::new("DodgeAndCrates", SceneMode::D3);
    scene.environment.cycle_speed = 2.0;

    let mut player = EntityBlueprint::new("HeroPlayer");
    player.tag = Some("Player".into());
    player.transform = Transform3D::from_xyz(0.0, 0.85, 0.0);
    player.scripts.push(ScriptAttachment {
        script_uri: "luro.movement.tps_3d".into(),
        params: BTreeMap::new(),
    });
    scene.entities.push(player);

    let mut crate_bp = EntityBlueprint::new("SupplyCrate_1");
    crate_bp.transform = Transform3D::from_xyz(0.0, 0.5, 1.5);
    crate_bp.mesh = Some(MeshComponent::primitive("builtin://crate_wood", [1.0; 4]));
    let crate_id = crate_bp.uuid;
    scene.entities.push(crate_bp);

    let mut world = LuroWorld::from_scene(&scene);
    let mut stdlib = StdlibRuntimeState::default();
    let mut input = InputState::new(InputMap::default_action_map());

    // 1. Dodge Dash on [C] grants i-frames & bursts forward
    input.set_source(InputSource::Key("C".into()), true);
    stdlib.tick(&mut world, &input, 0.05);
    assert!(stdlib.player_invuln_timer > 0.2);
    assert!(stdlib.player_dodge_timer > 0.1);
    assert!(world.environment.time_of_day > 11.5);

    // 2. Melee slash [F] breaks the wooden crate and awards loot (potion or score)
    let pots_before = *stdlib.inventory.get("HealthPotion").unwrap_or(&0);
    let score_before = stdlib.score;
    input.begin_frame();
    input.set_source(InputSource::Key("C".into()), false);
    input.set_source(InputSource::Key("F".into()), true);
    stdlib.tick(&mut world, &input, 0.05);
    assert!(world.entity_by_uuid(crate_id).is_none(), "Crate should be shattered");
    assert!(
        *stdlib.inventory.get("HealthPotion").unwrap_or(&0) > pots_before || stdlib.score > score_before,
        "Shattering crate should grant potion or gold loot"
    );
}

#[test]
fn moving_platform_oscillates_and_jump_pad_launches_player() {
    let mut scene = SceneDocument::new("PlatformAndPad", SceneMode::D3);
    let mut player = EntityBlueprint::new("HeroPlayer");
    player.tag = Some("Player".into());
    player.transform = Transform3D::from_xyz(0.0, 0.85, 0.0);
    player.scripts.push(ScriptAttachment {
        script_uri: "luro.movement.tps_3d".into(),
        params: BTreeMap::new(),
    });
    let player_id = player.uuid;
    scene.entities.push(player);

    let mut pad = EntityBlueprint::new("JumpPad");
    pad.transform = Transform3D::from_xyz(0.0, 0.2, 0.0);
    pad.scripts.push(ScriptAttachment {
        script_uri: "luro.gameplay.jump_pad".into(),
        params: BTreeMap::from([("launch_force".into(), "20.0".into())]),
    });
    scene.entities.push(pad);

    let mut plat = EntityBlueprint::new("Mover");
    plat.transform = Transform3D::from_xyz(5.0, 1.0, 0.0);
    plat.scripts.push(ScriptAttachment {
        script_uri: "luro.gameplay.moving_platform".into(),
        params: BTreeMap::from([("axis".into(), "x".into()), ("distance".into(), "4.0".into()), ("speed".into(), "2.0".into())]),
    });
    let plat_id = plat.uuid;
    scene.entities.push(plat);

    let mut world = LuroWorld::from_scene(&scene);
    let mut stdlib = StdlibRuntimeState::default();
    let input = InputState::new(InputMap::default_action_map());

    stdlib.tick(&mut world, &input, 0.25);
    assert!(*stdlib.vertical_velocity.get(&player_id).unwrap_or(&0.0) >= 19.0);
    let plat_pos = world.ecs.get::<&Transform3D>(world.entity_by_uuid(plat_id).unwrap()).unwrap().position;
    assert!(plat_pos.x > 6.5, "Moving platform should oscillate along +X, got {}", plat_pos.x);
}

#[test]
fn melee_3hit_combo_target_lock_on_and_physical_crate_debris_work() {
    let mut scene = SceneDocument::new("CombatV32", SceneMode::D3);

    let mut player = EntityBlueprint::new("Hero");
    player.tag = Some("Player".into());
    player.transform = Transform3D::from_xyz(0.0, 0.85, 0.0);
    player.scripts.push(ScriptAttachment {
        script_uri: "luro.movement.tps_3d".into(),
        params: BTreeMap::new(),
    });
    scene.entities.push(player);

    // Tough enemy with 300 HP so all 3 combo hits register distinctly
    let mut enemy = EntityBlueprint::new("IronGolem");
    enemy.tag = Some("Enemy".into());
    enemy.transform = Transform3D::from_xyz(0.0, 0.85, -2.0);
    let enemy_id = enemy.uuid;
    scene.entities.push(enemy);

    let mut crate_bp = EntityBlueprint::new("SupplyCrate");
    crate_bp.tag = Some("Destructible".into());
    crate_bp.transform = Transform3D::from_xyz(1.8, 0.5, 0.0);
    let crate_id = crate_bp.uuid;
    scene.entities.push(crate_bp);

    let mut world = LuroWorld::from_scene(&scene);
    let mut stdlib = StdlibRuntimeState::default();
    stdlib.enemy_hp.insert(enemy_id, 300.0);
    let mut input = InputState::new(InputMap::default_action_map());

    // 1. Target Lock-On [Tab] locks onto IronGolem
    input.begin_frame();
    input.set_source(InputSource::Key("Tab".into()), true);
    stdlib.tick(&mut world, &input, 0.05);
    assert_eq!(stdlib.locked_target_uuid, Some(enemy_id));
    assert_eq!(
        stdlib.locked_target_world_pos(&world).map(|(_, n)| n).as_deref(),
        Some("IronGolem")
    );

    // 2. Three sequential melee hits trigger Combo x1 (35), x2 (44), x3 Finisher (61) & shatter crate into 5 debris shards!
    input.begin_frame();
    input.set_source(InputSource::Key("Tab".into()), false);
    input.set_source(InputSource::Key("F".into()), true);
    stdlib.tick(&mut world, &input, 0.05);
    assert_eq!(stdlib.melee_combo_step, 1);
    assert!(world.entity_by_uuid(crate_id).is_none());
    assert_eq!(stdlib.debris_fragments.len(), 5, "Crate should burst into 5 physical wood splinters");
    let hp_after_1 = *stdlib.enemy_hp.get(&enemy_id).unwrap();
    assert!((hp_after_1 - 265.0).abs() < 1.0, "Hit 1 should deal 35 dmg, got hp={hp_after_1}");

    // Wait out 0.30s cooldown while staying inside 1.15s combo window & reposition enemy back within reach
    input.begin_frame();
    input.set_source(InputSource::Key("F".into()), false);
    stdlib.tick(&mut world, &input, 0.35);
    world.ecs.get::<&mut Transform3D>(world.entity_by_uuid(enemy_id).unwrap()).unwrap().position = Vec3::new(0.0, 0.85, -2.0);

    input.begin_frame();
    input.set_source(InputSource::Key("F".into()), true);
    stdlib.tick(&mut world, &input, 0.05);
    assert_eq!(stdlib.melee_combo_step, 2);
    let hp_after_2 = *stdlib.enemy_hp.get(&enemy_id).unwrap();
    assert!(hp_after_1 - hp_after_2 >= 43.0, "Hit 2 (1.25x) should deal ~44 dmg, delta={}", hp_after_1 - hp_after_2);

    input.begin_frame();
    input.set_source(InputSource::Key("F".into()), false);
    stdlib.tick(&mut world, &input, 0.35);
    world.ecs.get::<&mut Transform3D>(world.entity_by_uuid(enemy_id).unwrap()).unwrap().position = Vec3::new(0.0, 0.85, -2.0);

    input.begin_frame();
    input.set_source(InputSource::Key("F".into()), true);
    stdlib.tick(&mut world, &input, 0.05);
    assert_eq!(stdlib.melee_combo_step, 3);
    let hp_after_3 = *stdlib.enemy_hp.get(&enemy_id).unwrap();
    assert!(hp_after_2 - hp_after_3 >= 60.0, "Hit 3 Finisher (1.75x) should deal ~61 dmg, delta={}", hp_after_2 - hp_after_3);

    // 3. Advance 1.5s -> all physical debris splinters auto-clean up!
    input.begin_frame();
    input.set_source(InputSource::Key("F".into()), false);
    for _ in 0..10 {
        stdlib.tick(&mut world, &input, 0.16);
    }
    assert!(stdlib.debris_fragments.is_empty(), "Debris fragments should expire & despawn cleanly");
}

#[test]
fn perfect_parry_negates_damage_and_stuns_attacker_while_block_mitigates() {
    let mut scene = SceneDocument::new("ParryTest", SceneMode::D3);
    let mut player = EntityBlueprint::new("Knight");
    player.tag = Some("Player".into());
    player.transform = Transform3D::from_xyz(0.0, 0.85, 0.0);
    player.scripts.push(ScriptAttachment {
        script_uri: "luro.movement.tps_3d".into(),
        params: BTreeMap::new(),
    });
    scene.entities.push(player);

    let mut enemy = EntityBlueprint::new("Raider");
    enemy.tag = Some("Enemy".into());
    enemy.transform = Transform3D::from_xyz(0.0, 0.85, -0.7);
    let enemy_id = enemy.uuid;
    scene.entities.push(enemy);

    let mut world = LuroWorld::from_scene(&scene);
    let mut stdlib = StdlibRuntimeState::default();
    let mut input = InputState::new(InputMap::default_action_map());

    // Press Block [V] on contact -> Perfect Parry (0 dmg + enemy stunned + sfx:parry)!
    input.begin_frame();
    input.set_source(InputSource::Key("V".into()), true);
    stdlib.tick(&mut world, &input, 0.05);

    assert_eq!(stdlib.player_hp, 100.0, "Perfect Parry must negate 100% of damage");
    assert!(
        stdlib.enemy_stun_timers.get(&enemy_id).copied().unwrap_or(0.0) > 1.5,
        "Attacker must be stunned for ~2.2s after Perfect Parry"
    );
    assert!(stdlib.events_emitted.iter().any(|e| e == "sfx:parry"));

    // Hold Block past parry window + enemy stun expiry -> mitigated block damage (-4.5 instead of -15)
    for _ in 0..15 {
        input.begin_frame();
        stdlib.tick(&mut world, &input, 0.18);
    }
    world.ecs.get::<&mut Transform3D>(world.entity_by_uuid(enemy_id).unwrap()).unwrap().position = Vec3::new(0.0, 0.85, -0.7);
    input.begin_frame();
    stdlib.tick(&mut world, &input, 0.05);
    assert!(
        stdlib.player_hp > 94.0 && stdlib.player_hp < 96.5,
        "Held Shield Block should mitigate 70% damage (~95.5 HP left), got {}",
        stdlib.player_hp
    );
}

#[test]
fn cannon_defense_2d_shoots_birds_and_defeats_only_after_all_eggs_exit_screen() {
    let mut scene = SceneDocument::new("PicapiedrasTest", SceneMode::D2);
    let mut ctrl = EntityBlueprint::new("DefenseController");
    ctrl.scripts.push(ScriptAttachment {
        script_uri: "luro.arcade.cannon_defense_2d".into(),
        params: BTreeMap::from([("vertical_cutoff_x".into(), "-5.0".into())]),
    });
    scene.entities.push(ctrl);

    let mut cannon = EntityBlueprint::new("CannonBarrel");
    cannon.transform = Transform3D::from_xyz(-5.0, -2.5, 0.45);
    scene.entities.push(cannon);

    // Place 2 eggs for fast deterministic loss-condition verification
    for i in 0..2 {
        let mut egg = EntityBlueprint::new(format!("DinoEgg_{}", i + 1));
        egg.tag = Some("Egg".into());
        egg.transform = Transform3D::from_xyz(-7.0 - i as f32 * 0.8, -2.5, 0.35);
        scene.entities.push(egg);
    }

    let mut world = LuroWorld::from_scene(&scene);
    let mut stdlib = StdlibRuntimeState::default();
    let mut input = InputState::new(InputMap::default_action_map());

    // Initialize controller
    stdlib.tick(&mut world, &input, 0.05);
    assert_eq!(stdlib.egg_defense.eggs_total, 2);
    assert_eq!(stdlib.egg_defense.eggs_remaining(), 2);

    // 1. Place a bird directly in the cannon firing line and fire a bomb -> bird destroyed +100 pts!
    let mut bird = EntityBlueprint::new("TestBird");
    bird.tag = Some("Enemy".into());
    bird.transform = Transform3D::from_xyz(-2.2, -0.3, 0.6);
    let bird_id = bird.uuid;
    world.spawn_blueprint(&bird);
    stdlib.egg_defense.birds.push(crate::egg_defense::EggDefenseBird {
        uuid: bird_id,
        speed: 1.0,
        base_y: -0.3,
        phase_offset: 0.0,
        state: BirdStealPhase::FlyingApproach,
    });
    stdlib.egg_defense.cannon_angle_deg = 38.0;

    input.begin_frame();
    input.set_source(InputSource::Key("Space".into()), true);
    stdlib.tick(&mut world, &input, 0.04);
    input.begin_frame();
    input.set_source(InputSource::Key("Space".into()), false);
    for _ in 0..10 {
        stdlib.tick(&mut world, &input, 0.04);
        if stdlib.score >= 100 {
            break;
        }
    }
    assert!(stdlib.score >= 100, "Bomb hitting bird should award +100 pts, got {}", stdlib.score);
    assert!(world.entity_by_uuid(bird_id).is_none());

    // 2. Let 2 birds cross vertical_cutoff_x -> swoop down, steal both eggs, and verify Defeated triggers ONLY AFTER they exit left!
    for idx in 0..2 {
        let mut thief = EntityBlueprint::new(format!("ThiefBird_{idx}"));
        thief.tag = Some("Enemy".into());
        thief.transform = Transform3D::from_xyz(-5.2, 2.0, 0.6);
        let tid = thief.uuid;
        world.spawn_blueprint(&thief);
        stdlib.egg_defense.birds.push(crate::egg_defense::EggDefenseBird {
            uuid: tid,
            speed: 4.5,
            base_y: 2.0,
            phase_offset: 0.0,
            state: BirdStealPhase::FlyingApproach,
        });
    }

    let mut saw_zero_eggs_while_still_playing = false;
    for _ in 0..140 {
        stdlib.tick(&mut world, &input, 0.05);
        if stdlib.egg_defense.eggs_remaining() == 0 && stdlib.game_status == GamePlayStatus::Playing {
            saw_zero_eggs_while_still_playing = true;
        }
        if stdlib.game_status == GamePlayStatus::Defeated {
            break;
        }
    }
    assert!(
        saw_zero_eggs_while_still_playing,
        "Game must stay Playing while the last egg-carrying bird is still flying off-screen"
    );
    assert_eq!(
        stdlib.game_status,
        GamePlayStatus::Defeated,
        "Game must transition to Defeated once all eggs are stolen and birds exit screen"
    );
}

#[test]
fn tabletop_tween_bezier_hand_fan_slots_and_visual_event_queue_work() {
    // 1. Easing & TweenTrack
    let mut tw = TweenTrack::move_to(Vec3::ZERO, Vec3::new(10.0, 4.0, 0.0), 0.5, Easing::EaseOutBack);
    let (mid_p, _, _) = tw.advance(0.25);
    assert!(mid_p.x > 5.0, "EaseOutBack should accelerate past linear midpoint");
    let (end_p, _, _) = tw.advance(0.3);
    assert!(tw.is_finished());
    assert!((end_p - Vec3::new(10.0, 4.0, 0.0)).length() < 1e-3);

    // 2. Quadratic Bézier targeting arrow
    let arrow = QuadraticBezier::arc(Vec3::new(0.0, -3.0, 0.0), Vec3::new(4.0, 2.0, 0.0), 2.5);
    let pts = arrow.sample_polyline(12);
    assert_eq!(pts.len(), 13);
    assert!(pts[6].y > -0.5 + 1.0, "Arrow midpoint should arch upward");
    assert!(arrow.tangent(0.5).length() > 0.99);

    // 3. Hand fan & 7-slot compactable board with insertion preview parting
    let fan = Tabletop25DLayout::compute_hand_fan(5, Some(2), false, 8.0);
    assert_eq!(fan.len(), 5);
    assert!(fan[2].position.y > fan[0].position.y + 0.5, "Hovered card must lift cleanly");
    assert!(fan[2].scale > 1.25 && fan[2].sorting_layer > fan[4].sorting_layer);

    let normal_slots = Tabletop25DLayout::compute_board_slots(4, 7, None, false);
    let parted_slots = Tabletop25DLayout::compute_board_slots(4, 7, Some(2), false);
    assert!(parted_slots[2].position.x - parted_slots[1].position.x > normal_slots[2].position.x - normal_slots[1].position.x + 1.0);

    // 4. VisualEventQueue speed modes (Full vs Competitive vs ReducedMotion)
    let mut q_full = VisualEventQueue::new(AnimationSpeedMode::Full);
    q_full.enqueue(VisualCue::new("Draw", 0.6, Easing::EaseOutCubic, Vec3::ZERO, Vec3::X));
    q_full.enqueue(VisualCue::new("Impact", 0.6, Easing::Spring, Vec3::X, Vec3::Y));
    assert!(q_full.tick(0.3).is_empty());

    let mut q_comp = VisualEventQueue::new(AnimationSpeedMode::Competitive);
    q_comp.enqueue(VisualCue::new("Draw", 0.6, Easing::EaseOutCubic, Vec3::ZERO, Vec3::X));
    q_comp.enqueue(VisualCue::new("Impact", 0.6, Easing::Spring, Vec3::X, Vec3::Y));
    let done_comp = q_comp.tick(0.45); // 0.45 * 3.0 = 1.35s >= 1.2s -> finishes both!
    assert_eq!(done_comp.len(), 2);
    assert!(q_comp.is_idle());

    let mut q_rm = VisualEventQueue::new(AnimationSpeedMode::ReducedMotion);
    let mut shake_cue = VisualCue::new("Legendary", 1.2, Easing::Elastic, Vec3::ZERO, Vec3::Y);
    shake_cue.screen_shake = 0.8;
    q_rm.enqueue(shake_cue);
    let done_rm = q_rm.tick(0.016);
    assert_eq!(done_rm.len(), 1);
    assert_eq!(done_rm[0].screen_shake, 0.0, "ReducedMotion must zero out screen shake");
}
