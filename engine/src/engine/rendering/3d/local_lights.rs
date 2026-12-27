//! Point and spot lights, as the lighting pass gets them.

use crate::engine::ecs::components::{PointLight, SpotLight};
use glam::Vec3;

/// The structs that `vulkano_shaders` makes of `lighting.frag`. A light's position is in
/// the world, until the renderer writes it to the buffer relative to the camera.
pub use super::deferred::lighting_fs::{LocalLight, LocalLights};

/// As many as a frame draws.
pub const MAX_LOCAL_LIGHTS: usize = 1024;

impl LocalLight {
    pub fn point(light: &PointLight, position: Vec3) -> Self {
        Self {
            position: position.into(),
            radius: light.radius,
            color: (light.color * light.intensity).into(),
            falloff: light.falloff as u32,
            direction: [0.0; 3],
            // Every angle is inside.
            outer_cos: -2.0,
            cone_scale: 1.0,
        }
    }

    /// `direction` has unit length.
    pub fn spot(light: &SpotLight, position: Vec3, direction: Vec3) -> Self {
        let outer = light.outer_angle.clamp(0.0, 90.0);
        let inner = light.inner_angle.clamp(0.0, outer);
        let [inner_cos, outer_cos] = [inner, outer].map(|angle| angle.to_radians().cos());
        Self {
            position: position.into(),
            radius: light.radius,
            color: (light.color * light.intensity).into(),
            falloff: light.falloff as u32,
            direction: direction.into(),
            outer_cos,
            // Two equal angles are a hard edge.
            cone_scale: 1.0 / (inner_cos - outer_cos).max(1e-5),
        }
    }
}
