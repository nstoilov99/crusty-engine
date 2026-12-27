use super::{scene_projection, CameraView, Shot};
use crate::engine::math::Frustum;
use glam::{Mat4, Vec2, Vec3};

/// 3D perspective camera
///
/// Uses Y-up coordinate system directly (render space).
/// No conversion needed - camera works in Vulkan-native coordinates.
/// GUI displays Z-up equivalent for user convenience.
pub struct Camera3D {
    pub position: Vec3,    // Camera position (Y-up render space)
    pub target: Vec3,      // What the camera looks at (Y-up render space)
    pub up: Vec3,          // Up direction (Vec3::Y in Y-up space)
    pub fov: f32,          // Field of view in radians
    pub aspect_ratio: f32, // Width / height
    pub near: f32,         // Near clip plane
    pub far: f32,          // Far clip plane
}

impl Camera3D {
    /// Creates a new 3D perspective camera
    ///
    /// Y-up: position is 5 units up (+Y) and 10 units back (+Z)
    pub fn new(viewport_width: f32, viewport_height: f32) -> Self {
        Self {
            // Y-up: elevated 5 units in +Y, back 10 units in +Z
            position: Vec3::new(0.0, 5.0, 10.0),
            target: Vec3::ZERO,
            up: Vec3::Y, // Y is up in render space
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

    /// Creates view matrix (world → camera space)
    ///
    /// No conversion needed - camera already uses Y-up coordinates.
    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_at_rh(self.position, self.target, self.up)
    }

    /// Camera → clip space, as [`scene_projection`] has it: Y down, depth 1 at
    /// `near` and 0 at `far`.
    pub fn projection_matrix(&self) -> Mat4 {
        scene_projection(self.fov, self.aspect_ratio, self.near, self.far)
    }

    /// Combined view-projection matrix (optimization)
    pub fn view_projection_matrix(&self) -> Mat4 {
        self.projection_matrix() * self.view_matrix()
    }

    /// What the renderer needs of it for one frame
    pub fn view(&self) -> CameraView {
        CameraView {
            position: self.position,
            view: self.view_matrix(),
            projection: self.projection_matrix(),
            near: self.near,
            far: self.far,
            jitter: Vec2::ZERO,
            shot: Shot::default(),
        }
    }

    /// What the camera sees, for culling
    pub fn frustum(&self) -> Frustum {
        Frustum::from_view_projection(self.view_projection_matrix())
    }

    /// Orbits camera around target (for editor-style controls)
    pub fn orbit(&mut self, delta_yaw: f32, delta_pitch: f32, distance: f32) {
        let offset = self.position - self.target;
        let radius = offset.length().max(0.1);
        let mut yaw = offset.z.atan2(offset.x);
        let mut pitch = (offset.y / radius).asin();
        yaw += delta_yaw;
        pitch = (pitch + delta_pitch).clamp(-1.5, 1.5);
        let new_offset = Vec3::new(
            yaw.cos() * pitch.cos() * distance,
            pitch.sin() * distance,
            yaw.sin() * pitch.cos() * distance,
        );
        self.position = self.target + new_offset;
    }

    /// Moves camera forward/backward along view direction
    pub fn dolly(&mut self, delta: f32) {
        let direction = (self.target - self.position).normalize();
        self.position += direction * delta;
        self.target += direction * delta;
    }

    /// Pans camera (moves target and position together)
    pub fn pan(&mut self, delta_x: f32, delta_y: f32) {
        let forward = (self.target - self.position).normalize();
        let right = forward.cross(self.up).normalize();
        let up = right.cross(forward);
        let offset = right * delta_x + up * delta_y;
        self.position += offset;
        self.target += offset;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frustum_ends_at_near_and_far() {
        let mut camera = Camera3D::new(1920.0, 1080.0);
        (camera.position, camera.target) = (Vec3::ZERO, Vec3::NEG_Z);
        let frustum = camera.frustum();
        let sees = |distance: f32| frustum.contains_point(Vec3::new(0.0, 0.0, -distance));
        assert!(sees(0.1001) && sees(999.999));
        assert!(!sees(0.0999) && !sees(1000.001) && !sees(-1.0));
    }
}
