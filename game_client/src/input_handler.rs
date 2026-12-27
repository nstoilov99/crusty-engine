//! Input handling for camera controls, debug views, and hotkeys
//!
//! Uses table-driven approach to reduce code duplication.
//! Updated for winit 0.30 - uses KeyCode instead of VirtualKeyCode.

use glam::Vec3;
use rust_engine::engine::camera::right_of;
use rust_engine::engine::input::action::KeyCode;
use rust_engine::engine::rendering::rendering_3d::deferred_renderer::DebugView;
use rust_engine::InputManager;
use rust_engine::Renderer;

/// Handle camera movement with WASD + Space/Shift
///
/// Uses table-driven approach to avoid 6 repetitive if-blocks.
#[allow(dead_code)]
pub fn handle_camera_movement(renderer: &mut Renderer, input: &InputManager, speed: f32) {
    let forward = (renderer.camera_3d.target - renderer.camera_3d.position).normalize();
    let up = Vec3::Z;
    let right = right_of(forward, up);

    // Table-driven: (key, direction multiplier)
    let movements: &[(KeyCode, Vec3)] = &[
        (KeyCode::KeyW, forward),
        (KeyCode::KeyS, -forward),
        (KeyCode::KeyA, -right),
        (KeyCode::KeyD, right),
        (KeyCode::Space, up),
        (KeyCode::ShiftLeft, -up),
    ];

    for (key, direction) in movements {
        if input.is_key_pressed(*key) {
            renderer.camera_3d.position += *direction * speed;
            renderer.camera_3d.target += *direction * speed;
        }
    }
}

/// Handle camera rotation with arrow keys
///
/// Yaw rotates around the Z axis, pitch adjusts the Z component.
/// Consolidated from 4 separate if-blocks.
#[allow(dead_code)]
pub fn handle_camera_rotation(renderer: &mut Renderer, input: &InputManager, look_speed: f32) {
    let mut yaw_delta = 0.0f32;
    let mut pitch_delta = 0.0f32;

    if input.is_key_pressed(KeyCode::ArrowLeft) {
        yaw_delta += look_speed;
    }
    if input.is_key_pressed(KeyCode::ArrowRight) {
        yaw_delta -= look_speed;
    }
    if input.is_key_pressed(KeyCode::ArrowUp) {
        pitch_delta += look_speed;
    }
    if input.is_key_pressed(KeyCode::ArrowDown) {
        pitch_delta -= look_speed;
    }

    if yaw_delta != 0.0 || pitch_delta != 0.0 {
        let direction = renderer.camera_3d.target - renderer.camera_3d.position;

        // Yaw: positive turns left
        let cos = yaw_delta.cos();
        let sin = yaw_delta.sin();
        let new_x = direction.x * cos + direction.y * sin;
        let new_y = -direction.x * sin + direction.y * cos;

        // Pitch, clamped to avoid gimbal lock
        let new_z = (direction.z + pitch_delta).clamp(-1.5, 1.5);

        renderer.camera_3d.target = renderer.camera_3d.position + Vec3::new(new_x, new_y, new_z);
    }
}

/// Handle debug view toggles (keys 0 and 2-7)
#[allow(dead_code)]
pub fn handle_debug_views(input: &InputManager, current_view: &mut DebugView) {
    let view_mappings: &[(KeyCode, DebugView, &str)] = &[
        (KeyCode::Digit0, DebugView::None, "Normal rendering"),
        (KeyCode::Digit2, DebugView::Normal, "Normal buffer"),
        (KeyCode::Digit3, DebugView::Albedo, "Albedo buffer"),
        (KeyCode::Digit4, DebugView::Material, "Material buffer"),
        (KeyCode::Digit5, DebugView::Depth, "Depth buffer"),
        (KeyCode::Digit6, DebugView::Velocity, "Velocity buffer"),
        (KeyCode::Digit7, DebugView::Occlusion, "Ambient occlusion"),
    ];

    for (key, view, name) in view_mappings {
        if input.is_key_just_pressed(*key) {
            *current_view = *view;
            println!("Debug: {}", name);
            break;
        }
    }
}

#[cfg(feature = "editor")]
pub fn handle_zoom(renderer: &mut Renderer, input: &InputManager, camera_distance: &mut f32) {
    let scroll = input.scroll_delta();
    if scroll != 0.0 {
        *camera_distance = (*camera_distance - scroll).clamp(2.0, 200.0);
        renderer.camera_3d.orbit(0.0, 0.0, *camera_distance);
    }
}
