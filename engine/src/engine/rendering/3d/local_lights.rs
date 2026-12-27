//! Point and spot lights, as a frame's packet carries them.

use super::deferred::lighting_fs;
use crate::engine::ecs::components::{LightFalloff, PointLight, SpotLight};
use glam::Vec3;

/// As many as a frame draws.
pub const MAX_LOCAL_LIGHTS: usize = 1024;

/// A point or a spot light in the world.
#[derive(Clone, Copy, Debug)]
pub struct LocalLight {
    pub position: Vec3,
    pub radius: f32,
    /// Times the intensity.
    pub color: Vec3,
    pub falloff: LightFalloff,
    /// Of a spot light.
    pub cone: Option<Cone>,
}

#[derive(Clone, Copy, Debug)]
pub struct Cone {
    /// Unit length.
    pub direction: Vec3,
    /// The cosines of the angles where the light is full and where it ends.
    pub inner_cos: f32,
    pub outer_cos: f32,
}

impl LocalLight {
    pub fn point(light: &PointLight, position: Vec3) -> Self {
        Self {
            position,
            radius: light.radius,
            color: light.color * light.intensity,
            falloff: light.falloff,
            cone: None,
        }
    }

    /// `direction` has unit length.
    pub fn spot(light: &SpotLight, position: Vec3, direction: Vec3) -> Self {
        let outer = light.outer_angle.clamp(0.0, 90.0);
        let inner = light.inner_angle.clamp(0.0, outer);
        let [inner_cos, outer_cos] = [inner, outer].map(|angle| angle.to_radians().cos());
        Self {
            position,
            radius: light.radius,
            color: light.color * light.intensity,
            falloff: light.falloff,
            cone: Some(Cone {
                direction,
                inner_cos,
                outer_cos,
            }),
        }
    }

    /// As the shader gets it.
    pub fn relative_to(&self, camera: Vec3) -> lighting_fs::LocalLight {
        // For a point light every angle is inside.
        let cone = self.cone.unwrap_or(Cone {
            direction: Vec3::ZERO,
            inner_cos: -1.0,
            outer_cos: -2.0,
        });
        lighting_fs::LocalLight {
            position: (self.position - camera).into(),
            radius: self.radius,
            color: self.color.into(),
            falloff: self.falloff as u32,
            direction: cone.direction.into(),
            outer_cos: cone.outer_cos,
            // Two equal angles are a hard edge.
            cone_scale: 1.0 / (cone.inner_cos - cone.outer_cos).max(1e-5),
        }
    }
}
