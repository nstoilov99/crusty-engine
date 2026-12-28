//! Point and spot lights, as a frame's packet carries them.

use super::deferred::light_clusters::GpuLight;
use crate::engine::ecs::components::{LightFalloff, PointLight, SpotLight};
use glam::Vec3;
use std::f32::consts::FRAC_1_SQRT_2;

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
        // A file can have NaN for an angle, which `clamp` lets through or panics on.
        let up_to = |angle: f32, most: f32| if angle > 0.0 { angle.min(most) } else { 0.0 };
        let outer = up_to(light.outer_angle, 90.0);
        let inner = up_to(light.inner_angle, outer);
        // The cosine of 90 degrees comes out below 0, which would light what is behind.
        let [inner_cos, outer_cos] = [inner, outer].map(|angle| angle.to_radians().cos().max(0.0));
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

    /// False without a size, which would only take the place of another light, and for
    /// numbers that are none or infinite, which would spoil the whole picture.
    pub fn can_be_drawn(&self) -> bool {
        let finite = self.radius.is_finite() && self.color.is_finite();
        self.radius > 0.0 && finite && self.position.is_finite()
    }

    /// As the shader gets it.
    pub fn relative_to(&self, camera: Vec3) -> GpuLight {
        // For a point light every angle is inside.
        let cone = self.cone.unwrap_or(Cone {
            direction: Vec3::ZERO,
            inner_cos: -1.0,
            outer_cos: -2.0,
        });
        // The smallest sphere around the cone and its round end: up to 45 degrees through
        // the tip and the rim, then through the rim alone.
        let (cos, radius) = (cone.outer_cos, self.radius);
        let [sphere_offset, sphere_radius] = match cos {
            ..0.0 => [0.0, radius],
            FRAC_1_SQRT_2.. => [radius / (2.0 * cos); 2],
            _ => [radius * cos, radius * (1.0 - cos * cos).sqrt()],
        };
        GpuLight {
            position: (self.position - camera).into(),
            radius: self.radius,
            color: self.color.into(),
            falloff: self.falloff as u32,
            direction: cone.direction.into(),
            outer_cos: cone.outer_cos,
            // Two equal angles are a hard edge. The limit is as small as the step of a
            // cosine near 1, or it would take the light of narrow cones.
            cone_scale: 1.0 / (cone.inner_cos - cone.outer_cos).max(1e-7),
            sphere_offset,
            sphere_radius,
        }
    }
}

impl GpuLight {
    /// If a point, relative to the camera as the light is, gets any of it.
    pub fn reaches(&self, point: Vec3) -> bool {
        let away = point - Vec3::from(self.position);
        let distance = away.length();
        let cos = away.dot(self.direction.into()) / distance.max(1e-4);
        distance < self.radius && cos > self.outer_cos
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cone_share` of the shader, for a direction at an angle to the axis.
    fn cone_share([inner_angle, outer_angle]: [f32; 2], angle: f32) -> f32 {
        let light = SpotLight {
            inner_angle,
            outer_angle,
            ..SpotLight::default()
        };
        let light = LocalLight::spot(&light, Vec3::ZERO, Vec3::X).relative_to(Vec3::ZERO);
        let cos = angle.to_radians().cos();
        let x = ((cos - light.outer_cos) * light.cone_scale).clamp(0.0, 1.0);
        x * x
    }

    #[test]
    fn a_cone_is_full_on_its_axis_and_ends_at_its_edge() {
        for [inner, outer] in [
            [0.05, 0.1],
            [0.1, 0.1],
            [20.0, 35.0],
            [25.0, 25.0],
            [0.0, 90.0],
        ] {
            assert_eq!(cone_share([inner, outer], 0.0), 1.0, "{inner} {outer}");
            assert_eq!(cone_share([inner, outer], outer), 0.0, "{inner} {outer}");
        }
        assert_eq!(cone_share([90.0, 90.0], 89.99), 1.0);
        assert_eq!(cone_share([90.0, 90.0], 90.0), 0.0);
    }

    #[test]
    fn a_cone_of_nonsense_is_no_cone() {
        for angles in [[f32::NAN; 2], [10.0, f32::NAN], [-5.0, -5.0]] {
            assert_eq!(cone_share(angles, 1.0), 0.0, "{angles:?}");
        }
        assert_eq!(cone_share([f32::NAN, 500.0], 90.0), 0.0);
    }

    /// Points on the edge of the cone and its round end, and the tip.
    #[test]
    fn the_sphere_of_a_cone_holds_it() {
        for outer_angle in [0.0, 5.0, 30.0, 44.9, 45.1, 60.0, 89.0, 90.0] {
            let light = SpotLight {
                radius: 8.0,
                outer_angle,
                ..SpotLight::default()
            };
            let light = LocalLight::spot(&light, Vec3::ZERO, Vec3::X).relative_to(Vec3::ZERO);
            let center = Vec3::X * light.sphere_offset;
            let mut farthest = center.length();
            for step in 0..=100 {
                let angle = outer_angle.to_radians() * step as f32 / 100.0;
                let point = Vec3::new(angle.cos(), angle.sin(), 0.0) * 8.0;
                farthest = farthest.max(point.distance(center));
            }
            let radius = light.sphere_radius;
            assert!(
                (farthest - radius).abs() < 1e-3,
                "{outer_angle}: {radius}, {farthest}"
            );
        }
        let point = LocalLight::point(&PointLight::default(), Vec3::ONE).relative_to(Vec3::ZERO);
        assert_eq!(
            (point.sphere_offset, point.sphere_radius),
            (0.0, point.radius)
        );
    }
}
