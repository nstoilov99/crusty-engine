//! Which sectors show their cells instead of the one mesh that they have for far away.

use crate::engine::math::Aabb;
use crate::engine::rendering::rendering_3d::gpu_cull::{CullView, GROUND_PIXELS};

/// Up to here every sector does, in metres, measured to the nearest point of its box.
pub const NEAR: f32 = 512.0;
/// One that does goes on until it is this much farther away than one that begins, so that a
/// camera at the limit does not load and drop it all the time.
pub const FARTHER: f32 = 64.0;

/// Whether the sector in this box, whose mesh is `error` metres off its heights, shows its
/// cells: near the camera, and as long as the error is more than half a pixel, or more than a texel
/// of a cascade that reaches it. It is half a pixel in the middle of the picture and up to 0.8 in the
/// corners of a wide one: the distance counts and not the depth, so that a camera that turns asks
/// for nothing.
pub fn is_near(bounds: &Aabb, error: f32, was_near: bool, views: &[CullView]) -> bool {
    let farther = if was_near { FARTHER } else { 0.0 };
    views.iter().any(|view| {
        let camera = view.camera_position;
        match view.cascade_texel {
            None => {
                let distance = camera.distance(camera.clamp(bounds.min, bounds.max));
                let distance = distance - farther;
                distance < NEAR || error > distance * view.pixel * GROUND_PIXELS
            }
            Some(texel) => {
                let (min, max) = (bounds.min - camera, bounds.max - camera);
                error > texel && view.frustum.aabb_margin(min, max) >= -farther
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::camera::Camera3D;
    use crate::engine::rendering::rendering_3d::{cascades_around, cull_views, ShadowSettings};
    use glam::Vec3;

    const SECTOR: Aabb = Aabb {
        min: Vec3::ZERO,
        max: Vec3::splat(256.0),
    };

    /// 60 degrees from top to bottom, over 1080 pixels.
    fn views(position: Vec3, direction: Vec3, light: Option<Vec3>) -> Vec<CullView> {
        let camera = Camera3D {
            position,
            direction,
            fov: 60f32.to_radians(),
            ..Camera3D::new(1920.0, 1080.0)
        };
        let settings = ShadowSettings::default();
        let cascades = light.map(|it| cascades_around(it, Vec3::Z, position, &settings));
        let clip_from_relative = camera.view().clip_from_relative();
        cull_views(clip_from_relative, 1080.0, position, cascades.as_ref())
    }

    /// Whether it begins to show them there, and whether it goes on to.
    fn is(error: f32, x: f32, y: f32) -> [bool; 2] {
        let at = Vec3::new(256.0 + x, 128.0 + y, 128.0);
        let [ahead, behind] = [Vec3::NEG_X, Vec3::X].map(|looks| {
            [false, true].map(|was| is_near(&SECTOR, error, was, &views(at, looks, None)))
        });
        assert_eq!(
            ahead, behind,
            "it does not depend on where the camera looks"
        );
        ahead
    }

    #[test]
    fn a_sector_shows_its_cells_up_to_512_metres_and_keeps_them_for_64_more() {
        assert_eq!(is(0.0, 500.0, 0.0), [true, true]);
        assert_eq!(is(0.0, 570.0, 0.0), [false, true]);
        assert_eq!(is(0.0, 580.0, 0.0), [false, false]);
        // Past a corner the distance counts, and not that along each side.
        assert_eq!(is(0.0, 400.0, 128.0 + 400.0), [false, true]);
        assert_eq!(is(0.0, 420.0, 128.0 + 420.0), [false, false]);
    }

    #[test]
    fn a_rough_sector_shows_them_until_its_error_is_half_a_pixel() {
        // Half a metre is that from 935 m on.
        assert_eq!(is(0.5, 930.0, 0.0), [true, true]);
        assert_eq!(is(0.5, 990.0, 0.0), [false, true]);
        assert_eq!(is(0.5, 1_005.0, 0.0), [false, false]);
    }

    /// The widest texel is 0.53 m.
    #[test]
    fn a_cascade_that_reaches_a_sector_wants_it_as_right_as_its_texels() {
        // Towards a low sun, past the sides of the other cascades, and too far away for the
        // camera.
        let at = Vec3::new(-990.0, -300.0, 128.0);
        let is = |error: f32, light: Vec3| {
            is_near(&SECTOR, error, false, &views(at, Vec3::X, Some(light)))
        };
        let from_there = Vec3::new(-1.0, 0.0, -0.1).normalize();
        assert!(is(0.55, from_there));
        assert!(!is(0.5, from_there));
        assert!(!is(0.55, -from_there), "it casts no shadow this way");
    }
}
