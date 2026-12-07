//! Composable Behavior Tree Engine (Selector / Sequence / Condition / Action) for Boss & NPC AI.

// ============================================================================
// Composable Behavior Tree Engine (Selector / Sequence / Condition / Action)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BehaviorStatus {
    Success,
    Failure,
    Running,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BossPhase {
    Patrol,
    Chase,
    ChargeDash,
    RadialNova,
    Enraged,
}

impl BossPhase {
    pub fn label(&self) -> &'static str {
        match self {
            BossPhase::Patrol => "Patrulla",
            BossPhase::Chase => "Persecución A*",
            BossPhase::ChargeDash => "Embestida",
            BossPhase::RadialNova => "Nova Radial",
            BossPhase::Enraged => "Furioso (<50% HP)",
        }
    }
}

pub enum BehaviorNode<C> {
    Selector(Vec<BehaviorNode<C>>),
    Sequence(Vec<BehaviorNode<C>>),
    Condition(fn(&C) -> bool),
    Action(fn(&mut C) -> BehaviorStatus),
}

impl<C> BehaviorNode<C> {
    pub fn tick(&self, ctx: &mut C) -> BehaviorStatus {
        match self {
            BehaviorNode::Selector(children) => {
                for child in children {
                    match child.tick(ctx) {
                        BehaviorStatus::Failure => continue,
                        other => return other,
                    }
                }
                BehaviorStatus::Failure
            }
            BehaviorNode::Sequence(children) => {
                for child in children {
                    match child.tick(ctx) {
                        BehaviorStatus::Success => continue,
                        other => return other,
                    }
                }
                BehaviorStatus::Success
            }
            BehaviorNode::Condition(pred) => {
                if pred(ctx) {
                    BehaviorStatus::Success
                } else {
                    BehaviorStatus::Failure
                }
            }
            BehaviorNode::Action(act) => act(ctx),
        }
    }
}

pub(crate) struct BossBtContext {
    pub(crate) dist_to_player: f32,
    pub(crate) hp_ratio: f32,
    pub(crate) dash_cd: f32,
    pub(crate) nova_cd: f32,
    pub(crate) chosen_phase: BossPhase,
}

pub(crate) fn build_boss_behavior_tree() -> BehaviorNode<BossBtContext> {
    BehaviorNode::Selector(vec![
        // Phase 1 priority: Enraged Radial Nova when < 50% HP and player is close
        BehaviorNode::Sequence(vec![
            BehaviorNode::Condition(|c| c.hp_ratio < 0.5 && c.nova_cd <= 0.0 && c.dist_to_player < 6.5),
            BehaviorNode::Action(|c| {
                c.chosen_phase = BossPhase::RadialNova;
                BehaviorStatus::Success
            }),
        ]),
        // Phase 2 priority: High-speed Charge Dash at mid-range
        BehaviorNode::Sequence(vec![
            BehaviorNode::Condition(|c| c.dash_cd <= 0.0 && c.dist_to_player > 2.8 && c.dist_to_player < 9.5),
            BehaviorNode::Action(|c| {
                c.chosen_phase = BossPhase::ChargeDash;
                BehaviorStatus::Success
            }),
        ]),
        // Phase 3: Enraged or normal A* chase
        BehaviorNode::Sequence(vec![
            BehaviorNode::Condition(|c| c.dist_to_player < 15.0),
            BehaviorNode::Action(|c| {
                c.chosen_phase = if c.hp_ratio < 0.5 {
                    BossPhase::Enraged
                } else {
                    BossPhase::Chase
                };
                BehaviorStatus::Running
            }),
        ]),
        // Fallback: Patrol
        BehaviorNode::Action(|c| {
            c.chosen_phase = BossPhase::Patrol;
            BehaviorStatus::Running
        }),
    ])
}

