//! Analytic effects shared by gameplay, timeline scrubbing and video rendering.
use super::{push_particle_quad, ParticleVertex};
use glam::Vec3;
use luro_core::{EffectCue, FxKind};
use std::f32::consts::{PI, TAU};

fn noise(i: f32) -> f32 {
    ((i * 27.318).sin() * 3417.28).fract().abs()
}

struct Painter<'a> {
    out: &'a mut Vec<ParticleVertex>,
    right: Vec3,
    up: Vec3,
    eye: Vec3,
    color: [f32; 3],
}
impl Painter<'_> {
    fn ink(&self, alpha: f32) -> [f32; 4] {
        [
            self.color[0],
            self.color[1],
            self.color[2],
            alpha.clamp(0., 1.),
        ]
    }
    fn glow(&mut self, p: Vec3, size: f32, strength: f32) {
        let col = self.ink(strength);
        push_particle_quad(self.out, p, self.right, self.up, size, col);
    }
    // A continuous luminous ribbon facing the lens, with a soft halo across its width.
    fn line(&mut self, a: Vec3, b: Vec3, width: f32, strength: f32) {
        let side = (b - a).cross(self.eye).normalize_or_zero() * width;
        let color = self.ink(strength);
        for (p, v) in [
            (a - side, 0.),
            (a + side, 1.),
            (b + side, 1.),
            (a - side, 0.),
            (b + side, 1.),
            (b - side, 0.),
        ] {
            self.out.push(ParticleVertex {
                position: p.to_array(),
                uv: [0.5, v],
                color,
            });
        }
    }
    fn band(&mut self, a: Vec3, b: Vec3, w: f32, k: f32) {
        self.line(a, b, w * 3.7, k * 0.21);
        self.line(a, b, w, k);
    }
    fn arc(&mut self, at: impl Fn(f32) -> Vec3, width: f32, k: f32, taper: bool) {
        let mut a = at(0.);
        for i in 1..=56 {
            let t = i as f32 / 56.;
            let b = at(t);
            self.band(
                a,
                b,
                if taper {
                    width * (t * PI).sin().abs().sqrt()
                } else {
                    width
                },
                k,
            );
            a = b;
        }
    }
}

pub(super) fn draw(
    out: &mut Vec<ParticleVertex>,
    fx: &EffectCue,
    time: f32,
    right: Vec3,
    up: Vec3,
) {
    let t = fx.progress(time);
    let center = Vec3::from_array(fx.origin);
    let target = fx.target.map(Vec3::from_array).unwrap_or(center + Vec3::Z);
    let front = (target - center).try_normalize().unwrap_or(Vec3::Z);
    let side = Vec3::Y.cross(front).try_normalize().unwrap_or(Vec3::X);
    let mut p = Painter {
        out,
        right,
        up,
        eye: right.cross(up),
        color: fx.color,
    };
    let r = fx.radius;
    let fade = 1. - t;
    let pulse = (PI * t).sin().max(0.);
    let circle = |theta: f32| Vec3::new(theta.cos(), 0., theta.sin());
    match fx.kind {
        FxKind::Slash => {
            let at = |a: f32| {
                center + r * (front * a.cos() + side * a.sin() + Vec3::Y * (0.36 * a.sin() + 0.06))
            };
            let lead = -1.55 + 3.1 * (t * 1.42).min(1.);
            let tail = (-1.55 + 3.1 * ((t - 0.46) * 1.85).max(0.)).min(lead);
            for offset in [0., 0.115] {
                p.arc(
                    |v| at(tail + (lead - tail) * v) - Vec3::Y * offset,
                    if offset == 0. { 0.145 * r } else { 0.025 * r },
                    pulse,
                    true,
                );
            }
            p.glow(at(lead), 0.32 * r, pulse);
        }
        FxKind::Impact => {
            p.glow(center, r * (0.65 + 0.45 * t), fade.powi(3));
            for axis in [right, up] {
                p.line(
                    center - axis * r * fade,
                    center + axis * r * fade,
                    0.084 * r * fade,
                    fade,
                );
            }
            for i in 0..38 {
                let f = i as f32;
                let v = (circle(f * 2.4) + Vec3::Y * (noise(9. + f) * 2.5 - 0.92))
                    * (0.28 + noise(1. + f) * 1.35);
                let at =
                    |u: f32| center + r * (v * (1. - (1. - u).powi(2)) - Vec3::Y * u * u * 0.72);
                p.band(at((t - 0.11).max(0.)), at(t), r * 0.025, fade.sqrt());
                p.glow(at(t), 0.062 * r, fade);
            }
        }
        FxKind::Lightning => {
            for j in 0..3 {
                let mut a = center;
                for i in 1..=19 {
                    let u = i as f32 / 19.;
                    let seed = (time * 18.).floor() * 15. + (j * 33 + i) as f32;
                    let b = center.lerp(target, u)
                        + r * (PI * u).sin()
                            * (side * (noise(seed) - 0.5) + Vec3::Y * (noise(seed + 39.) - 0.5))
                            * 0.59;
                    p.band(a, b, if j == 0 { 0.058 } else { 0.019 }, fade.sqrt());
                    if i % 5 == 0 {
                        p.line(
                            b,
                            b + side * (noise(seed + 0.4) - 0.5) * r + Vec3::Y * 0.23,
                            0.02,
                            fade,
                        );
                    }
                    a = b;
                }
            }
            p.glow(target, 0.57 * r, fade);
        }
        FxKind::Shield => {
            for i in 0..3 {
                let axis = circle(i as f32 * PI / 3. + t * 3.);
                p.arc(
                    |u| center + r * (axis * (TAU * u).cos() + Vec3::Y * (TAU * u).sin()),
                    r * 0.038,
                    pulse,
                    false,
                );
            }
            p.arc(|u| center + circle(u * TAU) * r, 0.035, pulse, false);
            for i in 0..24 {
                let f = i as f32;
                let phase = f * 2.4 + t * 4.;
                let height = (noise(f) + t).fract() * 2. - 1.;
                p.glow(
                    center + r * (circle(phase) * (1. - height * height).sqrt() + Vec3::Y * height),
                    0.085,
                    pulse,
                );
            }
        }
        FxKind::Nova | FxKind::Charge => {
            let charge = fx.kind == FxKind::Charge;
            let radius = if charge {
                r * (1. - 0.33 * t)
            } else {
                r * (1. - fade.powi(3))
            };
            for k in [0.85, 1.] {
                p.arc(
                    |u| center + circle(TAU * u) * radius * k,
                    0.033 * radius + 0.02,
                    pulse,
                    false,
                );
            }
            for i in 0..24 {
                let f = i as f32;
                let dir = circle(f * TAU / 24. + t * 1.2);
                p.line(
                    center + dir * radius * 0.77,
                    center + dir * radius * 0.94,
                    radius * 0.021,
                    pulse,
                );
                let point = center + dir * radius * (0.76 + noise(f) * 0.28);
                let h = 0.14 + noise(f + 0.25) * 0.85;
                let y = Vec3::Y * h * (t + noise(f)).fract();
                p.line(point + y, point + y + Vec3::Y * 0.14, 0.025, pulse);
            }
            if !charge {
                p.glow(center + Vec3::Y * 0.35, 1.2, fade * fade);
            }
        }
        FxKind::Dash => {
            for i in 0..18 {
                let f = i as f32;
                let offset = circle(f * 2.4) * 0.3 + Vec3::Y * (noise(f) * 1.1 - 0.53);
                let a = center.lerp(target, t * t) + offset;
                let b = center.lerp(target, (t * 2. + noise(f) * 0.2).min(1.)) + offset;
                p.band(a, b, 0.025 * r, pulse);
            }
        }
    }
}
