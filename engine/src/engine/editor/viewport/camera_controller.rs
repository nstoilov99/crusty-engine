//! Editor camera with Unreal-style viewport controls
//!
//! Supports multiple control modes:
//! - Fly: RMB + WASD/QE for movement, mouse for look
//! - Orbit: Alt + LMB around target/selection
//! - Pan: MMB or LMB+RMB
//! - Dolly: Scroll wheel

use glam::{DVec3, Mat4, Quat, Vec2, Vec3};
use winit::event::MouseButton;

use super::ViewportSettings;
use crate::engine::camera::{right_of, scene_projection, view_matrix, CameraView};
use crate::engine::input::action::KeyCode;
use crate::engine::input::InputManager;
use crate::engine::math::WorldRay;

/// The scroll wheel brings the camera no closer to what it looks at, in metres, but
/// pushes that ahead.
const CLOSEST: f32 = 0.1;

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

/// Where an [`EditorCamera`] is, to go back to.
#[derive(Clone, Copy, Debug)]
pub struct CameraPose {
    position: DVec3,
    direction: Vec3,
    orbit_distance: f32,
}

impl CameraPose {
    /// That of a camera of the scene. It says nothing of what it looks at, so an orbit
    /// that follows goes around a point one metre ahead.
    pub fn of_scene_camera(position: Vec3, forward: Vec3) -> Self {
        Self {
            position: position.as_dvec3(),
            direction: forward.normalize_or(Vec3::X),
            orbit_distance: 1.0,
        }
    }

    /// At `from`, looking at `to`.
    pub fn looking_at(from: Vec3, to: Vec3) -> Self {
        Self {
            position: from.as_dvec3(),
            direction: (to - from).normalize_or(Vec3::X),
            orbit_distance: to.distance(from).max(CLOSEST),
        }
    }
}

/// Editor camera with Unreal-style controls
pub struct EditorCamera {
    /// Exact: 16 km from the origin an `f32` steps by a millimetre, and a small move
    /// would come to nothing, or make the picture jump.
    eye: DVec3,
    /// Where it looks, with unit length. Kept by itself: worked out from two places far
    /// from the origin it would jump by a pixel.
    pub direction: Vec3,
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
    /// The drag draws a box around objects, and the camera stays.
    drags_box: bool,
    /// How far the mouse went during the drag, in pixels
    drag_travel: f32,
}

impl EditorCamera {
    /// Creates a new editor camera
    pub fn new(viewport_width: f32, viewport_height: f32) -> Self {
        // 5 units up and 10 units back, looking forward at the origin
        let position = Vec3::new(-10.0, 0.0, 5.0);
        Self {
            eye: position.as_dvec3(),
            direction: -position.normalize(),
            up: Vec3::Z,
            fov: 45.0_f32.to_radians(),
            aspect_ratio: viewport_width / viewport_height,
            near: 0.1,
            far: 1000.0,
            fly_speed_multiplier: 1.0,
            mouse_sensitivity: 0.003,
            invert_y: false,
            orbit_distance: position.length(),
            current_mode: CameraControlMode::None,
            consumed_input: false,
            is_active_drag: false,
            drags_box: false,
            drag_travel: 0.0,
        }
    }

    /// Updates aspect ratio when viewport resizes
    pub fn set_viewport_size(&mut self, width: f32, height: f32) {
        if width > 0.0 && height > 0.0 {
            self.aspect_ratio = width / height;
        }
    }

    /// What it looks at and orbits around.
    pub fn target(&self) -> Vec3 {
        self.pivot().as_vec3()
    }

    fn pivot(&self) -> DVec3 {
        self.eye + (self.direction * self.orbit_distance).as_dvec3()
    }

    /// Where it is, rounded.
    pub fn position(&self) -> Vec3 {
        self.eye.as_vec3()
    }

    pub fn move_by(&mut self, by: Vec3) {
        self.eye += by.as_dvec3();
    }

    /// [`CameraView::camera_from_relative`], around [`position`](Self::position).
    pub fn camera_from_relative(&self) -> Mat4 {
        let rest = self.eye - self.position().as_dvec3();
        view_matrix(Vec3::ZERO, self.direction, self.up) * Mat4::from_translation(-rest.as_vec3())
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

    /// What the renderer needs of it for one frame
    pub fn view(&self) -> CameraView {
        CameraView {
            position: self.position(),
            camera_from_relative: self.camera_from_relative(),
            projection: self.projection_matrix(),
            near: self.near,
            far: self.far,
        }
    }

    /// The line through a point of the picture, which goes from (0, 0) at its
    /// top left to (1, 1), from the near to the far plane.
    pub fn ray_through(&self, at: Vec2) -> WorldRay {
        let clip = at * 2.0 - 1.0;
        let proj = self.projection_matrix();
        // One unit away from the camera, which looks along -Z in its space.
        let ahead = Vec3::new(clip.x / proj.x_axis.x, clip.y / proj.y_axis.y, -1.0);
        let direction = self
            .camera_from_relative()
            .inverse()
            .transform_vector3(ahead);
        WorldRay {
            origin: self.eye,
            direction,
            start: self.near,
            reach: self.far,
        }
    }

    /// Whether the drag that goes on, or ended with the last update, was one
    /// and not a click: the mouse moved more than `slack` pixels.
    pub fn has_dragged(&self, slack: f32) -> bool {
        self.drag_travel > slack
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

    /// Whether the drag draws a box: the camera stays, and the cursor is needed to see where.
    pub fn drags_box(&self) -> bool {
        self.is_active_drag && self.drags_box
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
    /// * `settings` - Normal camera speed and the multiplier for Shift in fly mode
    /// * `left_is_a_brush` - The left button alone is not for the camera
    pub fn update(
        &mut self,
        input: &InputManager,
        delta_time: f32,
        viewport_hovered: bool,
        gizmo_active: bool,
        settings: &ViewportSettings,
        left_is_a_brush: bool,
    ) -> bool {
        self.consumed_input = false;

        // Don't process if gizmo is being manipulated
        if gizmo_active {
            self.current_mode = CameraControlMode::None;
            self.is_active_drag = false;
            return false;
        }

        let rmb = input.is_mouse_pressed(MouseButton::Right);
        let alt = input.is_key_pressed(KeyCode::AltLeft) || input.is_key_pressed(KeyCode::AltRight);
        let mut lmb = input.is_mouse_pressed(MouseButton::Left);
        lmb &= !left_is_a_brush || alt || rmb;
        let mmb = input.is_mouse_pressed(MouseButton::Middle);
        let any_camera_button = rmb || lmb || mmb;

        // Track active drag state:
        // - Start drag when button pressed while viewport is hovered
        // - End drag when all buttons are released
        if viewport_hovered && any_camera_button && !self.is_active_drag {
            self.is_active_drag = true;
            let held = |[a, b]: [KeyCode; 2]| input.is_key_pressed(a) || input.is_key_pressed(b);
            self.drags_box = lmb
                && !left_is_a_brush
                && held([KeyCode::ControlLeft, KeyCode::ControlRight])
                && held([KeyCode::AltLeft, KeyCode::AltRight]);
            self.drag_travel = 0.0;
        } else {
            // The frame that lets go still belongs to the drag.
            let (dx, dy) = input.mouse_delta();
            self.drag_travel = match self.is_active_drag {
                true => self.drag_travel + dx.hypot(dy),
                false => 0.0,
            };
            self.is_active_drag &= any_camera_button;
        }

        // Only reset mode if NOT in active drag AND not hovered
        // This prevents flickering when cursor momentarily leaves a small viewport
        if !self.is_active_drag && !viewport_hovered {
            self.current_mode = CameraControlMode::None;
            return false;
        }

        if self.drags_box() {
            self.current_mode = CameraControlMode::None;
            return true;
        }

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

        let camera_speed = settings.camera_speed;
        match self.current_mode {
            CameraControlMode::Fly => {
                let shift = input.is_key_pressed(KeyCode::ShiftLeft)
                    || input.is_key_pressed(KeyCode::ShiftRight);
                let speed = if shift {
                    settings.effective_camera_speed()
                } else {
                    camera_speed
                };
                self.process_fly_mode(input, delta_time, speed);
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
        let forward = self.direction;
        let right = self.right();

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
            self.move_by(movement);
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

        // From the target to the camera, in spherical coordinates
        let target = self.pivot();
        let side = -self.direction;
        let mut yaw = side.y.atan2(side.x);
        let was = side.z.atan2(side.x.hypot(side.y));

        yaw -= dx * self.mouse_sensitivity;
        let dy = if self.invert_y { -dy } else { dy };
        let pitch = limited_pitch(was, was - dy * self.mouse_sensitivity, 1.5);

        let level = pitch.cos();
        self.stand_beside(
            target,
            Vec3::new(yaw.cos() * level, yaw.sin() * level, pitch.sin()),
        );
    }

    /// Goes to the side of `target` that `side`, which has unit length, points to.
    fn stand_beside(&mut self, target: DVec3, side: Vec3) {
        self.direction = -side;
        self.eye = target + (side * self.orbit_distance).as_dvec3();
    }

    /// Pan mode: MMB or LMB+RMB moves camera laterally
    fn process_pan_mode(&mut self, input: &InputManager, camera_speed: f32) {
        let (dx, dy) = input.mouse_delta();
        if dx == 0.0 && dy == 0.0 {
            return;
        }

        let right = self.right();
        let up = self.direction.cross(right);

        // Scale with distance and camera speed setting
        let pan_speed = 0.01 * self.orbit_distance * camera_speed;
        let offset = right * -dx * pan_speed + up * dy * pan_speed;

        self.move_by(offset);
    }

    /// LookDrag mode: LMB drag moves forward/back and rotates
    fn process_look_drag_mode(&mut self, input: &InputManager, delta_time: f32, camera_speed: f32) {
        let (dx, dy) = input.mouse_delta();
        if dx == 0.0 && dy == 0.0 {
            return;
        }

        // Y movement: forward/backward
        let move_speed = camera_speed * self.fly_speed_multiplier * delta_time * 20.0;
        self.move_by(self.direction * -dy * move_speed * 0.1);

        // X movement: rotate (yaw only)
        self.rotate_view(-dx * self.mouse_sensitivity * 0.5, 0.0);
    }

    /// Dolly: scroll wheel moves camera forward/backward
    fn process_dolly(&mut self, input: &InputManager) {
        let scroll = input.scroll_delta();
        if scroll == 0.0 {
            return;
        }

        let dolly_amount = scroll * self.orbit_distance * 0.1;

        self.move_by(self.direction * dolly_amount);
        self.orbit_distance = (self.orbit_distance - dolly_amount).max(CLOSEST);
    }

    /// Focus camera on a target position
    ///
    /// # Arguments
    /// * `center` - World position to focus on
    /// * `bounds_radius` - Approximate radius of the object to frame
    pub fn focus_on(&mut self, center: Vec3, bounds_radius: f32) {
        self.orbit_distance = (bounds_radius * 2.5).max(2.0); // Fit in view with margin
        self.stand_beside(center.as_dvec3(), -self.direction);
    }

    pub fn pose(&self) -> CameraPose {
        CameraPose {
            position: self.eye,
            direction: self.direction,
            orbit_distance: self.orbit_distance,
        }
    }

    pub fn set_pose(&mut self, pose: CameraPose) {
        self.eye = pose.position;
        self.direction = pose.direction;
        self.orbit_distance = pose.orbit_distance;
    }

    pub fn look_at(&mut self, from: Vec3, target: Vec3) {
        self.set_pose(CameraPose::looking_at(from, target));
    }

    /// Look at the target from the side that `axis`, a world axis, points to,
    /// from as far away as now.
    pub fn look_from(&mut self, axis: Vec3) {
        self.stand_beside(self.pivot(), self.side_of(axis));
    }

    /// Whether [`look_from`](Self::look_from) would leave the camera about
    /// where it is.
    pub fn is_looking_from(&self, axis: Vec3) -> bool {
        self.side_of(axis).distance(-self.direction) < 0.045
    }

    /// Where [`look_from`](Self::look_from) goes, from the target.
    fn side_of(&self, axis: Vec3) -> Vec3 {
        if axis.z.abs() <= 0.5 {
            return axis;
        }
        // Straight down there is no telling which way is up on screen. Lean
        // back a little from the world axis that is up now.
        let forward = self.direction;
        let heading = if forward.x.abs() >= forward.y.abs() {
            Vec3::X * forward.x.signum()
        } else {
            Vec3::Y * forward.y.signum()
        };
        (axis - heading * 0.01).normalize()
    }

    /// Rotate the camera view direction. A positive yaw turns left, which is
    /// against the left-handed axes, and a positive pitch looks up.
    fn rotate_view(&mut self, yaw: f32, pitch: f32) {
        let direction = Quat::from_axis_angle(self.up, -yaw) * self.direction;

        // Never past vertical: the picture would turn over.
        const STEEPEST: f32 = 1.43;
        let height = direction.dot(self.up);
        let level = direction - self.up * height;
        let was = height.atan2(level.length());
        let pitch = limited_pitch(was, was + pitch, STEEPEST);
        let heading = level.try_normalize().unwrap_or(Vec3::X);
        self.direction = (heading * pitch.cos() + self.up * pitch.sin()).normalize();
    }

    /// Get the right direction (normalized)
    pub fn right(&self) -> Vec3 {
        right_of(self.direction, self.up)
    }
}

/// `to`, within `limit` of level. An angle steeper than that, which a view from
/// the top is, may stay but not get steeper.
fn limited_pitch(from: f32, to: f32, limit: f32) -> f32 {
    let limit = limit.max(from.abs());
    to.clamp(-limit, limit)
}

#[cfg(test)]
mod tests {
    use super::ViewportSettings;
    use super::*;
    use crate::engine::camera::world_to_screen;

    #[test]
    fn looking_from_an_axis_keeps_the_target_and_the_distance() {
        for axis in [Vec3::X, Vec3::Y, Vec3::Z]
            .into_iter()
            .flat_map(|a| [a, -a])
        {
            let mut camera = EditorCamera::new(800.0, 600.0);
            let target = Vec3::new(3.0, 4.0, 1.0);
            camera.look_at(camera.position(), target);
            let distance = camera.position().distance(target);
            camera.look_from(axis);
            assert!(camera.target().distance(target) < 1e-4);
            assert!(camera.direction.dot(-axis) > 0.9999, "from {axis}");
            let now = camera.position().distance(target);
            assert!((now - distance).abs() < 1e-4);
            assert!(camera.camera_from_relative().is_finite());
        }
    }

    #[test]
    fn the_view_follows_the_mouse() {
        let moved = |x, y, look_drag| {
            let mut camera = EditorCamera::new(800.0, 600.0);
            let (forward, right) = (camera.direction, camera.right());
            let mut input = InputManager::new();
            input.handle_mouse_move(0.0, 0.0);
            input.clear_transient_state();
            input.handle_mouse_move(x, y);
            if look_drag {
                camera.process_look_drag_mode(&input, 0.0, 1.0);
            } else {
                camera.process_fly_mode(&input, 0.0, 1.0);
            }
            let now = camera.direction;
            (now.dot(right), now.z - forward.z)
        };
        assert!(moved(20.0, 0.0, false).0 > 0.01, "right");
        assert!(moved(-20.0, 0.0, false).0 < -0.01, "left");
        assert!(moved(0.0, 20.0, false).1 < -0.01, "down");
        assert!(moved(0.0, -20.0, false).1 > 0.01, "up");
        assert!(moved(20.0, 0.0, true).0 > 0.01, "right, with LMB");
    }

    /// The mouse goes one pixel in each frame, which is less than the step of a position
    /// 16 km from the origin. The picture goes along in each, and does not wait and jump.
    #[test]
    fn small_moves_look_the_same_16_km_away() {
        type Mode = fn(&mut EditorCamera, &InputManager);
        let seen = |place: Vec3, mode: Mode| -> Vec<Vec2> {
            let mut camera = EditorCamera::new(800.0, 600.0);
            camera.look_at(Vec3::X * -0.125, Vec3::ZERO);
            camera.move_by(place);
            let mut input = InputManager::new();
            input.handle_mouse_move(0.0, 0.0);
            let frame = |i: i32| {
                input.clear_transient_state();
                input.handle_mouse_move(i as _, 0.0);
                mode(&mut camera, &input);
                // Another tab and back.
                let pose = camera.pose();
                camera.look_at(Vec3::ZERO, Vec3::X);
                camera.set_pose(pose);
                let picture = [0.0, 0.0, 800.0, 600.0];
                world_to_screen(&camera.view(), place, picture)
                    .expect("in view")
                    .into()
            };
            (1..=60).map(frame).collect()
        };
        let far = Vec3::new(16_000.0, 16_000.0, 0.0);
        let modes: [(&str, Mode); 2] = [
            ("orbit", |camera, input| camera.process_orbit_mode(input)),
            ("pan", |camera, input| camera.process_pan_mode(input, 0.1)),
        ];
        for (what, mode) in modes {
            let (home, far) = (seen(Vec3::ZERO, mode), seen(far, mode));
            for (i, (home, far)) in home.iter().zip(&far).enumerate() {
                assert!(home.distance(*far) < 0.05, "{what} {i}: {home} and {far}");
            }
            let went = home[0].distance(home[59]);
            assert!((went > 20.0) == (what == "pan"), "{what}: {went} pixels");
        }
    }

    #[test]
    fn an_orbit_after_the_scenes_camera_goes_around_what_is_close() {
        let mut camera = EditorCamera::new(800.0, 600.0);
        camera.focus_on(Vec3::X * 500.0, 100.0);
        camera.set_pose(CameraPose::of_scene_camera(Vec3::Z, Vec3::Y));
        assert_eq!(camera.target(), Vec3::new(0.0, 1.0, 1.0));
    }

    #[test]
    fn shift_multiplies_fly_speed_without_changing_normal_speed() {
        use winit::event::ElementState::Pressed;
        use winit::keyboard::KeyCode as Key;
        let settings = ViewportSettings::default();
        let flown = |shift| {
            let mut camera = EditorCamera::new(800.0, 600.0);
            let mut input = InputManager::new();
            input.handle_mouse_button(MouseButton::Right, Pressed);
            input.handle_keyboard(Some(Key::KeyW), Pressed);
            if let Some(key) = shift {
                input.handle_keyboard(Some(key), Pressed);
            }
            let start = camera.position();
            camera.update(&input, 0.1, true, false, &settings, false);
            camera.position().distance(start)
        };
        let normal = flown(None);
        assert!(normal > 0.0);
        for shift in [Key::ShiftLeft, Key::ShiftRight] {
            assert!((flown(Some(shift)) - normal * 4.0).abs() < 1e-4);
        }
    }

    #[test]
    fn a_drag_with_ctrl_and_alt_draws_a_box_and_leaves_the_camera() {
        use winit::event::ElementState;
        use winit::keyboard::KeyCode as Key;
        for (keys, drags_box) in [
            (&[Key::ControlLeft, Key::AltLeft][..], true),
            (&[Key::AltLeft][..], false),
        ] {
            let mut camera = EditorCamera::new(800.0, 600.0);
            let mut input = InputManager::new();
            input.handle_mouse_move(0.0, 0.0);
            for key in keys {
                input.handle_keyboard(Some(*key), ElementState::Pressed);
            }
            let left = MouseButton::Left;
            input.handle_mouse_button(left, ElementState::Pressed);
            let before = camera.position();
            for i in 1..5 {
                input.clear_transient_state();
                input.handle_mouse_move(10.0 * i as f32, 0.0);
                camera.update(
                    &input,
                    0.016,
                    true,
                    false,
                    &ViewportSettings::default(),
                    false,
                );
                assert!(camera.is_active_drag());
                assert_eq!(camera.drags_box(), drags_box);
            }
            assert_eq!(camera.position() == before, drags_box);
            input.handle_mouse_button(left, ElementState::Released);
            camera.update(
                &input,
                0.016,
                true,
                false,
                &ViewportSettings::default(),
                false,
            );
            assert!(!camera.drags_box());
        }
    }

    #[test]
    fn a_brush_has_the_left_button_for_itself() {
        use winit::event::ElementState;
        use winit::keyboard::KeyCode as Key;
        for (keys, is_brush, is_camera) in [
            (&[][..], false, true),
            (&[][..], true, false),
            (&[Key::ShiftLeft][..], true, false),
            (&[Key::ControlLeft][..], true, false),
            (&[Key::AltLeft][..], true, true),
        ] {
            let mut camera = EditorCamera::new(800.0, 600.0);
            let mut input = InputManager::new();
            input.handle_mouse_move(0.0, 0.0);
            for key in keys {
                input.handle_keyboard(Some(*key), ElementState::Pressed);
            }
            input.handle_mouse_button(MouseButton::Left, ElementState::Pressed);
            let before = (camera.position(), camera.right());
            for i in 1..5 {
                input.clear_transient_state();
                input.handle_mouse_move(10.0 * i as f32, 0.0);
                camera.update(
                    &input,
                    0.016,
                    true,
                    false,
                    &ViewportSettings::default(),
                    is_brush,
                );
                assert_eq!(camera.is_active_drag(), is_camera, "{keys:?}");
            }
            let after = (camera.position(), camera.right());
            assert_eq!(before != after, is_camera, "{keys:?}");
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
        assert!(camera.direction.z > 0.0, "and pitches up past level");
        for _ in 0..200 {
            camera.rotate_view(0.0, 0.01);
        }
        let up = camera.direction.z;
        assert!((0.98..0.995).contains(&up), "but not over the top: {up}");
    }

    #[test]
    fn no_step_goes_over_a_pole() {
        for pole in [Vec3::Z, Vec3::NEG_Z] {
            let mut camera = EditorCamera::new(800.0, 600.0);
            camera.look_from(pole);
            let right = camera.right();
            camera.rotate_view(0.0, camera.direction.z * 0.03);
            assert!(camera.right().dot(right) > 0.99, "from {pole}");
        }
    }

    #[test]
    fn an_orbit_goes_on_from_the_top() {
        let mut camera = EditorCamera::new(800.0, 600.0);
        camera.look_from(Vec3::Z);
        let before = camera.direction;
        let mut input = InputManager::new();
        input.handle_mouse_move(0.0, 0.0);
        input.clear_transient_state();
        input.handle_mouse_move(0.0, -1.0);
        camera.process_orbit_mode(&input);
        let turned = camera.direction.angle_between(before);
        assert!(turned < 2.0 * camera.mouse_sensitivity, "{turned}");
    }

    #[test]
    fn a_view_from_the_top_has_an_up_far_from_the_origin() {
        let mut camera = EditorCamera::new(800.0, 600.0);
        let target = Vec3::new(100_000.0, 0.0, 0.0);
        camera.look_at(target - Vec3::X * 0.25, target);
        camera.look_from(Vec3::Z);
        assert!(camera.camera_from_relative().is_finite());
        for side in [Vec3::Z, Vec3::NEG_Z] {
            camera.look_from(side);
            assert!(camera.is_looking_from(side), "there already: {side}");
            assert!(!camera.is_looking_from(-side), "not there: {side}");
        }
    }
}
