//! Local art direction shared by the editor, CLI and MCP. Coordinates are in metres.
use glam::{Quat, Vec3};
use luro_core::{
    EntityBlueprint, LightComponent, LightKind, MeshComponent, SceneDocument, TerrainHeightData,
    Transform3D, WeatherKind,
};
use luro_stdlib::procedural;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    Forest,
    Oasis,
    Alpine,
    Neon,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gameplay {
    Adventure,
    Fps,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct World3d {
    pub style: Style,
    pub gameplay: Gameplay,
    pub seed: u32,
}

struct Palette {
    ambient: [f32; 4],
    sun: [f32; 3],
    rock: [f32; 4],
    ground: [f32; 4],
    accent: [f32; 4],
    hour: f32,
}

impl Style {
    pub fn label(self) -> &'static str {
        match self {
            Self::Forest => "Emerald woodland",
            Self::Oasis => "Sandstone oasis",
            Self::Alpine => "Alpine sanctuary",
            Self::Neon => "Neon citadel",
        }
    }
    fn palette(self) -> Palette {
        match self {
            Self::Forest => Palette {
                ambient: [0.21, 0.26, 0.25, 1.0],
                sun: [1.0, 0.88, 0.66],
                rock: [0.48, 0.62, 0.67, 1.0],
                ground: [0.88, 0.96, 0.82, 1.0],
                accent: [1.0, 0.54, 0.09, 1.0],
                hour: 15.0,
            },
            Self::Oasis => Palette {
                ambient: [0.32, 0.21, 0.13, 1.0],
                sun: [1.0, 0.78, 0.55],
                rock: [1.0, 0.48, 0.24, 1.0],
                ground: [1.0, 0.84, 0.64, 1.0],
                accent: [0.09, 0.86, 1.0, 1.0],
                hour: 16.5,
            },
            Self::Alpine => Palette {
                ambient: [0.22, 0.25, 0.27, 1.0],
                sun: [0.84, 0.92, 1.0],
                rock: [0.53, 0.68, 0.86, 1.0],
                ground: [0.87, 0.94, 1.0, 1.0],
                accent: [1.0, 0.35, 0.08, 1.0],
                hour: 9.0,
            },
            Self::Neon => Palette {
                ambient: [0.08, 0.06, 0.21, 1.0],
                sun: [0.5, 0.56, 1.0],
                rock: [0.2, 0.16, 0.42, 1.0],
                ground: [0.34, 0.35, 0.62, 1.0],
                accent: [0.98, 0.08, 0.58, 1.0],
                hour: 22.0,
            },
        }
    }
}

impl World3d {
    pub fn from_prompt(prompt: &str) -> Self {
        let lower = prompt.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
        let fps = has(&[
            "fps",
            "primera persona",
            "first person",
            "first-person",
            "shooter",
            "disparos",
        ]);
        let style = if has(&[
            "nieve", "nevad", "snow", "alpin", "hielo", "winter", "invierno",
        ]) {
            Style::Alpine
        } else if has(&["desiert", "desert", "oasis", "dunas", "dunes"]) {
            Style::Oasis
        } else if has(&["neón", "neon", "cyber", "ciber", "sci-fi", "espacio"]) {
            Style::Neon
        } else if has(&["bosque", "forest", "valle", "selva"]) || !fps {
            Style::Forest
        } else {
            Style::Neon
        };
        Self {
            style,
            gameplay: if fps {
                Gameplay::Fps
            } else {
                Gameplay::Adventure
            },
            seed: prompt.bytes().fold(1337u32, |acc, b| {
                acc.wrapping_mul(31).wrapping_add(b as u32)
            }),
        }
    }

    pub fn build(self, title: &str) -> SceneDocument {
        let fps = self.gameplay == Gameplay::Fps;
        let mut scene = if fps {
            procedural::generate_fps_arena_scene(title, self.seed)
        } else {
            procedural::generate_3d_adventure_scene(title, self.seed)
        };
        let palette = self.style.palette();
        scene.ambient_color = palette.ambient;
        scene.environment.time_of_day = palette.hour;
        if self.style == Style::Alpine {
            scene.environment.weather = WeatherKind::Snow;
        }
        // Replace the template scatter, preserving scripted actors, objectives and their UUIDs.
        scene.entities.retain(|e| {
            !e.name.starts_with("PineTree_")
                && !e.name.starts_with("Boulder_")
                && !matches!(
                    e.name.as_str(),
                    "CrystalLagoon" | "VillageCottage" | "WatchTower"
                )
                && !e.name.starts_with("NeonTower_")
        });
        for e in &mut scene.entities {
            if let Some(light) = &mut e.light {
                if light.kind == LightKind::Directional {
                    light.color = palette.sun;
                    light.intensity = if self.style == Style::Neon { 1.2 } else { 2.7 };
                    e.transform.position = Vec3::new(-17.0, 19.0, 9.0);
                } else if e.name.starts_with("NeonBeacon_") {
                    light.color = palette.accent[..3].try_into().unwrap();
                    if let Some(m) = &mut e.mesh {
                        m.base_color = palette.accent;
                    }
                }
            }
            match e.name.as_str() {
                "ArenaFloor" | "ValleyTerrain" => {
                    e.transform.scale = Vec3::new(48.0, 1.0, 48.0);
                    let mut m = MeshComponent::primitive("procedural://terrain", palette.ground);
                    m.material_uri = Some(
                        match self.style {
                            Style::Neon => "tex://metal",
                            Style::Forest => "tex://grass",
                            _ => "tex://soil",
                        }
                        .into(),
                    );
                    m.roughness = if self.style == Style::Neon { 0.32 } else { 0.9 };
                    m.cast_shadows = false;
                    e.mesh = Some(m);
                    e.collider = Some(luro_core::ColliderShape::Box {
                        half_extents: [24.0, 0.1, 24.0],
                    });
                }
                "TemplePortal" | "CyberGate" => {
                    e.mesh = Some(MeshComponent::primitive("builtin://halo_gate", [1.0; 4]));
                    e.transform.position.z = -9.5;
                    e.collider = None;
                    e.rigid_body = None;
                }
                "HeroPlayer" => {
                    e.transform.position.z = 6.5;
                    e.transform.rotation = Quat::from_rotation_y(std::f32::consts::PI);
                    if fps {
                        e.mesh = None;
                        if let Some(controller) = e
                            .scripts
                            .iter_mut()
                            .find(|s| s.script_uri == "luro.movement.fps_3d")
                        {
                            controller
                                .params
                                .insert("first_person".into(), "true".into());
                        }
                    }
                }
                "TreasureChest" => e.transform.position = Vec3::new(2.3, 0.0, -7.0),
                "VillageElder" => e.transform.position = Vec3::new(-3.5, 0.8, 3.5),
                "SupplyCrate_1" => e.transform.position = Vec3::new(-6.2, 0.5, 4.7),
                "SupplyCrate_2" => e.transform.position = Vec3::new(-7.3, 0.5, 4.7),
                _ if e.name.starts_with("CoverPillar_") => {
                    if let Some(m) = &mut e.mesh {
                        m.base_color = palette.rock;
                    }
                }
                _ => {}
            }
        }
        let mut index = 0;
        for e in &mut scene.entities {
            if e.name.starts_with("EnergyCrystal_") || e.name.starts_with("PlasmaCore_") {
                let z = 4.5 - index as f32 * if fps { 2.4 } else { 2.9 };
                e.transform.position = Vec3::new(trail(z), 0.15, z);
                e.transform.scale = Vec3::splat(0.56);
                index += 1;
            }
        }

        let mut rng = self.seed;
        let mut rand = || {
            rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
            (rng >> 8) as f32 / 16777216.0
        };
        let phase = rand() * TAU;
        let pond = |x: f32, z: f32| {
            if self.style != Style::Oasis {
                return 0.0;
            }
            let dist = ((x - 7.55) / 3.7).hypot((z - 1.0) / 2.8);
            ((1.0 - dist) * 2.6).clamp(0.0, 1.0)
        };
        let height = |x: f32, z: f32| {
            let edge = ((x.hypot(z) - 11.5) / 11.0).clamp(0.0, 1.0);
            -0.5 * pond(x, z)
                + edge
                    * edge
                    * (2.2 + 0.86 * (x * 0.52 + phase).sin() + 0.74 * (z * 0.75 - phase).cos())
        };
        let mut data = TerrainHeightData {
            grid_size: 65,
            world_size: 48.0,
            heights: Vec::new(),
            splat_weights: Vec::new(),
        };
        for iz in 0..65 {
            for ix in 0..65 {
                let (x, z) = ((ix as f32 - 32.0) * 0.75, (iz as f32 - 32.0) * 0.75);
                data.heights.push(height(x, z));
                let path = (2.1 - (x - trail(z)).abs()).clamp(0.0, 1.0);
                let rest = 1.0 - path;
                data.splat_weights.push(match self.style {
                    Style::Forest => [rest, path, 0.0, 0.0],
                    Style::Oasis => [0.0, rest, 0.5 * path, 0.5 * path],
                    Style::Alpine => [0.0, 0.0, path, rest],
                    Style::Neon => [0.0, 0.0, rest, path],
                });
            }
        }
        scene.terrain_data = Some(data);
        if self.style == Style::Oasis {
            let mut pool = EntityBlueprint::new("Spring");
            pool.transform = Transform3D::from_xyz(7.55, -0.08, 1.0);
            pool.transform.scale = Vec3::new(9.5, 1.0, 7.8);
            let mut water = MeshComponent::primitive("builtin://water", [0.1, 0.7, 0.9, 0.94]);
            water.cast_shadows = false;
            pool.mesh = Some(water);
            scene.entities.push(pool);
        }
        let mut add = |name: String, uri: &str, p: Vec3, s: Vec3, yaw: f32, color: [f32; 4]| {
            let mut e = EntityBlueprint::new(name);
            e.transform = Transform3D::from_xyz(p.x, p.y, p.z);
            e.transform.scale = s;
            e.transform.rotation = Quat::from_rotation_y(yaw);
            e.mesh = Some(MeshComponent::primitive(format!("builtin://{uri}"), color));
            if matches!(uri, "pine_tree" | "desert_palm" | "spire") {
                let radius = if uri == "spire" { 0.54 } else { 0.24 };
                e.collider = Some(luro_core::ColliderShape::Capsule {
                    half_height: 1.6 * s.y,
                    radius: radius * s.x,
                });
                e.rigid_body = Some(luro_core::RigidBodyKind::Static);
            }
            scene.entities.push(e);
        };
        // Broken skyline, mid-ground silhouettes, then small details. Leave the
        // camera approach (+Z) clear and keep the combat arena free of tall props.
        for i in 0..31 {
            let a = (i as f32 + 0.4 * rand()) * TAU / 31.0;
            let d = 21.5 + rand() * 3.5;
            let (x, z) = (a.cos() * d, a.sin() * d);
            let h = 2.0 + rand() * 5.5;
            let (uri, scale, tint) = match self.style {
                Style::Forest => (
                    "summit",
                    Vec3::new(6.0, h * 1.18, 6.0),
                    [0.68, 0.86, 0.92, 1.0],
                ),
                Style::Alpine => ("summit", Vec3::new(7.4, h * 1.75, 6.8), [1.0; 4]),
                Style::Neon => ("basalt", Vec3::new(4.0, h, 3.5), palette.rock),
                Style::Oasis => ("basalt", Vec3::new(4.5, h * 0.72, 4.8), palette.rock),
            };
            add(
                format!("Skyline_{i}"),
                uri,
                Vec3::new(x, -0.4, z),
                scale,
                rand() * TAU,
                tint,
            );
        }
        let tree = match self.style {
            Style::Oasis => "desert_palm",
            Style::Neon => "spire",
            _ => "pine_tree",
        };
        for i in 0..48 {
            let a = (i as f32 + 0.6 * rand()) * TAU / 48.0;
            let d = if i % 2 == 0 { 12.0 } else { 16.0 } + 2.0 * rand();
            let (x, z) = (a.cos() * d, a.sin() * d);
            if x.abs() < 4.0 {
                continue;
            }
            let s = 0.86 + 1.05 * rand();
            add(
                format!("Canopy_{i}"),
                tree,
                Vec3::new(x, height(x, z) - 0.08, z),
                Vec3::splat(s),
                rand() * TAU,
                if self.style == Style::Alpine {
                    [0.77, 0.94, 1.4, 1.0]
                } else {
                    [1.0; 4]
                },
            );
        }
        for side in [-1.0, 1.0] {
            for i in 0..if self.style == Style::Neon { 3 } else { 1 } {
                let z = -10.0 + i as f32 * 4.6;
                let x = side * (4.2 + i as f32 * 2.65);
                add(
                    format!("Pylon_{side}_{i}"),
                    "spire",
                    Vec3::new(x, 0.0, z),
                    Vec3::splat(1.62 - i as f32 * 0.28),
                    0.0,
                    [1.0; 4],
                );
            }
            if self.style == Style::Forest && !fps {
                for i in 0..6 {
                    let x = side * (7.3 + rand() * 2.3);
                    let z = -8.5 + 2.35 * i as f32;
                    add(
                        format!("Grove_{side}_{i}"),
                        tree,
                        Vec3::new(x, height(x, z) - 0.06, z),
                        Vec3::splat(1.15 + 0.8 * rand()),
                        rand() * TAU,
                        [0.64, 0.86, 0.76, 1.0],
                    );
                }
            } else if self.style == Style::Oasis && side > 0.0 && !fps {
                for (i, (x, z)) in [(5.8, -1.8), (7.3, -2.4), (8.9, 4.5)]
                    .into_iter()
                    .enumerate()
                {
                    add(
                        format!("OasisPalm_{i}"),
                        tree,
                        Vec3::new(x, 0.0, z),
                        Vec3::splat(1.25 + 0.45 * rand()),
                        rand() * TAU,
                        [1.0; 4],
                    );
                }
            }
            for i in 0..36 {
                let z = rand() * 19.0 - 10.0;
                let x = side * (2.5 + rand() * 7.8);
                let s = 0.36 + rand() * 0.74;
                if pond(x, z) > 0.0 {
                    continue;
                }
                let (uri, scale, tint) = match self.style {
                    Style::Forest => ("meadow", Vec3::splat(s), [1.0; 4]),
                    Style::Oasis if i % 3 == 0 => {
                        ("meadow", Vec3::splat(s), [1.0, 0.72, 0.46, 1.0])
                    }
                    _ => (
                        "basalt",
                        Vec3::new(s * 0.6, s * 0.26, s * 0.58),
                        palette.rock,
                    ),
                };
                add(
                    format!("GroundCover_{side}_{i}"),
                    uri,
                    Vec3::new(x, height(x, z) - 0.035, z),
                    scale,
                    rand() * TAU,
                    tint,
                );
            }
        }
        for i in 0..10 {
            let z = 5.5 - (i / 2) as f32 * 3.25;
            let x = trail(z) + if i % 2 == 0 { -1.86 } else { 1.86 };
            let mut lamp = EntityBlueprint::new(format!("Waylight_{i}"));
            lamp.transform = Transform3D::from_xyz(x, 0.26, z);
            lamp.transform.scale = Vec3::new(0.16, 0.52, 0.16);
            let mut m = MeshComponent::primitive("builtin://cube", palette.accent);
            m.material_uri = Some("emissive://waylight".into());
            lamp.mesh = Some(m);
            lamp.light = Some(LightComponent {
                kind: LightKind::Point,
                color: palette.accent[..3].try_into().unwrap(),
                intensity: if self.style == Style::Neon {
                    1.65
                } else {
                    0.55
                },
                shadows: false,
            });
            scene.entities.push(lamp);
        }
        scene
    }
}

fn trail(z: f32) -> f32 {
    0.86 * ((z + 9.5) * 0.41).sin()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{run_qa_audit, AiDirector};
    use luro_core::{AiBudgetMode, LuroWorld, SceneMode};
    use luro_vault::VaultIndex;

    #[test]
    fn every_combination_has_a_clear_trail_and_reproducible_scenery() {
        for style in [Style::Forest, Style::Oasis, Style::Alpine, Style::Neon] {
            for gameplay in [Gameplay::Adventure, Gameplay::Fps] {
                let plan = World3d {
                    style,
                    gameplay,
                    seed: 0,
                };
                let doc = plan.build("Test");
                let again = plan.build("Test");
                assert_eq!(doc.terrain_data, again.terrain_data);
                assert_ne!(
                    doc.terrain_data,
                    World3d { seed: 42, ..plan }.build("Test").terrain_data
                );
                assert!(doc
                    .entities
                    .iter()
                    .map(|e| (&e.name, &e.transform, &e.mesh))
                    .eq(again
                        .entities
                        .iter()
                        .map(|e| (&e.name, &e.transform, &e.mesh))));
                assert_eq!(
                    doc.entities
                        .iter()
                        .filter(|e| e.tag.as_deref() == Some("Player"))
                        .count(),
                    1
                );
                let qa = run_qa_audit(&LuroWorld::from_scene(&doc));
                assert!(qa.issues.is_empty(), "{:?}", qa.issues);
                let data = doc.terrain_data.unwrap();
                assert_eq!(data.heights.len(), 65 * 65);
                assert_eq!(data.heights.len(), data.splat_weights.len());
                for w in data.splat_weights {
                    assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-5);
                }
                for e in doc.entities {
                    let p = e.transform.position;
                    assert!(p.is_finite());
                    if e.collider.is_some()
                        && e.mesh
                            .as_ref()
                            .is_some_and(|m| m.mesh_uri != "procedural://terrain")
                        && e.tag.as_deref() != Some("Player")
                    {
                        assert!(p.x.abs() > 2.0, "{} on the path", e.name);
                    }
                }
            }
        }
    }

    #[test]
    fn director_matches_requested_controller_and_preserves_2d() {
        let mut vault = VaultIndex::with_stdlib();
        let director = AiDirector::new(AiBudgetMode::ZeroCostLocal);
        let result = director.build_game_from_prompt(
            "Crea un juego en primera persona en el desierto",
            &mut vault,
            None,
        );
        assert_eq!(result.spec.art_direction, Style::Oasis.label());
        assert_eq!(result.total_tokens_used, 0);
        assert!(result
            .scene
            .entities
            .iter()
            .flat_map(|e| &e.scripts)
            .any(|s| s.script_uri == "luro.movement.fps_3d" && s.params["first_person"] == "true"));
        assert!(result.scene.entities.iter().any(|e| e.name == "Spring"));
        assert_eq!(World3d::from_prompt("aventura neón").style, Style::Neon);
        assert_eq!(World3d::from_prompt("snowy forest").style, Style::Alpine);
        let flat = director.build_game_from_prompt("Plataformas 2D en la nieve", &mut vault, None);
        assert_eq!(flat.scene.mode, SceneMode::D2);
        assert!(flat.scene.terrain_data.is_none());
    }
}
