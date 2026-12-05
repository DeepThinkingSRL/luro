use glam::{Mat4, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Unified 3D spatial transform shared by both 2D and 3D scenes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Transform3D {
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Transform3D {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

impl Transform3D {
    pub fn from_xyz(x: f32, y: f32, z: f32) -> Self {
        Self {
            position: Vec3::new(x, y, z),
            ..Self::default()
        }
    }

    pub fn from_2d(t: Transform2D) -> Self {
        Self {
            position: Vec3::new(t.position.x, t.position.y, t.layer_z),
            rotation: Quat::from_rotation_z(t.rotation_radians),
            scale: Vec3::new(t.scale.x, t.scale.y, 1.0),
        }
    }

    pub fn to_matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.position)
    }

    pub fn mul_transform(&self, child: &Transform3D) -> Transform3D {
        let matrix = self.to_matrix() * child.to_matrix();
        let (scale, rotation, position) = matrix.to_scale_rotation_translation();
        Transform3D {
            position,
            rotation,
            scale,
        }
    }
}

/// Ergonomic 2D transform view (XY plane + Z sorting layer).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Transform2D {
    pub position: Vec2,
    pub rotation_radians: f32,
    pub scale: Vec2,
    pub layer_z: f32,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self {
            position: Vec2::ZERO,
            rotation_radians: 0.0,
            scale: Vec2::ONE,
            layer_z: 0.0,
        }
    }
}

/// Cached world-space matrix computed from the entity's transform hierarchy.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GlobalTransform(pub Mat4);

impl Default for GlobalTransform {
    fn default() -> Self {
        Self(Mat4::IDENTITY)
    }
}

/// Optional parent link for scene graph hierarchies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hierarchy {
    pub parent: Option<Uuid>,
}
