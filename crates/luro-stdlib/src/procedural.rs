//! Deterministic procedural level generators & playable game templates (0 AI tokens!).

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameTemplateKind {
    Adventure3D,
    FpsNeonArena3D,
    Platformer2D,
    TopDownDungeon2D,
}

impl GameTemplateKind {
    pub fn all() -> &'static [GameTemplateKind] {
        &[
            GameTemplateKind::Adventure3D,
            GameTemplateKind::FpsNeonArena3D,
            GameTemplateKind::Platformer2D,
            GameTemplateKind::TopDownDungeon2D,
        ]
    }

    pub fn from_cli_name(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "adventure3d" | "rpg3d" | "3d" => Some(Self::Adventure3D),
            "fps" | "shooter" | "arena3d" => Some(Self::FpsNeonArena3D),
            "platformer2d" | "platformer" | "2d" => Some(Self::Platformer2D),
            "topdown2d" | "dungeon2d" | "topdown" => Some(Self::TopDownDungeon2D),
            _ => None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            GameTemplateKind::Adventure3D => "Aventura RPG 3D",
            GameTemplateKind::FpsNeonArena3D => "Arena Shooter Neon 3D",
            GameTemplateKind::Platformer2D => "Plataformas 2D",
            GameTemplateKind::TopDownDungeon2D => "Dungeon Top-Down 2D",
        }
    }
}

pub fn generate_template(kind: GameTemplateKind, title: &str, seed: u32) -> SceneDocument {
    let mut scene = match kind {
        GameTemplateKind::Adventure3D => generate_3d_adventure_scene(title, seed),
        GameTemplateKind::FpsNeonArena3D => generate_fps_arena_scene(title, seed),
        GameTemplateKind::Platformer2D => generate_2d_scene(title, true),
        GameTemplateKind::TopDownDungeon2D => generate_topdown_dungeon_scene(title),
    };
    if scene.ui_canvas.widgets.is_empty() {
        scene.ui_canvas = luro_core::UiCanvas::default_hud();
    }
    scene
}

/// Resolves a portal target URI (`template://fps`, `template://adventure3d`, or a `.lscene` path)
/// into a playable `SceneDocument`.
pub fn resolve_scene_target(target: &str) -> Result<SceneDocument, String> {
    if target == "template://citadel" {
        return Ok(generate_boss_citadel_scene("Citadel of the Titan", "template://adventure3d"));
    }
    if let Some(tpl_name) = target.strip_prefix("template://") {
        let kind = GameTemplateKind::from_cli_name(tpl_name)
            .ok_or_else(|| format!("Unknown template target '{target}'"))?;
        Ok(generate_template(kind, kind.label(), 42))
    } else {
        SceneDocument::load_from_file(target).map_err(|e| format!("Failed to load '{target}': {e}"))
    }
}

/// Generates Level 2 Boss Citadel: Night atmosphere, multi-phase Behavior Tree Titan Boss,
/// GPU campfire emitters, Checkpoint Shrine, crystals, and return portal (0 AI tokens!).
pub fn generate_boss_citadel_scene(title: &str, return_portal_target: &str) -> SceneDocument {
    let mut scene = SceneDocument::new(title, SceneMode::D3);
    scene.ambient_color = [0.08, 0.09, 0.20, 1.0];
    scene.ui_canvas = luro_core::UiCanvas::default_hud();
    scene.cinematic_track = Some(luro_core::CinematicTrack::preset_boss_reveal());

    let mut moon = EntityBlueprint::new("CitadelMoonLight");
    moon.transform = Transform3D::from_xyz(-10.0, 22.0, 14.0);
    moon.light = Some(LightComponent {
        kind: LightKind::Directional,
        color: [0.64, 0.72, 1.0],
        intensity: 1.55,
        shadows: true,
    });
    scene.entities.push(moon);

    let mut floor = EntityBlueprint::new("CitadelTerrain");
    floor.transform.scale = Vec3::new(48.0, 1.0, 48.0);
    floor.mesh = Some(MeshComponent {
        mesh_uri: "procedural://terrain".into(),
        material_uri: Some("tex://stone".into()),
        base_color: [0.32, 0.34, 0.42, 1.0],
        metallic: 0.12,
        roughness: 0.82,
        cast_shadows: false,
    });
    floor.rigid_body = Some(RigidBodyKind::Static);
    floor.collider = Some(ColliderShape::Box {
        half_extents: [24.0, 0.1, 24.0],
    });
    scene.entities.push(floor);

    let mut hero = EntityBlueprint::new("HeroPlayer");
    hero.tag = Some("Player".into());
    hero.transform = Transform3D::from_xyz(0.0, 0.85, 8.5);
    hero.mesh = Some(MeshComponent {
        mesh_uri: "builtin://hero".into(),
        material_uri: None,
        base_color: [1.0, 1.0, 1.0, 1.0],
        metallic: 0.3,
        roughness: 0.35,
        cast_shadows: true,
    });
    hero.rigid_body = Some(RigidBodyKind::Kinematic);
    hero.collider = Some(ColliderShape::Capsule {
        half_height: 0.55,
        radius: 0.38,
    });
    hero.scripts.push(ScriptAttachment {
        script_uri: "luro.movement.tps_3d".into(),
        params: BTreeMap::from([
            ("walk_speed".into(), "10.0".into()),
            ("jump_force".into(), "11.5".into()),
        ]),
    });
    scene.entities.push(hero);

    // Multi-Phase Behavior Tree Titan Boss in center of Citadel
    let mut boss = EntityBlueprint::new("CitadelTitanBoss");
    boss.tag = Some("Enemy".into());
    boss.transform = Transform3D::from_xyz(0.0, 1.65, -2.5);
    boss.transform.scale = Vec3::splat(1.85);
    boss.mesh = Some(MeshComponent {
        mesh_uri: "builtin://sentinel".into(),
        material_uri: Some("tex://metal".into()),
        base_color: [1.0, 0.28, 0.20, 1.0],
        metallic: 0.82,
        roughness: 0.22,
        cast_shadows: true,
    });
    boss.particle_emitter = Some(ParticleEmitterComponent::sparks());
    boss.scripts.push(ScriptAttachment {
        script_uri: "luro.ai.boss_guardian".into(),
        params: BTreeMap::from([("max_hp".into(), "180".into())]),
    });
    scene.entities.push(boss);

    // Twin Flaming Braziers with GPU Fire Particle Emitters + Point Lights
    for (idx, x) in [-5.5_f32, 5.5_f32].iter().enumerate() {
        let mut brazier = EntityBlueprint::new(format!("FireBrazier_{}", idx + 1));
        brazier.transform = Transform3D::from_xyz(*x, 0.35, 3.0);
        brazier.transform.scale = Vec3::splat(0.6);
        brazier.mesh = Some(MeshComponent::primitive("builtin://rock", [0.35, 0.32, 0.30, 1.0]));
        brazier.light = Some(LightComponent {
            kind: LightKind::Point,
            color: [1.0, 0.54, 0.16],
            intensity: 3.8,
            shadows: false,
        });
        brazier.particle_emitter = Some(ParticleEmitterComponent::fire());
        scene.entities.push(brazier);
    }

    // Checkpoint Shrine near entrance
    let mut cp = EntityBlueprint::new("CitadelCheckpoint");
    cp.transform = Transform3D::from_xyz(-3.2, 0.4, 6.2);
    cp.mesh = Some(MeshComponent::primitive("builtin://crystal", [0.22, 0.88, 1.0, 1.0]));
    cp.light = Some(LightComponent {
        kind: LightKind::Point,
        color: [0.22, 0.88, 1.0],
        intensity: 2.6,
        shadows: false,
    });
    cp.particle_emitter = Some(ParticleEmitterComponent::magic());
    cp.scripts.push(ScriptAttachment {
        script_uri: "luro.gameplay.checkpoint".into(),
        params: BTreeMap::new(),
    });
    scene.entities.push(cp);

    // Return Portal back to Level 1 Valley
    let mut portal = EntityBlueprint::new("ValleyReturnPortal");
    portal.transform = Transform3D::from_xyz(0.0, 0.0, -10.5);
    portal.transform.scale = Vec3::splat(1.25);
    portal.mesh = Some(MeshComponent::primitive("builtin://ruin_arch", [0.85, 0.90, 1.0, 1.0]));
    portal.particle_emitter = Some(ParticleEmitterComponent::magic());
    portal.scripts.push(ScriptAttachment {
        script_uri: "luro.gameplay.portal".into(),
        params: BTreeMap::from([
            ("target_scene".into(), return_portal_target.to_string()),
            ("label".into(), "Nivel 1: Valle de Luro".into()),
        ]),
    });
    scene.entities.push(portal);

    // Corner Watchtowers with static colliders for cover during Boss Radial Nova
    for (idx, (tx, tz)) in [(-9.0, -4.0), (9.0, -4.0), (-9.0, 4.0), (9.0, 4.0)]
        .iter()
        .enumerate()
    {
        let mut tower = EntityBlueprint::new(format!("CitadelPillar_{}", idx + 1));
        tower.transform = Transform3D::from_xyz(*tx, 0.0, *tz);
        tower.mesh = Some(MeshComponent::primitive("builtin://tower", [0.82, 0.85, 0.95, 1.0]));
        tower.rigid_body = Some(RigidBodyKind::Static);
        tower.collider = Some(ColliderShape::Box {
            half_extents: [1.3, 2.5, 1.3],
        });
        scene.entities.push(tower);
    }

    scene
}

/// Generates a playable 3D Neon Sci-Fi FPS Arena with cover pillars, 16-light ready neon beacons,
/// A* patrolling sentinels, energy cores, and an FPS HUD with crosshair + ammo + HP (0 AI tokens!).
pub fn generate_fps_arena_scene(title: &str, seed: u32) -> SceneDocument {
    let mut scene = SceneDocument::new(title, SceneMode::D3);
    scene.ambient_color = [0.09, 0.08, 0.24, 1.0];
    let _ = seed;

    let mut moon = EntityBlueprint::new("NeonMoonLight");
    moon.transform = Transform3D::from_xyz(-12.0, 22.0, 10.0);
    moon.light = Some(LightComponent {
        kind: LightKind::Directional,
        color: [0.58, 0.68, 1.0],
        intensity: 1.5,
        shadows: true,
    });
    scene.entities.push(moon);

    let mut floor = EntityBlueprint::new("ArenaFloor");
    floor.transform.scale = Vec3::new(40.0, 1.0, 40.0);
    floor.mesh = Some(MeshComponent {
        mesh_uri: "builtin://plane".into(),
        material_uri: Some("tex://metal".into()),
        base_color: [0.16, 0.20, 0.28, 1.0],
        metallic: 0.45,
        roughness: 0.35,
        cast_shadows: false,
    });
    floor.rigid_body = Some(RigidBodyKind::Static);
    floor.collider = Some(ColliderShape::Box {
        half_extents: [20.0, 0.1, 20.0],
    });
    scene.entities.push(floor);

    let mut player = EntityBlueprint::new("HeroPlayer");
    player.tag = Some("Player".into());
    player.transform = Transform3D::from_xyz(0.0, 0.85, 8.0);
    player.mesh = Some(MeshComponent {
        mesh_uri: "builtin://hero".into(),
        material_uri: Some("tex://metal".into()),
        base_color: [0.35, 0.90, 1.0, 1.0],
        metallic: 0.6,
        roughness: 0.25,
        cast_shadows: true,
    });
    player.rigid_body = Some(RigidBodyKind::Kinematic);
    player.collider = Some(ColliderShape::Capsule {
        half_height: 0.55,
        radius: 0.38,
    });
    player.scripts.push(ScriptAttachment {
        script_uri: "luro.movement.fps_3d".into(),
        params: BTreeMap::from([
            ("walk_speed".into(), "11.0".into()),
            ("jump_force".into(), "12.0".into()),
        ]),
    });
    scene.entities.push(player);

    // 4 tactical cover pillars with static colliders + neon point lights
    let pillars = [
        (-5.5_f32, -3.5_f32, [0.18, 0.88, 1.0]),
        (5.5, -3.5, [0.95, 0.24, 0.85]),
        (-5.5, 4.5, [0.95, 0.24, 0.85]),
        (5.5, 4.5, [0.18, 0.88, 1.0]),
    ];
    for (i, &(x, z, col)) in pillars.iter().enumerate() {
        let mut pillar = EntityBlueprint::new(format!("CoverPillar_{}", i + 1));
        pillar.transform = Transform3D::from_xyz(x, 1.5, z);
        pillar.transform.scale = Vec3::new(1.8, 3.0, 1.8);
        pillar.mesh = Some(MeshComponent {
            mesh_uri: "builtin://cube".into(),
            material_uri: Some("tex://metal".into()),
            base_color: [0.22, 0.26, 0.36, 1.0],
            metallic: 0.55,
            roughness: 0.3,
            cast_shadows: true,
        });
        pillar.rigid_body = Some(RigidBodyKind::Static);
        pillar.collider = Some(ColliderShape::Box {
            half_extents: [0.9, 1.5, 0.9],
        });
        scene.entities.push(pillar);

        let mut pl = EntityBlueprint::new(format!("NeonBeacon_{}", i + 1));
        pl.transform = Transform3D::from_xyz(x, 3.4, z);
        pl.transform.scale = Vec3::splat(0.32);
        pl.light = Some(LightComponent {
            kind: LightKind::Point,
            color: col,
            intensity: 3.4,
            shadows: false,
        });
        pl.mesh = Some(MeshComponent {
            mesh_uri: "builtin://sphere".into(),
            material_uri: None,
            base_color: [col[0], col[1], col[2], 1.0],
            metallic: 0.9,
            roughness: 0.15,
            cast_shadows: false,
        });
        scene.entities.push(pl);
    }

    // Arena central arch & flank towers
    let mut arch = EntityBlueprint::new("CyberGate");
    arch.transform = Transform3D::from_xyz(0.0, 0.0, -9.0);
    arch.transform.scale = Vec3::splat(1.3);
    arch.mesh = Some(MeshComponent::primitive("builtin://ruin_arch", [0.42, 0.82, 1.0, 1.0]));
    arch.rigid_body = Some(RigidBodyKind::Static);
    arch.collider = Some(ColliderShape::Box {
        half_extents: [1.5, 2.2, 0.7],
    });
    scene.entities.push(arch);

    for (idx, x) in [-11.0_f32, 11.0].into_iter().enumerate() {
        let mut tower = EntityBlueprint::new(format!("NeonTower_{}", idx + 1));
        tower.transform = Transform3D::from_xyz(x, 0.0, -8.5);
        tower.mesh = Some(MeshComponent::primitive("builtin://tower", [0.32, 0.65, 0.98, 1.0]));
        tower.rigid_body = Some(RigidBodyKind::Static);
        tower.collider = Some(ColliderShape::Box {
            half_extents: [1.3, 2.5, 1.3],
        });
        scene.entities.push(tower);
    }

    // 4 A* patrolling sentinels
    for (i, &(x, z)) in [(-8.0_f32, -1.0_f32), (8.0, -1.0), (-3.0, -7.0), (3.0, -7.0)].iter().enumerate() {
        let mut enemy = EntityBlueprint::new(format!("CyberSentinel_{}", i + 1));
        enemy.tag = Some("Enemy".into());
        enemy.transform = Transform3D::from_xyz(x, 1.25, z);
        enemy.mesh = Some(MeshComponent {
            mesh_uri: "builtin://sentinel".into(),
            material_uri: None,
            base_color: [1.0, 0.35, 0.45, 1.0],
            metallic: 0.75,
            roughness: 0.22,
            cast_shadows: true,
        });
        enemy.scripts.push(ScriptAttachment {
            script_uri: "luro.ai.patrol_enemy".into(),
            params: BTreeMap::from([
                ("patrol_speed".into(), "2.8".into()),
                ("patrol_radius".into(), "3.5".into()),
                ("aggro_range".into(), "9.5".into()),
            ]),
        });
        scene.entities.push(enemy);
    }

    // 6 Glowing energy cores
    for i in 0..6 {
        let angle = (i as f32 / 6.0) * std::f32::consts::TAU;
        let mut core = EntityBlueprint::new(format!("PlasmaCore_{}", i + 1));
        core.tag = Some("Collectible".into());
        core.transform = Transform3D::from_xyz(angle.cos() * 3.8, 0.5, angle.sin() * 3.8);
        core.transform.scale = Vec3::splat(0.75);
        core.mesh = Some(MeshComponent {
            mesh_uri: "builtin://crystal".into(),
            material_uri: None,
            base_color: [0.20, 0.96, 1.0, 1.0],
            metallic: 0.85,
            roughness: 0.14,
            cast_shadows: true,
        });
        core.scripts.push(ScriptAttachment {
            script_uri: "luro.gameplay.collectible".into(),
            params: BTreeMap::from([("points".into(), "50".into())]),
        });
        scene.entities.push(core);
    }

    // Custom FPS HUD with crosshair + shield bar + ammo counter
    let mut hud = UiCanvas::default_hud();
    let mut crosshair = UiWidget::new(
        "Crosshair",
        UiAnchor::Center,
        [0.0, 0.0],
        [24.0, 24.0],
        UiWidgetKind::Label {
            text: "+".into(),
            font_size: 22.0,
        },
    );
    crosshair.bg_color = [0.0, 0.0, 0.0, 0.0];
    crosshair.text_color = [0.20, 0.96, 1.0, 0.92];
    hud.widgets.push(crosshair);

    let ammo = UiWidget::new(
        "AmmoCounter",
        UiAnchor::BottomCenter,
        [0.0, -24.0],
        [170.0, 34.0],
        UiWidgetKind::Label {
            text: "⚡ PLASMA 30/30".into(),
            font_size: 16.0,
        },
    );
    hud.widgets.push(ammo);
    scene.ui_canvas = hud;

    scene
}

/// Generates a playable 2D Top-Down Dungeon RPG with chamber walls, collectibles, and enemies (0 AI tokens!).
pub fn generate_topdown_dungeon_scene(title: &str) -> SceneDocument {
    let mut scene = generate_2d_scene(title, false);
    scene.ambient_color = [0.10, 0.09, 0.16, 1.0];

    // Dungeon boundary walls
    for (name, pos, scale) in [
        ("WallNorth", Vec3::new(0.0, 4.2, 0.0), Vec3::new(14.0, 0.7, 1.0)),
        ("WallSouth", Vec3::new(0.0, -4.2, 0.0), Vec3::new(14.0, 0.7, 1.0)),
        ("WallWest", Vec3::new(-7.0, 0.0, 0.0), Vec3::new(0.7, 9.0, 1.0)),
        ("WallEast", Vec3::new(7.0, 0.0, 0.0), Vec3::new(0.7, 9.0, 1.0)),
    ] {
        let mut wall = EntityBlueprint::new(name);
        wall.transform = Transform3D::from_xyz(pos.x, pos.y, pos.z);
        wall.transform.scale = scale;
        wall.sprite = Some(SpriteComponent {
            texture_path: String::new(),
            color: [0.28, 0.30, 0.38, 1.0],
            sorting_layer: 0,
            ..SpriteComponent::default()
        });
        wall.rigid_body = Some(RigidBodyKind::Static);
        wall.collider = Some(ColliderShape::Box {
            half_extents: [scale.x * 0.5, scale.y * 0.5, 0.5],
        });
        scene.entities.push(wall);
    }

    // Dungeon patrolling slimes/sentinels
    for i in 0..2 {
        let mut enemy = EntityBlueprint::new(format!("DungeonGuard_{}", i + 1));
        enemy.tag = Some("Enemy".into());
        enemy.transform = Transform3D::from_xyz(if i == 0 { -3.5 } else { 3.5 }, -1.8, 0.15);
        enemy.transform.scale = Vec3::splat(0.7);
        enemy.sprite = Some(SpriteComponent {
            texture_path: String::new(),
            color: [0.92, 0.26, 0.32, 1.0],
            sorting_layer: 2,
            ..SpriteComponent::default()
        });
        enemy.scripts.push(ScriptAttachment {
            script_uri: "luro.ai.patrol_enemy".into(),
            params: BTreeMap::from([
                ("patrol_speed".into(), "2.0".into()),
                ("patrol_radius".into(), "2.5".into()),
            ]),
        });
        scene.entities.push(enemy);
    }

    scene
}

/// Generates a rich stylized 3D adventure world with procedural terrain, armored hero,
/// pine forest, ancient ruin arch, village cottage, watchtower, glowing crystals, treasure chest,
/// rocks, and floating guardian sentinels (0 AI tokens!).
pub fn generate_3d_adventure_scene(title: &str, seed: u32) -> SceneDocument {
    let mut scene = SceneDocument::new(title, SceneMode::D3);
    scene.ambient_color = [0.22, 0.25, 0.28, 1.0];
    let mut rng = seed.max(1);
    let mut next_f32 = || -> f32 {
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        ((rng >> 8) as f32) / ((1u32 << 24) as f32)
    };

    // Sun light
    let mut sun = EntityBlueprint::new("SunLight");
    sun.transform = Transform3D::from_xyz(14.0, 24.0, 12.0);
    sun.light = Some(LightComponent {
        kind: LightKind::Directional,
        color: [1.0, 0.96, 0.88],
        intensity: 2.2,
        shadows: true,
    });
    scene.entities.push(sun);

    // Scenic Procedural Terrain (1:1 world height scale for live terrain sculpting & height sampling)
    let mut terrain = EntityBlueprint::new("ValleyTerrain");
    terrain.transform.scale = Vec3::new(48.0, 1.0, 48.0);
    terrain.mesh = Some(MeshComponent {
        mesh_uri: "procedural://terrain".into(),
        material_uri: Some("tex://grass".into()),
        base_color: [0.56, 0.78, 0.52, 1.0],
        metallic: 0.02,
        roughness: 0.90,
        cast_shadows: false,
    });
    terrain.rigid_body = Some(RigidBodyKind::Static);
    terrain.collider = Some(ColliderShape::Box {
        half_extents: [24.0, 0.1, 24.0],
    });
    scene.entities.push(terrain);

    // Stylized Animated Reflective Water Lagoon
    let mut water = EntityBlueprint::new("CrystalLagoon");
    water.transform = Transform3D::from_xyz(5.5, 0.08, 4.5);
    water.transform.scale = Vec3::new(7.5, 1.0, 6.5);
    water.mesh = Some(MeshComponent {
        mesh_uri: "builtin://water".into(),
        material_uri: None,
        base_color: [0.20, 0.72, 0.88, 0.86],
        metallic: 0.2,
        roughness: 0.1,
        cast_shadows: false,
    });
    scene.entities.push(water);

    // Armored Hero Player
    let mut player = EntityBlueprint::new("HeroPlayer");
    player.tag = Some("Player".into());
    player.transform = Transform3D::from_xyz(0.0, 0.85, 2.0);
    player.mesh = Some(MeshComponent {
        mesh_uri: "builtin://hero".into(),
        material_uri: None,
        base_color: [1.0, 1.0, 1.0, 1.0],
        metallic: 0.28,
        roughness: 0.36,
        cast_shadows: true,
    });
    player.rigid_body = Some(RigidBodyKind::Kinematic);
    player.collider = Some(ColliderShape::Capsule {
        half_height: 0.55,
        radius: 0.38,
    });
    player.scripts.push(ScriptAttachment {
        script_uri: "luro.movement.tps_3d".into(),
        params: BTreeMap::from([
            ("walk_speed".into(), "9.5".into()),
            ("jump_force".into(), "11.5".into()),
        ]),
    });
    scene.entities.push(player);

    // Ancient Temple Ruin Arch ahead of Player (with Magic GPU Particles + Level Warp Portal!)
    let mut arch = EntityBlueprint::new("TemplePortal");
    arch.transform = Transform3D::from_xyz(0.0, 0.0, -6.5);
    arch.transform.scale = Vec3::splat(1.25);
    arch.mesh = Some(MeshComponent::primitive("builtin://ruin_arch", [1.0, 1.0, 1.0, 1.0]));
    arch.particle_emitter = Some(ParticleEmitterComponent::magic());
    arch.scripts.push(ScriptAttachment {
        script_uri: "luro.gameplay.portal".into(),
        params: BTreeMap::from([
            ("target_scene".into(), "template://fps".into()),
            ("label".into(), "Arena Neon 3D".into()),
        ]),
    });
    scene.entities.push(arch);

    // Friendly Village Elder NPC with Quest Dialogue ([E] to talk + free Health Potion)
    let mut elder = EntityBlueprint::new("VillageElder");
    elder.tag = Some("Npc".into());
    elder.transform = Transform3D::from_xyz(-4.2, 0.75, -1.2);
    elder.transform.scale = Vec3::splat(0.92);
    elder.mesh = Some(MeshComponent::primitive("builtin://hero", [0.85, 0.92, 1.0, 1.0]));
    elder.scripts.push(ScriptAttachment {
        script_uri: "luro.npc.dialogue".into(),
        params: BTreeMap::from([(
            "dialogue".into(),
            "Saludos aventurero! Reúne los Cristales y vence a los Guardianes. Te doy +1 Poción de Vida [Q]!".into(),
        )]),
    });
    scene.entities.push(elder);

    // Village Cottage & Watchtower (with static physics colliders for Rapier & NavGrid)
    let mut cottage = EntityBlueprint::new("VillageCottage");
    cottage.transform = Transform3D::from_xyz(-7.5, 0.0, -3.5);
    cottage.transform.rotation = Quat::from_rotation_y(0.55);
    cottage.mesh = Some(MeshComponent::primitive("builtin://house", [1.0, 1.0, 1.0, 1.0]));
    cottage.rigid_body = Some(RigidBodyKind::Static);
    cottage.collider = Some(ColliderShape::Box {
        half_extents: [1.6, 1.5, 1.6],
    });
    scene.entities.push(cottage);

    let mut tower = EntityBlueprint::new("WatchTower");
    tower.transform = Transform3D::from_xyz(8.0, 0.0, -5.0);
    tower.mesh = Some(MeshComponent::primitive("builtin://tower", [1.0, 1.0, 1.0, 1.0]));
    tower.rigid_body = Some(RigidBodyKind::Static);
    tower.collider = Some(ColliderShape::Box {
        half_extents: [1.3, 2.5, 1.3],
    });
    scene.entities.push(tower);

    // Treasure Chest & Supply Crates
    let mut chest = EntityBlueprint::new("TreasureChest");
    chest.tag = Some("Collectible".into());
    chest.transform = Transform3D::from_xyz(0.0, 0.0, -8.5);
    chest.mesh = Some(MeshComponent::primitive("builtin://chest", [1.0, 1.0, 1.0, 1.0]));
    chest.scripts.push(ScriptAttachment {
        script_uri: "luro.gameplay.collectible".into(),
        params: BTreeMap::from([("points".into(), "100".into())]),
    });
    scene.entities.push(chest);

    for i in 0..2 {
        let mut crate_bp = EntityBlueprint::new(format!("SupplyCrate_{}", i + 1));
        crate_bp.transform = Transform3D::from_xyz(-4.8 + i as f32 * 1.2, 0.5, -1.8);
        crate_bp.mesh = Some(MeshComponent::primitive("builtin://crate_wood", [1.0, 1.0, 1.0, 1.0]));
        crate_bp.rigid_body = Some(RigidBodyKind::Dynamic);
        crate_bp.collider = Some(ColliderShape::Box {
            half_extents: [0.5, 0.5, 0.5],
        });
        scene.entities.push(crate_bp);
    }

    // Stylized Pine Forest Ring
    for i in 0..10 {
        let angle = (i as f32 / 10.0) * std::f32::consts::TAU + next_f32() * 0.25;
        let dist = 10.5 + next_f32() * 5.0;
        let s = 0.85 + next_f32() * 0.65;
        let mut tree = EntityBlueprint::new(format!("PineTree_{}", i + 1));
        tree.transform = Transform3D::from_xyz(angle.cos() * dist, 0.0, angle.sin() * dist);
        tree.transform.scale = Vec3::splat(s);
        tree.mesh = Some(MeshComponent::primitive("builtin://pine_tree", [1.0, 1.0, 1.0, 1.0]));
        tree.rigid_body = Some(RigidBodyKind::Static);
        tree.collider = Some(ColliderShape::Capsule {
            half_height: 1.2 * s,
            radius: 0.42 * s,
        });
        scene.entities.push(tree);
    }

    // Granite Boulders
    for i in 0..5 {
        let angle = (i as f32 / 5.0) * std::f32::consts::TAU + 0.4;
        let dist = 7.0 + next_f32() * 4.0;
        let s = 0.75 + next_f32() * 0.6;
        let mut rock = EntityBlueprint::new(format!("Boulder_{}", i + 1));
        rock.transform = Transform3D::from_xyz(angle.cos() * dist, 0.0, angle.sin() * dist);
        rock.transform.scale = Vec3::splat(s);
        rock.mesh = Some(MeshComponent::primitive("builtin://rock", [1.0, 1.0, 1.0, 1.0]));
        rock.rigid_body = Some(RigidBodyKind::Static);
        rock.collider = Some(ColliderShape::Sphere { radius: 0.75 * s });
        scene.entities.push(rock);
    }

    // Glowing Energy Crystal Collectibles
    for i in 0..5 {
        let angle = (i as f32 / 5.0) * std::f32::consts::TAU + 0.5;
        let dist = 3.8 + next_f32() * 2.8;
        let mut crystal = EntityBlueprint::new(format!("EnergyCrystal_{}", i + 1));
        crystal.tag = Some("Collectible".into());
        crystal.transform = Transform3D::from_xyz(angle.cos() * dist, 0.45, angle.sin() * dist);
        crystal.transform.scale = Vec3::splat(0.75);
        crystal.mesh = Some(MeshComponent {
            mesh_uri: "builtin://crystal".into(),
            material_uri: None,
            base_color: [1.0, 1.0, 1.0, 1.0],
            metallic: 0.85,
            roughness: 0.16,
            cast_shadows: true,
        });
        crystal.scripts.push(ScriptAttachment {
            script_uri: "luro.gameplay.collectible".into(),
            params: BTreeMap::from([("points".into(), "25".into())]),
        });
        scene.entities.push(crystal);
    }

    // Armored Floating Guardian Sentinels
    for i in 0..2 {
        let mut enemy = EntityBlueprint::new(format!("GuardianSentinel_{}", i + 1));
        enemy.tag = Some("Enemy".into());
        let x = if i == 0 { -3.5 } else { 4.2 };
        let z = if i == 0 { -3.5 } else { -2.2 };
        enemy.transform = Transform3D::from_xyz(x, 1.25, z);
        enemy.mesh = Some(MeshComponent {
            mesh_uri: "builtin://sentinel".into(),
            material_uri: None,
            base_color: [1.0, 1.0, 1.0, 1.0],
            metallic: 0.65,
            roughness: 0.30,
            cast_shadows: true,
        });
        enemy.scripts.push(ScriptAttachment {
            script_uri: "luro.ai.patrol_enemy".into(),
            params: BTreeMap::from([
                ("patrol_speed".into(), "2.2".into()),
                ("patrol_radius".into(), "3.2".into()),
            ]),
        });
        scene.entities.push(enemy);
    }

    scene
}

/// Generates a playable 2D platformer or top-down scene using `assets/sprites/player.png` and sprites.
pub fn generate_2d_scene(title: &str, is_platformer: bool) -> SceneDocument {
    let mut scene = SceneDocument::new(title, SceneMode::D2);

    let mut player = EntityBlueprint::new("Player");
    player.tag = Some("Player".into());
    player.transform = Transform3D::from_xyz(0.0, if is_platformer { -1.5 } else { 0.0 }, 0.2);
    player.sprite = Some(SpriteComponent {
        texture_path: "assets/sprites/player.png".into(),
        color: [1.0, 1.0, 1.0, 1.0],
        sorting_layer: 2,
        ..SpriteComponent::default()
    });
    player.scripts.push(ScriptAttachment {
        script_uri: if is_platformer {
            "luro.movement.platformer_2d".into()
        } else {
            "luro.movement.topdown_2d".into()
        },
        params: BTreeMap::from([(
            if is_platformer { "move_speed" } else { "speed" }.into(),
            "5.5".into(),
        )]),
    });
    scene.entities.push(player);

    // Floor / elevated stepping platforms with real static 2D colliders
    if is_platformer {
        let mut floor = EntityBlueprint::new("Ground2D");
        floor.transform = Transform3D::from_xyz(0.0, -2.4, 0.0);
        floor.transform.scale = Vec3::new(16.0, 0.8, 1.0);
        floor.sprite = Some(SpriteComponent {
            texture_path: String::new(),
            color: [0.25, 0.42, 0.32, 1.0],
            sorting_layer: 0,
            ..SpriteComponent::default()
        });
        floor.rigid_body = Some(RigidBodyKind::Static);
        floor.collider = Some(ColliderShape::Box {
            half_extents: [8.0, 0.4, 0.5],
        });
        scene.entities.push(floor);

        for (idx, (px, py, pw)) in [(-3.6, -0.5, 3.2), (3.2, 0.4, 3.2)].iter().enumerate() {
            let mut plat = EntityBlueprint::new(format!("Platform2D_{}", idx + 1));
            plat.transform = Transform3D::from_xyz(*px, *py, 0.0);
            plat.transform.scale = Vec3::new(*pw, 0.45, 1.0);
            plat.sprite = Some(SpriteComponent {
                texture_path: String::new(),
                color: [0.34, 0.55, 0.44, 1.0],
                sorting_layer: 0,
                ..SpriteComponent::default()
            });
            plat.rigid_body = Some(RigidBodyKind::Static);
            plat.collider = Some(ColliderShape::Box {
                half_extents: [pw * 0.5, 0.225, 0.5],
            });
            scene.entities.push(plat);
        }
    }

    for i in 0..4 {
        let mut coin = EntityBlueprint::new(format!("Coin_{}", i + 1));
        coin.tag = Some("Collectible".into());
        coin.transform = Transform3D::from_xyz(-3.0 + i as f32 * 2.0, if is_platformer { -0.4 } else { 1.5 }, 0.1);
        coin.transform.scale = Vec3::splat(0.5);
        coin.sprite = Some(SpriteComponent {
            texture_path: String::new(),
            color: [1.0, 0.85, 0.2, 1.0],
            sorting_layer: 1,
            ..SpriteComponent::default()
        });
        coin.scripts.push(ScriptAttachment {
            script_uri: "luro.gameplay.collectible".into(),
            params: BTreeMap::from([("points".into(), "15".into())]),
        });
        scene.entities.push(coin);
    }

    scene
}
