use glam::Mat4;

/// The perspective projection of a scene camera: Y down, as Vulkan has it, and
/// depth reversed, 1 at `near` and 0 at `far`. Floats are densest at zero,
/// where the perspective divide leaves the fewest values, so the two cancel out
/// and the depth is about equally exact at every distance.
///
/// The passes that share the depth buffer compare with
/// [`SCENE_DEPTH_NEARER`](crate::engine::rendering::common::SCENE_DEPTH_NEARER).
pub fn scene_projection(fov_y: f32, aspect_ratio: f32, near: f32, far: f32) -> Mat4 {
    // Near and far swapped is what reverses it.
    let mut proj = Mat4::perspective_rh(fov_y, aspect_ratio, far, near);
    proj.y_axis.y *= -1.0;
    proj
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::math::Frustum;
    use glam::Vec3;

    fn depth(distance: f32) -> f32 {
        let proj = scene_projection(1.0, 1.6, 0.1, 1000.0);
        proj.project_point3(Vec3::new(0.0, 0.0, -distance)).z
    }

    #[test]
    fn depth_is_one_at_near_and_zero_at_far() {
        assert!((depth(0.1) - 1.0).abs() < 1e-6);
        assert!(depth(1000.0).abs() < 1e-6);
        assert!(depth(1.0) > depth(2.0));
    }

    #[test]
    fn a_millimetre_at_500_m_is_another_depth() {
        assert!(depth(500.0) > depth(500.001));
    }

    #[test]
    fn up_is_up_on_screen() {
        let proj = scene_projection(1.0, 1.6, 0.1, 1000.0);
        assert!(proj.project_point3(Vec3::new(0.0, 1.0, -5.0)).y < 0.0);
    }

    #[test]
    fn the_frustum_ends_at_near_and_far() {
        let frustum = Frustum::from_view_projection(scene_projection(1.0, 1.6, 0.1, 1000.0));
        let sees = |distance: f32| frustum.contains_point(Vec3::new(0.0, 0.0, -distance));
        assert!(sees(0.11) && sees(999.0));
        assert!(!sees(0.09) && !sees(1001.0) && !sees(-1.0));
    }
}
