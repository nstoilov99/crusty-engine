use super::{scene_projection, view_matrix, CameraView, Shot};
use crate::engine::math::Frustum;
use glam::{Mat4, Vec2, Vec3};

/// 3D perspective camera, in world space (X forward, Y right, Z up)
pub struct Camera3D {
    pub position: Vec3,    // Camera position
    pub direction: Vec3,   // Where it looks, with unit length
    pub up: Vec3,          // Up direction
    pub fov: f32,          // Field of view in radians
    pub aspect_ratio: f32, // Width / height
    pub near: f32,         // Near clip plane
    pub far: f32,          // Far clip plane
}

impl Camera3D {
    /// Creates a new 3D perspective camera
    ///
    /// It stands 5 units up and 10 units back, looking forward at the origin.
    pub fn new(viewport_width: f32, viewport_height: f32) -> Self {
        let position = Vec3::new(-10.0, 0.0, 5.0);
        Self {
            position,
            direction: -position.normalize(),
            up: Vec3::Z,
            fov: 45.0_f32.to_radians(),
            aspect_ratio: viewport_width / viewport_height,
            near: 0.1,
            far: 1000.0,
        }
    }

    /// Updates aspect ratio when window resizes
    pub fn set_viewport_size(&mut self, width: f32, height: f32) {
        self.aspect_ratio = width / height;
    }

    /// Puts it at `from`, looking at `to`. One that is there looks along X.
    pub fn look_at(&mut self, from: Vec3, to: Vec3) {
        self.position = from;
        self.direction = (to - from).normalize_or(Vec3::X);
    }

    /// Camera → clip space, as [`scene_projection`] has it: Y down, depth 1 at
    /// `near` and 0 at `far`.
    pub fn projection_matrix(&self) -> Mat4 {
        scene_projection(self.fov, self.aspect_ratio, self.near, self.far)
    }

    /// What the renderer needs of it for one frame
    pub fn view(&self) -> CameraView {
        CameraView {
            position: self.position,
            camera_from_relative: view_matrix(Vec3::ZERO, self.direction, self.up),
            projection: self.projection_matrix(),
            near: self.near,
            far: self.far,
            jitter: Vec2::ZERO,
            shot: Shot::default(),
        }
    }

    /// What the camera sees, relative to its position.
    pub fn relative_frustum(&self) -> Frustum {
        Frustum::from_view_projection(self.view().clip_from_relative())
    }
}

#[cfg(test)]
mod tests {
    use super::super::world_to_screen;
    use super::*;
    use glam::{Quat, Vec2};

    /// A direction that is worked out from two places a metre apart jumps there by a pixel.
    #[test]
    fn a_small_turn_moves_the_picture_the_same_16_km_away() {
        let size = [1920.0, 1080.0];
        // Where a point close by is on the screen, before a turn by 0.01 degrees and after.
        let turned = |place: Vec3| {
            let mut camera = Camera3D::new(size[0], size[1]);
            camera.position = place + Vec3::Z * 2.0;
            [0.0, 0.01f32].map(|degrees| {
                let turn = Quat::from_rotation_z((20.0 + degrees).to_radians());
                camera.direction = turn * Vec3::new(1.0, 0.0, -0.3).normalize();
                let point = place + Vec3::new(4.0, 1.0, 1.0);
                let at = world_to_screen(&camera.view(), point, [0.0, 0.0, size[0], size[1]]);
                Vec2::from(at.expect("in view"))
            })
        };
        let home = turned(Vec3::ZERO);
        let far = turned(Vec3::new(16_000.0, 16_000.0, 0.0));
        let (step, far_step) = (home[1] - home[0], far[1] - far[0]);
        assert!(step.length() > 0.1, "{step}");
        assert!(step.abs_diff_eq(far_step, 0.05), "{step} and {far_step}");
        assert!(
            home[0].abs_diff_eq(far[0], 0.05),
            "{} and {}",
            home[0],
            far[0]
        );
    }

    #[test]
    fn the_frustum_ends_at_near_and_far() {
        let mut camera = Camera3D::new(1920.0, 1080.0);
        camera.look_at(
            Vec3::new(16_000.0, -16_000.0, 30.0),
            Vec3::new(16_001.0, -16_000.0, 30.0),
        );
        let frustum = camera.relative_frustum();
        let sees = |distance: f32| frustum.contains_point(Vec3::X * distance);
        assert!(sees(0.1001) && sees(999.999));
        assert!(!sees(0.0999) && !sees(1000.001) && !sees(-1.0));
    }
}
