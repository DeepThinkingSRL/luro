//! Shape-preserving cubic camera rails, evaluated independently per shot.
use crate::CinematicKeyframe as Key;

fn tangent(a: &Key, b: &Key, c: &Key, value: fn(&Key) -> f32) -> f32 {
    let h0 = b.time - a.time;
    let h1 = c.time - b.time;
    if h0 <= 0.0 || h1 <= 0.0 {
        return 0.0;
    }
    let d0 = (value(b) - value(a)) / h0;
    let d1 = (value(c) - value(b)) / h1;
    if d0 * d1 <= 0.0 {
        return 0.0;
    }
    // Weighted harmonic mean for unevenly spaced keys (Fritsch-Butland).
    let (w0, w1) = (2.0 * h1 + h0, h1 + 2.0 * h0);
    (w0 + w1) / (w0 / d0 + w1 / d1)
}

pub(crate) fn sample(keys: &[&Key], cuts: &[f32], i: usize, u: f32) -> ([f32; 3], [f32; 3], f32) {
    let (a, b) = (keys[i], keys[i + 1]);
    let prev = i
        .checked_sub(1)
        .map(|j| keys[j])
        .filter(|_| !cuts.contains(&a.time));
    let next = keys.get(i + 2).copied().filter(|k| !cuts.contains(&k.time));
    let channel = |v: fn(&Key) -> f32| {
        let (x, y) = (v(a), v(b));
        if u <= 0.0 || x == y {
            return x;
        }
        if u >= 1.0 {
            return y;
        }
        let m0 = prev.map_or(0.0, |p| tangent(p, a, b, v));
        let m1 = next.map_or(0.0, |q| tangent(a, b, q, v));
        let linear = x + (y - x) * u * u * (3.0 - 2.0 * u);
        let bend = (b.time - a.time) * u * (1.0 - u) * ((1.0 - u) * m0 - u * m1);
        (linear + bend).clamp(x.min(y), x.max(y))
    };
    (
        [
            channel(|k| k.camera_pos[0]),
            channel(|k| k.camera_pos[1]),
            channel(|k| k.camera_pos[2]),
        ],
        [
            channel(|k| k.camera_target[0]),
            channel(|k| k.camera_target[1]),
            channel(|k| k.camera_target[2]),
        ],
        channel(|k| k.fov_degrees),
    )
}
