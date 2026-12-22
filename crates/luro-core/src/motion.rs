//! Transient motion, sampled in simulation time so pauses and headless play agree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    #[default]
    Idle,
    Walk,
    Run,
    Jump,
    Land,
    Slash,
    Backslash,
    Finisher,
    Dodge,
    Guard,
    Hit,
    Death,
}

impl Action {
    pub fn looping(self) -> bool {
        matches!(self, Self::Idle | Self::Walk | Self::Run | Self::Guard)
    }

    pub fn aliases(self) -> &'static [&'static str] {
        match self {
            Self::Idle => &["idle", "standing", "breathing"],
            Self::Walk => &["walk", "walking", "run"],
            Self::Run => &["run", "running", "sprint", "walk"],
            Self::Jump => &["jump", "jumping", "airborne"],
            Self::Land => &["land", "landing"],
            Self::Slash => &["slash", "heroslash", "attack", "strike"],
            Self::Backslash => &["backslash", "attack2", "slash", "heroslash", "attack"],
            Self::Finisher => &["finisher", "attack3", "slash", "heroslash", "attack"],
            Self::Dodge => &["dodge", "roll", "dash", "run"],
            Self::Guard => &["guard", "block", "defend"],
            Self::Hit => &["hit", "hurt", "damage"],
            Self::Death => &["death", "die", "dying"],
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PlayerMotion {
    pub action: Action,
    pub seconds: f32,
    pub previous: Action,
    pub previous_seconds: f32,
    pub fade: f32,
    pub airborne: bool,
    /// Manual clip sampling for the animator and visual review. Never serialized.
    pub preview: Option<(usize, f32)>,
}

impl PlayerMotion {
    pub fn advance(&mut self, action: Action, dt: f32, rate: f32) {
        self.preview = None;
        if self.action != action {
            self.previous = self.action;
            self.previous_seconds = self.seconds;
            self.action = action;
            self.seconds = 0.0;
            self.fade = 0.0;
        }
        self.seconds += dt * rate;
        self.previous_seconds += dt;
        let blend = if action.looping() { 0.13 } else { 0.055 };
        self.fade = (self.fade + dt / blend).min(1.0);
    }
}
