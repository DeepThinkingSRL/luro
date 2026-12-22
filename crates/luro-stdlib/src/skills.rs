//! Third-person combat abilities and the associated world-space visual cues.
use super::*;
use luro_core::{EffectCue, FxKind};

const ICE: [f32; 3] = [0.12, 0.71, 1.0];
const GOLD: [f32; 3] = [1.0, 0.40, 0.038];

pub(super) fn emit(
    world: &mut LuroWorld,
    kind: FxKind,
    at: Vec3,
    target: Option<Vec3>,
    duration: f32,
    radius: f32,
    color: [f32; 3],
) {
    world.effects.push(EffectCue {
        kind,
        time: world.fx_time,
        duration,
        radius,
        color,
        origin: at.to_array(),
        target: target.map(|v| v.to_array()),
    });
}

pub(super) fn tick(world: &mut LuroWorld, dt: f32) {
    world.fx_time += dt;
    world
        .effects
        .retain(|fx| fx.time + fx.duration > world.fx_time);
    for cd in &mut world.cooldowns {
        *cd = (*cd - dt).max(0.);
    }
}

impl StdlibRuntimeState {
    pub(super) fn cast(
        &mut self,
        world: &mut LuroWorld,
        input: &InputState,
        p: Vec3,
        forward: Vec3,
        defeated: &mut Vec<Uuid>,
    ) {
        for fx in &mut world.effects {
            if fx.kind == FxKind::Shield {
                fx.origin = p.to_array();
            }
        }
        if self.player_hp <= 0.0 || self.active_dialogue.is_some() {
            return;
        }
        if input.is_action_just_pressed("shield") && world.cooldowns[2] <= 0.0 {
            world.cooldowns[2] = 7.;
            self.player_invuln_timer = self.player_invuln_timer.max(1.8);
            self.events_emitted.push("sfx:parry".into());
            emit(world, FxKind::Shield, p, None, 1.8, 1.17, ICE);
            self.spawn_popup(p, "ESCUDO", [100, 210, 255]);
        }
        if self.player_attack_cooldown > 0.0 || self.player_dodge_timer > 0.0 {
            return;
        }
        let nova = input.is_action_just_pressed("nova") && world.cooldowns[0] <= 0.0;
        let bolt = input.is_action_just_pressed("lightning") && world.cooldowns[1] <= 0.0;
        if !nova && !bolt {
            return;
        }
        let mut targets = world
            .ecs
            .query::<(&StableId, &Tag, &Transform3D)>()
            .iter()
            .filter(|(_, (id, tag, _))| tag.0 == "Enemy" && !defeated.contains(&id.0))
            .filter_map(|(_, (id, _, t))| {
                let d = t.position.distance(p);
                (d <= if nova { 5.2 } else { 14.0 }).then_some((d, id.0, t.position))
            })
            .collect::<Vec<_>>();
        targets.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        self.player_attack_cooldown = 0.44;
        self.melee_combo_step = 3;
        self.melee_combo_window = 0.5;
        self.events_emitted
            .push(if nova { "sfx:nova" } else { "sfx:lightning" }.into());
        self.add_camera_shake(if nova { 0.3 } else { 0.16 });
        let color = if nova { GOLD } else { ICE };
        if nova {
            world.cooldowns[0] = 4.;
            emit(
                world,
                FxKind::Nova,
                p - Vec3::Y * 0.68,
                None,
                0.68,
                5.2,
                GOLD,
            );
            emit(world, FxKind::Impact, p, None, 0.44, 1.7, GOLD);
        } else {
            world.cooldowns[1] = 3.;
            targets.truncate(3);
            if targets.is_empty() {
                emit(
                    world,
                    FxKind::Lightning,
                    p,
                    Some(p + forward * 9.),
                    0.34,
                    0.85,
                    ICE,
                );
            }
        }
        let mut prev = p + Vec3::Y * 0.17;
        for (_, id, at) in targets {
            if !nova {
                emit(world, FxKind::Lightning, prev, Some(at), 0.44, 0.96, ICE);
                prev = at;
            }
            emit(world, FxKind::Impact, at, None, 0.44, 0.88, color);
            let damage = if nova { 36. } else { 27. };
            let hp = self.enemy_hp.entry(id).or_insert(60.);
            *hp -= damage;
            if *hp <= 0. {
                defeated.push(id);
                self.score += 50;
                self.enemies_defeated += 1;
                self.events_emitted.push("sfx:enemy_defeated".into());
                self.spawn_popup(at, "KO +50", [255, 214, 100]);
            } else {
                self.enemy_stun_timers
                    .insert(id, if nova { 1.25 } else { 0.55 });
                self.trigger_hit_flash(world, id);
                self.spawn_popup(at, format!("-{damage:.0}"), [140, 235, 255]);
                self.events_emitted.push("sfx:enemy_hit".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_input::{InputMap, InputSource};

    #[test]
    fn area_chain_shield_cooldown_and_cleanup() {
        let mut world = LuroWorld::new("Skills", SceneMode::D3);
        let mut ids = Vec::new();
        for x in [1., 2., 3., 4., 6., 16.] {
            let mut bp = EntityBlueprint::new(format!("enemy{x}"));
            bp.tag = Some("Enemy".into());
            bp.transform.position = Vec3::X * x;
            ids.push(bp.uuid);
            world.spawn_blueprint(&bp);
        }
        let mut state = StdlibRuntimeState::default();
        let mut defeated = vec![];
        let mut cast = |state: &mut StdlibRuntimeState, world: &mut LuroWorld, key: &str| {
            let mut input = InputState::new(InputMap::default_action_map());
            input.set_source(InputSource::Key(key.into()), true);
            state.cast(world, &input, Vec3::ZERO, Vec3::Z, &mut defeated);
        };
        cast(&mut state, &mut world, "X");
        assert_eq!(state.player_invuln_timer, 1.8);
        cast(&mut state, &mut world, "R");
        assert_eq!(state.enemy_hp.len(), 4);
        assert_eq!(state.enemy_hp[&ids[0]], 24.);
        assert_eq!(state.enemy_stun_timers[&ids[3]], 1.25);
        state.player_attack_cooldown = 0.;
        cast(&mut state, &mut world, "R");
        assert_eq!(state.enemy_hp[&ids[0]], 24.);
        cast(&mut state, &mut world, "Z");
        assert_eq!(defeated, ids[..3]);
        assert_eq!(state.score, 150);
        assert_eq!(world.cooldowns, [4., 3., 7.]);
        assert_eq!(
            world
                .effects
                .iter()
                .filter(|fx| fx.kind == FxKind::Lightning)
                .count(),
            3
        );
        tick(&mut world, 8.);
        assert!(world.effects.is_empty());
        assert_eq!(world.cooldowns, [0.; 3]);
    }
}
