use glam::{Mat4, Vec3};

mod active;
mod camera_3d;
mod projection;
mod screen;
mod view;

pub use super::math::axes::right_of;
pub use active::active_camera;
pub use camera_3d::*;
pub use projection::scene_projection;
pub use screen::{world_to_screen, OffScreen};
pub use view::{CameraView, Shot};

/// World to camera space, for a camera at `eye` that looks along `direction`,
/// which has unit length. With `eye` at zero it is the rotation in
/// [`CameraView::camera_from_relative`].
///
/// Camera space has X to the right, Y up and Z towards the viewer, as
/// [`scene_projection`] expects. The world is left-handed (X forward, Y right,
/// Z up), so glam's `look_to_rh` would mirror the picture.
pub fn view_matrix(eye: Vec3, direction: Vec3, up: Vec3) -> Mat4 {
    Mat4::from_scale(Vec3::new(1.0, 1.0, -1.0)) * Mat4::look_to_lh(eye, direction, up)
}

/// [`view_matrix`] of a camera at `eye` that looks at `target`.
pub fn look_at(eye: Vec3, target: Vec3, up: Vec3) -> Mat4 {
    view_matrix(eye, (target - eye).normalize(), up)
}
