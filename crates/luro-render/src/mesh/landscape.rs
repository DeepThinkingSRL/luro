//! Ground-anchored, instancable scenery. One mesh per prop, no external textures.
use super::*;

const GOLD: [f32; 4] = [1.0, 0.54, 0.12, 1.0];
const SLATE: [f32; 4] = [0.15, 0.19, 0.26, 1.0];

pub fn halo_gate() -> MeshData {
    let mut b = MeshBuilder::new();
    let center = Vec3::Y * 1.76;
    for i in 0..32 {
        let r = Quat::from_rotation_z(TAU * i as f32 / 32.0);
        let key = i % 4 == 0;
        b.add_box(
            center + r * Vec3::Y * 1.82,
            Vec3::new(0.34, if key { 0.56 } else { 0.32 }, 0.45),
            r,
            if key { GOLD } else { SLATE },
        );
        for sign in [-1.0, 1.0] {
            b.add_box(
                center + r * Vec3::Y * 1.64 + Vec3::Z * sign * 0.24,
                Vec3::new(0.33, 0.055, 0.07),
                r,
                [0.24, 1.8, 2.6, 1.0],
            );
        }
    }
    for side in [-1.0, 1.0] {
        let x = side * 1.75;
        for (y, w, h, col) in [
            (0.15, 1.24, 0.3, SLATE),
            (0.36, 1.05, 0.12, GOLD),
            (0.74, 0.8, 0.64, SLATE),
        ] {
            b.add_box(
                Vec3::new(x, y, 0.0),
                Vec3::new(w, h, w),
                Quat::IDENTITY,
                col,
            );
        }
    }
    b.finish()
}

/// Irregular ridges with a broken snow line. Each triangle has its own normal.
pub fn summit() -> MeshData {
    let mut b = MeshBuilder::new();
    let point = |i: usize, level: usize| {
        let a = (i % 13) as f32 * TAU / 13.0;
        let h = [0.0, 0.59 + 0.1 * (a * 5.0).cos(), 1.0][level];
        let r = (1.0 - h) * (0.82 + 0.15 * (a * 5.0).sin() + 0.08 * (a * 3.0).cos());
        Vec3::new(r * a.cos() + 0.24 * h, h * 1.5, r * a.sin() - 0.16 * h)
    };
    let mut face = |a: Vec3, c: Vec3, d: Vec3, color: [f32; 4]| {
        let n = (c - a).cross(d - a).normalize();
        for p in [a, c, d] {
            b.indices.push(b.vertices.len() as u32);
            b.vertices.push(Vertex3D {
                position: p.to_array(),
                normal: n.to_array(),
                uv: [p.x, p.y],
                color,
            });
        }
    };
    for i in 0..13 {
        let (a, c, d, e) = (point(i, 0), point(i + 1, 0), point(i, 1), point(i + 1, 1));
        face(a, d, c, [0.23, 0.29, 0.39, 1.0]);
        face(c, d, e, [0.32, 0.39, 0.48, 1.0]);
        face(d, point(i, 2), e, [0.92, 0.96, 1.0, 1.0]);
    }
    b.finish()
}

pub fn basalt() -> MeshData {
    let mut b = MeshBuilder::new();
    for (x, z, r, h) in [
        (0.0, 0.0, 0.67, 1.9),
        (-0.67, 0.16, 0.46, 1.35),
        (0.5, 0.44, 0.44, 0.83),
        (-0.2, 0.67, 0.38, 0.52),
    ] {
        for (bottom, top, shade) in [
            (0.0, 0.68, 0.46),
            (0.68, 0.73, 0.58),
            (0.73, 0.96, 0.7),
            (0.96, 1.0, 0.86),
        ] {
            let radius = |t: f32| r * (1.0 - t * 0.25);
            b.add_cylinder(
                Vec3::new(x, h * (bottom + top) * 0.5, z),
                radius(top),
                radius(bottom),
                h * (top - bottom),
                6,
                Quat::IDENTITY,
                [shade, shade, shade, 1.0],
            );
        }
    }
    b.finish()
}

pub fn spire() -> MeshData {
    let mut b = MeshBuilder::new();
    for (y, rt, rb, h, color) in [
        (0.14, 0.62, 0.72, 0.28, SLATE),
        (0.34, 0.55, 0.59, 0.12, GOLD),
        (1.52, 0.28, 0.46, 2.24, SLATE),
        (2.72, 0.34, 0.34, 0.16, GOLD),
        (3.16, 0.035, 0.32, 0.72, SLATE),
    ] {
        b.add_cylinder(Vec3::Y * y, rt, rb, h, 6, Quat::IDENTITY, color);
    }
    for i in 0..6 {
        let r = Quat::from_rotation_y(TAU * (i as f32 + 0.5) / 6.0);
        b.add_box(
            r * Vec3::new(0.325, 1.55, 0.0),
            Vec3::new(0.05, 1.78, 0.063),
            r * Quat::from_rotation_z(0.069),
            [0.22, 1.7, 2.8, 1.0],
        );
    }
    b.finish()
}

pub fn desert_palm() -> MeshData {
    let mut b = MeshBuilder::new();
    let mut tip = Vec3::ZERO;
    for i in 0..9 {
        let r = Quat::from_rotation_z(0.32 - 0.056 * i as f32);
        let step = r * Vec3::Y * 0.33;
        b.add_cylinder(
            tip + step * 0.5,
            0.17,
            0.115,
            0.36,
            7,
            r,
            [0.54, 0.28, 0.115, 1.0],
        );
        tip += step;
    }
    for i in 0..13 {
        let yaw = Quat::from_rotation_y(i as f32 * 2.4);
        let mut p = tip;
        let tilt = 0.22 + (i % 3) as f32 * 0.31;
        for j in 0..5 {
            let r = yaw * Quat::from_rotation_z(tilt - j as f32 * 0.31);
            let step = r * Vec3::X * 0.34;
            let w = [0.14, 0.32, 0.42, 0.32, 0.14][j];
            b.add_box(
                p + step * 0.5,
                Vec3::new(0.37, 0.066, w),
                r,
                [0.13 + 0.06 * j as f32, 0.38 + 0.15 * tilt, 0.16, 1.0],
            );
            p += step;
        }
    }
    b.finish()
}

pub fn meadow() -> MeshData {
    let mut b = MeshBuilder::new();
    for i in 0..21 {
        let yaw = Quat::from_rotation_y(i as f32 * 2.4);
        let p = yaw * Vec3::X * (i as f32).sqrt() * 0.13;
        let h = 0.24 + (i % 5) as f32 * 0.055;
        let rot = yaw * Quat::from_rotation_z(-0.42);
        b.add_cone(
            p + rot * Vec3::Y * h * 0.47,
            0.067,
            h,
            4,
            rot,
            [0.33, 0.51 + h * 0.48, 0.12, 1.0],
        );
        if i % 4 == 0 {
            b.add_box(
                p + rot * Vec3::Y * h,
                Vec3::new(0.12, 0.09, 0.12),
                yaw,
                if i % 8 == 0 { GOLD } else { WHITE },
            );
        }
    }
    b.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scenery_has_finite_outward_normals_and_valid_indices() {
        for m in [
            summit(),
            basalt(),
            spire(),
            desert_palm(),
            halo_gate(),
            meadow(),
        ] {
            assert!(!m.indices.is_empty() && m.indices.len() % 3 == 0);
            for tri in m.indices.chunks_exact(3) {
                let [a, b, c] =
                    [0, 1, 2].map(|i| Vec3::from_array(m.vertices[tri[i] as usize].position));
                let n = Vec3::from_array(m.vertices[tri[0] as usize].normal);
                assert!(n.is_normalized() && (b - a).cross(c - a).dot(n) > 0.0);
            }
        }
    }
}
