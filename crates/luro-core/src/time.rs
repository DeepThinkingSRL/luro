/// Deterministic simulation clock supporting fixed-timestep physics and variable rendering.
#[derive(Debug, Clone)]
pub struct GameClock {
    fixed_dt: f64,
    accumulator: f64,
    elapsed: f64,
    frame_count: u64,
    fixed_step_count: u64,
    max_frame_dt: f64,
}

impl GameClock {
    pub fn new(fixed_hz: u32) -> Self {
        let hz = fixed_hz.max(1) as f64;
        Self {
            fixed_dt: 1.0 / hz,
            accumulator: 0.0,
            elapsed: 0.0,
            frame_count: 0,
            fixed_step_count: 0,
            max_frame_dt: 0.25,
        }
    }

    /// Advances the clock by `raw_dt` seconds and returns how many fixed simulation steps to run.
    pub fn advance(&mut self, raw_dt: f64) -> u32 {
        let clamped_dt = raw_dt.clamp(0.0, self.max_frame_dt);
        self.elapsed += clamped_dt;
        self.accumulator += clamped_dt;
        self.frame_count += 1;

        let mut steps = 0;
        while self.accumulator >= self.fixed_dt {
            self.accumulator -= self.fixed_dt;
            self.fixed_step_count += 1;
            steps += 1;
        }
        steps
    }

    pub fn fixed_dt(&self) -> f64 {
        self.fixed_dt
    }

    /// Fraction in [0, 1) used to interpolate transforms between fixed physics ticks.
    pub fn interpolation_alpha(&self) -> f32 {
        (self.accumulator / self.fixed_dt) as f32
    }

    pub fn elapsed_seconds(&self) -> f64 {
        self.elapsed
    }

    pub fn frame_count(&self) -> u64 {
        self.frame_count
    }

    pub fn fixed_step_count(&self) -> u64 {
        self.fixed_step_count
    }
}

impl Default for GameClock {
    fn default() -> Self {
        Self::new(60)
    }
}
