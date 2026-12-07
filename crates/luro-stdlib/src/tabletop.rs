//! Generic Tweening Engine, Quadratic Bézier Arrows, 2.5D/3D Card Tabletop Layouts,
//! and Logic-Decoupled `VisualEventQueue` (`luro.cards.tabletop_25d`).
//!
//! Reusable across CCGs, deckbuilders, tactical RPGs, auto-battlers, and animated 2D/3D UI.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Standard easing curves for juicy card/UI/3D motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Easing {
    Linear,
    EaseOutCubic,
    EaseInOutCubic,
    EaseOutBack,
    Elastic,
    Spring,
}

impl Easing {
    /// Evaluates eased progress for normalized time `t` in `[0.0, 1.0]`.
    pub fn sample(self, t: f32) -> f32 {
        let x = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => x,
            Self::EaseOutCubic => 1.0 - (1.0 - x).powi(3),
            Self::EaseInOutCubic => {
                if x < 0.5 {
                    4.0 * x * x * x
                } else {
                    1.0 - (-2.0 * x + 2.0).powi(3) * 0.5
                }
            }
            Self::EaseOutBack => {
                let c1 = 1.70158;
                let c3 = c1 + 1.0;
                1.0 + c3 * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
            }
            Self::Elastic => {
                if x <= 0.0 || x >= 1.0 {
                    x
                } else {
                    let c4 = std::f32::consts::TAU / 3.0;
                    2.0_f32.powf(-10.0 * x) * ((x * 10.0 - 0.75) * c4).sin() + 1.0
                }
            }
            Self::Spring => {
                if x >= 1.0 {
                    1.0
                } else {
                    1.0 - (-7.5 * x).exp() * (x * 14.0).cos()
                }
            }
        }
    }
}

/// Interpolated 3D transform tween (position, scale, rotation tilt, and RGBA tint).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TweenTrack {
    pub start_pos: Vec3,
    pub end_pos: Vec3,
    pub start_scale: Vec3,
    pub end_scale: Vec3,
    pub start_rot: Quat,
    pub end_rot: Quat,
    pub duration: f32,
    pub elapsed: f32,
    pub easing: Easing,
}

impl TweenTrack {
    pub fn move_to(start_pos: Vec3, end_pos: Vec3, duration: f32, easing: Easing) -> Self {
        Self {
            start_pos,
            end_pos,
            start_scale: Vec3::ONE,
            end_scale: Vec3::ONE,
            start_rot: Quat::IDENTITY,
            end_rot: Quat::IDENTITY,
            duration: duration.max(0.001),
            elapsed: 0.0,
            easing,
        }
    }

    pub fn advance(&mut self, dt: f32) -> (Vec3, Vec3, Quat) {
        self.elapsed = (self.elapsed + dt.max(0.0)).min(self.duration);
        let u = self.easing.sample(self.elapsed / self.duration);
        let pos = self.start_pos.lerp(self.end_pos, u);
        let scale = self.start_scale.lerp(self.end_scale, u);
        let rot = self.start_rot.slerp(self.end_rot, u.clamp(0.0, 1.0));
        (pos, scale, rot)
    }

    pub fn is_finished(&self) -> bool {
        self.elapsed >= self.duration
    }
}

/// Quadratic Bézier curve used for curved spell trajectories and card targeting arrows.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct QuadraticBezier {
    pub p0: Vec3,
    pub control: Vec3,
    pub p2: Vec3,
}

impl QuadraticBezier {
    /// Builds a pleasing arc from `start` to `end` lifted by `arc_height` along `+Y`.
    pub fn arc(start: Vec3, end: Vec3, arc_height: f32) -> Self {
        let mid = start.lerp(end, 0.5) + Vec3::new(0.0, arc_height, 0.0);
        Self {
            p0: start,
            control: mid,
            p2: end,
        }
    }

    pub fn sample(&self, t: f32) -> Vec3 {
        let u = t.clamp(0.0, 1.0);
        let inv = 1.0 - u;
        self.p0 * (inv * inv) + self.control * (2.0 * inv * u) + self.p2 * (u * u)
    }

    pub fn tangent(&self, t: f32) -> Vec3 {
        let u = t.clamp(0.0, 1.0);
        ((self.control - self.p0) * (2.0 * (1.0 - u)) + (self.p2 - self.control) * (2.0 * u))
            .normalize_or_zero()
    }

    /// Samples `segments + 1` points along the targeting arrow for 2.5D/3D rendering.
    pub fn sample_polyline(&self, segments: usize) -> Vec<Vec3> {
        let segs = segments.max(2);
        (0..=segs)
            .map(|i| self.sample(i as f32 / segs as f32))
            .collect()
    }
}

/// Computed 2.5D/3D card placement transform inside a fanned hand or compactable board row.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CardSlotPose {
    pub position: Vec3,
    pub rotation_z_rad: f32,
    pub scale: f32,
    pub sorting_layer: i32,
}

/// Deterministic 2.5D/3D layout calculator for card hands and ordered compactable board slots.
pub struct Tabletop25DLayout;

impl Tabletop25DLayout {
    /// Computes an arched hand fan for `card_count` cards, gracefully lifting `hovered_idx`.
    pub fn compute_hand_fan(
        card_count: usize,
        hovered_idx: Option<usize>,
        is_enemy: bool,
        max_span_x: f32,
    ) -> Vec<CardSlotPose> {
        if card_count == 0 {
            return Vec::new();
        }
        let sign_y = if is_enemy { 1.0 } else { -1.0 };
        let base_y = if is_enemy { 3.35 } else { -3.25 };
        let spacing = (max_span_x / (card_count.max(1) as f32)).min(1.15);
        let total_w = spacing * (card_count.saturating_sub(1) as f32);
        let start_x = -total_w * 0.5;

        let mut out = Vec::with_capacity(card_count);
        for i in 0..card_count {
            let norm = if card_count == 1 {
                0.0
            } else {
                (i as f32 / (card_count - 1) as f32) * 2.0 - 1.0 // -1..+1
            };
            let is_hover = !is_enemy && hovered_idx == Some(i);
            let arch_y = -(norm * norm) * 0.34 * (-sign_y);
            let hover_lift = if is_hover { 0.85 } else { 0.0 };
            let x = start_x + (i as f32) * spacing;
            let y = base_y + arch_y + hover_lift;
            let rot_z = if is_hover {
                0.0
            } else {
                -norm * 0.16 * (-sign_y)
            };
            let scale = if is_hover { 1.32 } else { 1.0 };
            let z = if is_hover { 2.5 } else { 0.5 + (i as f32) * 0.02 };
            let sorting_layer = if is_hover { 40 } else { 10 + i as i32 };
            out.push(CardSlotPose {
                position: Vec3::new(x, y, z),
                rotation_z_rad: rot_z,
                scale,
                sorting_layer,
            });
        }
        out
    }

    /// Computes centered positions for ordered compactable board slots (up to `max_slots = 7`),
    /// smoothly parting cards around `insertion_preview_idx` while dragging a creature!
    pub fn compute_board_slots(
        creature_count: usize,
        max_slots: usize,
        insertion_preview_idx: Option<usize>,
        is_enemy: bool,
    ) -> Vec<CardSlotPose> {
        let count = creature_count.min(max_slots);
        if count == 0 {
            return Vec::new();
        }
        let y = if is_enemy { 1.15 } else { -1.05 };
        let spacing = 1.62;
        let effective_slots = if insertion_preview_idx.is_some() && count < max_slots {
            count + 1
        } else {
            count
        };
        let total_w = spacing * (effective_slots.saturating_sub(1) as f32);
        let start_x = -total_w * 0.5;

        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let shifted = match insertion_preview_idx {
                Some(ins) if count < max_slots && i >= ins => i + 1,
                _ => i,
            };
            let x = start_x + (shifted as f32) * spacing;
            out.push(CardSlotPose {
                position: Vec3::new(x, y, 0.4),
                rotation_z_rad: 0.0,
                scale: 1.0,
                sorting_layer: 5 + i as i32,
            });
        }
        out
    }
}

/// Configurable animation speed profiles (Eternum GDD Chapter 15.2: never alters rules or logical clock!).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum AnimationSpeedMode {
    #[default]
    Full,
    Fast,
    ReducedMotion,
    Competitive,
}

impl AnimationSpeedMode {
    pub fn time_scale(self) -> f32 {
        match self {
            Self::Full => 1.0,
            Self::Fast => 1.85,
            Self::Competitive => 3.0,
            Self::ReducedMotion => 100.0,
        }
    }
}

/// Visual presentation cue queued from deterministic `RuleEvent`s.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisualCue {
    pub label: String,
    pub base_duration: f32,
    pub elapsed: f32,
    pub easing: Easing,
    pub start_pos: Vec3,
    pub end_pos: Vec3,
    pub screen_shake: f32,
    pub voice_cue_id: Option<String>,
}

impl VisualCue {
    pub fn new(
        label: impl Into<String>,
        base_duration: f32,
        easing: Easing,
        start_pos: Vec3,
        end_pos: Vec3,
    ) -> Self {
        Self {
            label: label.into(),
            base_duration: base_duration.max(0.01),
            elapsed: 0.0,
            easing,
            start_pos,
            end_pos,
            screen_shake: 0.0,
            voice_cue_id: None,
        }
    }

    pub fn progress_eased(&self) -> f32 {
        self.easing.sample(self.elapsed / self.base_duration)
    }

    pub fn current_pos(&self) -> Vec3 {
        self.start_pos.lerp(self.end_pos, self.progress_eased())
    }
}

/// Decoupled presentation queue reproducing rule events smoothly at user-selected speed.
#[derive(Debug, Clone, Default)]
pub struct VisualEventQueue {
    pub speed_mode: AnimationSpeedMode,
    queue: VecDeque<VisualCue>,
    active: Option<VisualCue>,
    pub completed_count: u64,
}

impl VisualEventQueue {
    pub fn new(speed_mode: AnimationSpeedMode) -> Self {
        Self {
            speed_mode,
            queue: VecDeque::new(),
            active: None,
            completed_count: 0,
        }
    }

    pub fn enqueue(&mut self, cue: VisualCue) {
        self.queue.push_back(cue);
    }

    pub fn active_cue(&self) -> Option<&VisualCue> {
        self.active.as_ref()
    }

    pub fn pending_count(&self) -> usize {
        self.queue.len() + usize::from(self.active.is_some())
    }

    pub fn is_idle(&self) -> bool {
        self.active.is_none() && self.queue.is_empty()
    }

    /// Advances the presentation queue by `dt * speed_mode.time_scale()`.
    /// Returns cues completed during this tick.
    pub fn tick(&mut self, dt: f32) -> Vec<VisualCue> {
        let mut finished = Vec::new();
        let mut remaining_dt = dt.max(0.0) * self.speed_mode.time_scale();

        loop {
            if self.active.is_none() {
                self.active = self.queue.pop_front();
            }
            let Some(cur) = self.active.as_mut() else {
                break;
            };
            if self.speed_mode == AnimationSpeedMode::ReducedMotion {
                cur.elapsed = cur.base_duration;
                cur.screen_shake = 0.0;
                if let Some(done) = self.active.take() {
                    self.completed_count += 1;
                    finished.push(done);
                }
                continue;
            }
            let need = (cur.base_duration - cur.elapsed).max(0.0);
            if remaining_dt >= need {
                cur.elapsed = cur.base_duration;
                remaining_dt -= need;
                if let Some(done) = self.active.take() {
                    self.completed_count += 1;
                    finished.push(done);
                }
            } else {
                cur.elapsed += remaining_dt;
                break;
            }
        }
        finished
    }

    /// Immediately finishes all queued cues (e.g. player skips pack opening animation).
    pub fn skip_all(&mut self) -> Vec<VisualCue> {
        let mut out = Vec::new();
        if let Some(mut a) = self.active.take() {
            a.elapsed = a.base_duration;
            self.completed_count += 1;
            out.push(a);
        }
        while let Some(mut c) = self.queue.pop_front() {
            c.elapsed = c.base_duration;
            self.completed_count += 1;
            out.push(c);
        }
        out
    }
}
