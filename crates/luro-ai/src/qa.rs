//! AI QA Playtester — Automated scene health & performance audit for Steam & Mobile targets.

use luro_core::{
    ColliderShape, LightComponent, LuroWorld, MeshComponent, RigidBodyKind, SceneMode, ScriptList,
    SpriteComponent, Tag,
};

#[derive(Debug, Clone)]
pub struct QaIssue {
    pub severity: &'static str,
    pub message: String,
    pub suggestion: String,
}

#[derive(Debug, Clone)]
pub struct QaReport {
    pub grade: &'static str,
    pub score: u32,
    pub entity_count: usize,
    pub mobile_ready: bool,
    pub issues: Vec<QaIssue>,
    pub strengths: Vec<String>,
}

/// Audits a live `LuroWorld` for playability, lighting, physics, scripts, and mobile/Steam budgets.
pub fn run_qa_audit(world: &LuroWorld) -> QaReport {
    let mut score: i32 = 100;
    let mut issues = Vec::new();
    let mut strengths = Vec::new();

    let entity_count = world.entity_count();
    let mut has_player = false;
    let mut has_light = false;
    let mut has_collectible = false;
    let mut has_enemy = false;
    let mut dynamic_bodies = 0usize;
    let mut static_colliders = 0usize;
    let mut scripted_entities = 0usize;
    let mut renderables = 0usize;

    for (e, _) in world.ecs.query::<()>().iter() {
        if let Ok(tag) = world.ecs.get::<&Tag>(e) {
            match tag.0.as_str() {
                "Player" => has_player = true,
                "Collectible" => has_collectible = true,
                "Enemy" => has_enemy = true,
                _ => {}
            }
        }
        if world.ecs.get::<&LightComponent>(e).is_ok() {
            has_light = true;
        }
        if world.ecs.get::<&MeshComponent>(e).is_ok() || world.ecs.get::<&SpriteComponent>(e).is_ok() {
            renderables += 1;
        }
        if let Ok(rb) = world.ecs.get::<&RigidBodyKind>(e) {
            match *rb {
                RigidBodyKind::Dynamic => dynamic_bodies += 1,
                RigidBodyKind::Static => {
                    if world.ecs.get::<&ColliderShape>(e).is_ok() {
                        static_colliders += 1;
                    }
                }
                _ => {}
            }
        }
        if let Ok(scripts) = world.ecs.get::<&ScriptList>(e) {
            if !scripts.0.is_empty() {
                scripted_entities += 1;
            }
        }
    }

    if !has_player {
        score -= 25;
        issues.push(QaIssue {
            severity: "HIGH",
            message: "No hay una entidad etiquetada como 'Player'.".into(),
            suggestion: "Pide al Copiloto: 'Crea un mundo 3D' o añade un Héroe con tag Player.".into(),
        });
    } else {
        strengths.push("Jugador principal configurado y controlable.".into());
    }

    if world.mode == SceneMode::D3 && !has_light {
        score -= 15;
        issues.push(QaIssue {
            severity: "WARN",
            message: "Escena 3D sin luz direccional principal.".into(),
            suggestion: "Añade un DirectionalLight para activar sombras suaves PCF.".into(),
        });
    } else if world.mode == SceneMode::D3 {
        strengths.push("Iluminación 3D activa con sombras suaves PCF.".into());
    }

    if has_collectible {
        strengths.push("Objetivo de exploración (coleccionables) detectado.".into());
    } else {
        score -= 8;
        issues.push(QaIssue {
            severity: "INFO",
            message: "No hay coleccionables u objetivos de puntuación.".into(),
            suggestion: "Pide al Copiloto: 'Agrega 5 cristales coleccionables'.".into(),
        });
    }

    if has_enemy {
        strengths.push("Desafío activo (enemigos con IA patrulla/persecución).".into());
    }

    if dynamic_bodies > 0 && static_colliders == 0 {
        score -= 20;
        issues.push(QaIssue {
            severity: "HIGH",
            message: "Hay cuerpos físicos dinámicos sin suelo estático con colisionador.".into(),
            suggestion: "Asegura un suelo/terreno Static + BoxCollider para evitar caídas infinitas.".into(),
        });
    }

    if scripted_entities == 0 {
        score -= 10;
        issues.push(QaIssue {
            severity: "WARN",
            message: "Ninguna entidad tiene scripts o controladores adjuntos.".into(),
            suggestion: "Adjunta un controlador desde Luro Vault (0 tokens).".into(),
        });
    }

    let mobile_ready = renderables <= 250;
    if !mobile_ready {
        score -= 12;
        issues.push(QaIssue {
            severity: "WARN",
            message: format!("{renderables} objetos renderizables exceden el presupuesto ideal móvil (250)."),
            suggestion: "Agrupa follaje con Instancing/LOD antes de exportar a Android/iOS.".into(),
        });
    } else {
        strengths.push(format!("Presupuesto móvil/Steam Deck óptimo ({renderables} drawables)."));
    }

    let final_score = score.clamp(0, 100) as u32;
    let grade = match final_score {
        95..=100 => "A+",
        85..=94 => "A",
        70..=84 => "B",
        50..=69 => "C",
        _ => "D",
    };

    QaReport {
        grade,
        score: final_score,
        entity_count,
        mobile_ready,
        issues,
        strengths,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_stdlib::procedural;

    #[test]
    fn qa_audit_grades_starter_3d_scene_as_a_plus() {
        let doc = procedural::generate_3d_adventure_scene("QaTest3D", 42);
        let world = LuroWorld::from_scene(&doc);
        let report = run_qa_audit(&world);
        assert_eq!(report.grade, "A+");
        assert!(report.mobile_ready);
        assert!(report.issues.is_empty());
    }
}
