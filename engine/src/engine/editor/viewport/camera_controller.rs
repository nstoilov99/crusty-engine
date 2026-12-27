//! Editor camera with Unreal-style viewport controls
//!
//! Supports multiple control modes:
//! - Fly: RMB + WASD/QE for movement, mouse for look
//! - Orbit: Alt + LMB around target/selection
//! - Pan: MMB or LMB+RMB
//! - Dolly: Scroll wheel

use glam::{Mat4, Quat, Vec2, Vec3};
use winit::event::MouseButton;

use crate::engine::camera::{look_at, right_of, scene_projection, CameraView, Shot};
use crate::engine::input::action::KeyCode;
use crate::engine::input::InputManager;

/// Camera control mode based on input combination
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CameraControlMode {
    #[default]
    None,
    /// RMB held: WASD/QE movement + mouse look
    Fly,
    /// Alt+LMB: Orbit around target
    Orbit,
    /// MMB or LMB+RMB: Pan camera
    Pan,
    /// LMB drag: Move forward/back + rotate left/right
    LookDrag,
}

/// Editor camera with Unreal-style controls
pub struct EditorCamera {
    /// Camera position
    pub position: Vec3,
    /// What the camera looks at / orbits around
    pub target: Vec3,
    /// Up direction (always Z)
    pub up: Vec3,
    /// Field of view in radians
    pub fov: f32,
    /// Viewport aspect ratio (width / height)
    pub aspect_ratio: f32,
    /// Near clip plane
    pub near: f32,
    /// Far clip plane
    pub far: f32,

    // Control settings
    /// Fly speed multiplier (adjusted via scroll while RMB held)
    pub fly_speed_multiplier: f32,
    /// Mouse sensitivity for rotation
    pub mouse_sensitivity: f32,
    /// Invert vertical look (mouse up looks down)
    pub invert_y: bool,
    /// Distance from camera to orbit target
    orbit_distance: f32,

    // Input state tracking
    current_mode: CameraControlMode,
    /// Track if we consumed input this frame
    consumed_input: bool,
    /// Whether we're in an active drag operation (started in viewport, button still held)
    is_active_drag: bool,
}

impl EditorCamera {
    /// Creates a new editor camera
    pub fn new(viewport_width: f32, viewport_height: f32) -> Self {
        Self {
            // 5 units up and 10 units back, looking forward at the origin
            position: Vec3::new(-10.0, 0.0, 5.0),
            target: Vec3::ZERO,
            up: Vec3::Z,
            fov: 45.0_f32.to_radians(),
            aspect_ratio: viewport_width / viewport_height,
            near: 0.1,
            far: 1000.0,
            fly_speed_multiplier: 1.0,
            mouse_sensitivity: 0.003,
            invert_y: false,
            orbit_distance: 10.0,
            current_mode: CameraControlMode::None,
            consumed_input: false,
            is_active_drag: false,
        }
    }

    /// Updates aspect ratio when viewport resizes
    pub fn set_viewport_size(&mut self, width: f32, height: f32) {
        if width > 0.0 && height > 0.0 {
            self.aspect_ratio = width / height;
        }
    }

    /// Creates view matrix (world → camera space)
    pub fn view_matrix(&self) -> Mat4 {
        look_at(self.position, self.target, self.up)
    }

    /// Camera → clip space, as [`scene_projection`] has it: Y down, depth 1 at
    /// `near` and 0 at `far`.
    pub fn projection_matrix(&self) -> Mat4 {
        scene_projection(self.fov, self.aspect_ratio, self.near, self.far)
    }

    /// Creates projection matrix for the transform gizmo (no Y-flip, depth not
    /// reversed).
    ///
    /// The gizmo library uses OpenGL-style conventions where Y increases
    /// upward. It draws over the picture and never meets the depth buffer.
    /// Use this for gizmo rendering, NOT for Vulkan rendering.
    pub fn projection_matrix_for_gizmo(&self) -> Mat4 {
        // Standard perspective projection without Vulkan Y-flip
        Mat4::perspective_rh(self.fov, self.aspect_ratio, self.near, self.far)
    }

    /// Combined view-projection matrix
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

    /// Returns the current control mode
    pub fn current_mode(&self) -> CameraControlMode {
        self.current_mode
    }

    /// Returns true if camera consumed input this frame
    pub fn consumed_input(&self) -> bool {
        self.consumed_input
    }

    /// Returns true if camera is in an active drag operation
    ///
    /// A drag is active from when a mouse button is pressed while viewport is hovered
    /// until all mouse buttons are released. This prevents mode flickering when the
    /// cursor momentarily leaves a small viewport during camera movement.
    pub fn is_active_drag(&self) -> bool {
        self.is_active_drag
    }

    /// Resets the active drag state
    ///
    /// Call this when the window loses focus or when the viewport becomes unusable
    /// (e.g., resized too small) to ensure cursor lock state stays synchronized.
    pub fn reset_active_drag(&mut self) {
        self.is_active_drag = false;
        self.current_mode = CameraControlMode::None;
    }

    /// Process input and update camera. Returns true if camera consumed input.
    ///
    /// # Arguments
    /// * `input` - Input manager with current input state
    /// * `delta_time` - Time since last frame in seconds
    /// * `viewport_hovered` - Whether mouse is over the viewport
    /// * `gizmo_active` - Whether gizmo is currently being manipulated
    /// * `camera_speed` - Camera speed from viewport settings (overrides internal fly_speed)
    pub fn update(
        &mut self,
        input: &InputManager,
        delta_time: f32,
        viewport_hovered: bool,
        gizmo_active: bool,
        camera_speed: f32,
    ) -> bool {
        self.consumed_input = false;

        // Don't process if gizmo is being manipulated
        if gizmo_active {
            self.current_mode = CameraControlMode::None;
            self.is_active_drag = false;
            return false;
        }

        let rmb = input.is_mouse_pressed(MouseButton::Right);
        let lmb = input.is_mouse_pressed(MouseButton::Left);
        let mmb = input.is_mouse_pressed(MouseButton::Middle);
        let any_camera_button = rmb || lmb || mmb;

        // Track active drag state:
        // - Start drag when button pressed while viewport is hovered
        // - End drag when all buttons are released
        if viewport_hovered && any_camera_button && !self.is_active_drag {
            self.is_active_drag = true;
        } else if !any_camera_button {
            self.is_active_drag = false;
        }

        // Only reset mode if NOT in active drag AND not hovered
        // This prevents flickering when cursor momentarily leaves a small viewport
        if !self.is_active_drag && !viewport_hovered {
            self.current_mode = CameraControlMode::None;
            return false;
        }

        let alt = input.is_key_pressed(KeyCode::AltLeft) || input.is_key_pressed(KeyCode::AltRight);

        // Determine control mode based on input combination
        let new_mode = if rmb && lmb {
            CameraControlMode::Pan
        } else if rmb {
            CameraControlMode::Fly
        } else if alt && lmb {
            CameraControlMode::Orbit
        } else if mmb {
            CameraControlMode::Pan
        } else if lmb {
            CameraControlMode::LookDrag
        } else {
            CameraControlMode::None
        };

        self.current_mode = new_mode;

        match self.current_mode {
            CameraControlMode::Fly => {
                self.process_fly_mode(input, delta_time, camera_speed);
                self.consumed_input = true;
            }
            CameraControlMode::Orbit => {
                self.process_orbit_mode(input);
                self.consumed_input = true;
            }
            CameraControlMode::Pan => {
                self.process_pan_mode(input, camera_speed);
                self.consumed_input = true;
            }
            CameraControlMode::LookDrag => {
                self.process_look_drag_mode(input, delta_time, camera_speed);
                self.consumed_input = true;
            }
            CameraControlMode::None => {
                // Handle scroll dolly even when no button held
                if viewport_hovered && input.scroll_delta().abs() > 0.0 {
                    self.process_dolly(input);
                    self.consumed_input = true;
                }
            }
        }

        self.consumed_input
    }

    /// Fly mode: RMB + WASD/QE for movement, mouse for look
    fn process_fly_mode(&mut self, input: &InputManager, delta_time: f32, camera_speed: f32) {
        let forward = (self.target - self.position).normalize();
        let right = right_of(forward, self.up);

        // Use camera_speed from viewport settings, scaled by multiplier (scroll adjustment)
        let speed = camera_speed * self.fly_speed_multiplier * delta_time * 10.0;

        // WASD + QE movement
        let mut movement = Vec3::ZERO;
        if input.is_key_pressed(KeyCode::KeyW) {
            movement += forward;
        }
        if input.is_key_pressed(KeyCode::KeyS) {
            movement -= forward;
        }
        if input.is_key_pressed(KeyCode::KeyA) {
            movement -= right;
        }
        if input.is_key_pressed(KeyCode::KeyD) {
            movement += right;
        }
        if input.is_key_pressed(KeyCode::KeyQ) {
            movement -= self.up;
        }
        if input.is_key_pressed(KeyCode::KeyE) {
            movement += self.up;
        }

        if movement.length_squared() > 0.0 {
            movement = movement.normalize() * speed;
            self.position += movement;
            self.target += movement;
        }

        // Mouse look
        let (dx, dy) = input.mouse_delta();
        if dx != 0.0 || dy != 0.0 {
            let dy = if self.invert_y { -dy } else { dy };
            self.rotate_view(-dx * self.mouse_sensitivity, -dy * self.mouse_sensitivity);
        }

        // Scroll to adjust fly speed
        let scroll = input.scroll_delta();
        if scroll != 0.0 {
            self.fly_speed_multiplier =
                (self.fly_speed_multiplier * (1.0 + scroll * 0.1)).clamp(0.1, 10.0);
        }
    }

    /// Orbit mode: Alt+LMB orbits around target
    fn process_orbit_mode(&mut self, input: &InputManager) {
        let (dx, dy) = input.mouse_delta();
        if dx == 0.0 && dy == 0.0 {
            return;
        }

        // Orbit around target
        let offset = self.position - self.target;
        let distance = offset.length().max(0.1);

        // Spherical coordinates
        let mut yaw = offset.y.atan2(offset.x);
        let mut pitch = (offset.z / distance).clamp(-0.999, 0.999).asin();

        yaw -= dx * self.mouse_sensitivity;
        let dy = if self.invert_y { -dy } else { dy };
        pitch = (pitch - dy * self.mouse_sensitivity).clamp(-1.5, 1.5);

        // Reconstruct position
        self.position = self.target
            + Vec3::new(
                yaw.cos() * pitch.cos() * distance,
                yaw.sin() * pitch.cos() * distance,
                pitch.sin() * distance,
            );

        self.orbit_distance = distance;
    }

    /// Pan mode: MMB or LMB+RMB moves camera laterally
    fn process_pan_mode(&mut self, input: &InputManager, camera_speed: f32) {
        let (dx, dy) = input.mouse_delta();
        if dx == 0.0 && dy == 0.0 {
            return;
        }

        let forward = (self.target - self.position).normalize();
        let right = right_of(forward, self.up);
        let up = forward.cross(right);

        // Scale with distance and camera speed setting
        let pan_speed = 0.01 * self.orbit_distance * camera_speed;
        let offset = right * -dx * pan_speed + up * dy * pan_speed;

        self.position += offset;
        self.target += offset;
    }

    /// LookDrag mode: LMB drag moves forward/back and rotates
    fn process_look_drag_mode(&mut self, input: &InputManager, delta_time: f32, camera_speed: f32) {
        let (dx, dy) = input.mouse_delta();
        if dx == 0.0 && dy == 0.0 {
            return;
        }

        // Y movement: forward/backward
        let forward = (self.target - self.position).normalize();
        let move_speed = camera_speed * self.fly_speed_multiplier * delta_time * 20.0;
        let movement = forward * -dy * move_speed * 0.1;
        self.position += movement;
        self.target += movement;

        // X movement: rotate (yaw only)
        self.rotate_view(-dx * self.mouse_sensitivity * 0.5, 0.0);
    }

    /// Dolly: scroll wheel moves camera forward/backward
    fn process_dolly(&mut self, input: &InputManager) {
        let scroll = input.scroll_delta();
        if scroll == 0.0 {
            return;
        }

        let direction = (self.target - self.position).normalize();
        let dolly_amount = scroll * self.orbit_distance * 0.1;

        self.position += direction * dolly_amount;
        self.orbit_distance = (self.target - self.position).length();
    }

    /// Focus camera on a target position
    ///
    /// # Arguments
    /// * `center` - World position to focus on
    /// * `bounds_radius` - Approximate radius of the object to frame
    pub fn focus_on(&mut self, center: Vec3, bounds_radius: f32) {
        let direction = (self.position - self.target).normalize();
        let distance = (bounds_radius * 2.5).max(2.0); // Fit in view with margin

        self.target = center;
        self.position = center + direction * distance;
        self.orbit_distance = distance;
    }

    /// Look at the target from the side that `axis`, a world axis, points to,
    /// from as far away as now.
    pub fn look_from(&mut self, axis: Vec3) {
        let mut side = axis;
        if axis.z.abs() > 0.5 {
            // Straight down there is no telling which way is up on screen. Lean
            // back a little from the world axis that is up now.
            let forward = self.forward();
            let heading = if forward.x.abs() >= forward.y.abs() {
                Vec3::X * forward.x.signum()
            } else {
                Vec3::Y * forward.y.signum()
            };
            side = (axis - heading * 0.01).normalize();
        }
        self.orbit_distance = (self.target - self.position).length();
        self.position = self.target + side * self.orbit_distance;
    }

    /// Rotate the camera view direction
    fn rotate_view(&mut self, yaw: f32, pitch: f32) {
        let direction = self.target - self.position;
        let distance = direction.length();

        // Positive turns left and up, which is against the axes: they are
        // left-handed.
        let yaw_rotation = Quat::from_rotation_z(-yaw);
        let new_dir = yaw_rotation * direction;

        // Apply pitch (around local right axis)
        let right = right_of(new_dir.normalize(), self.up);
        let pitch_rotation = Quat::from_axis_angle(right, -pitch);
        let pitched = pitch_rotation * new_dir;

        // Prevent flipping (don't let camera go past vertical). A view from the
        // top is steeper than that already, and may only get less so.
        let steepness = |dir: Vec3| dir.normalize().dot(self.up).abs();
        let allowed = steepness(pitched) < 0.99 || steepness(pitched) < steepness(new_dir);
        let final_dir = if allowed { pitched } else { new_dir };
        self.target = self.position + final_dir.normalize() * distance;
    }

    /// Get the forward direction (normalized)
    pub fn forward(&self) -> Vec3 {
        (self.target - self.position).normalize()
    }

    /// Get the right direction (normalized)
    pub fn right(&self) -> Vec3 {
        right_of(self.forward(), self.up)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looking_from_an_axis_keeps_the_target_and_the_distance() {
        for axis in [Vec3::X, Vec3::Y, Vec3::Z]
            .into_iter()
            .flat_map(|a| [a, -a])
        {
            let mut camera = EditorCamera::new(800.0, 600.0);
            camera.target = Vec3::new(3.0, 4.0, 1.0);
            let distance = (camera.target - camera.position).length();
            camera.look_from(axis);
            assert_eq!(camera.target, Vec3::new(3.0, 4.0, 1.0));
            assert!(camera.forward().dot(-axis) > 0.9999, "from {axis}");
            let now = (camera.target - camera.position).length();
            assert!((now - distance).abs() < 1e-4);
            assert!(camera.view_matrix().is_finite());
        }
    }

    #[test]
    fn a_view_from_the_top_can_be_left_again() {
        let mut camera = EditorCamera::new(800.0, 600.0);
        camera.look_from(Vec3::Z);
        // What was ahead is up on screen.
        assert!(camera.right().dot(Vec3::Y) > 0.99);

        camera.rotate_view(0.5, 0.0);
        assert!(camera.right().dot(Vec3::Y) < 0.9, "it turns in place");
        for _ in 0..200 {
            camera.rotate_view(0.0, 0.01);
        }
        assert!(camera.forward().z > 0.0, "and pitches up past level");
        for _ in 0..200 {
            camera.rotate_view(0.0, 0.01);
        }
        let up = camera.forward().z;
        assert!((0.98..0.99).contains(&up), "but not over the top: {up}");
    }
}
