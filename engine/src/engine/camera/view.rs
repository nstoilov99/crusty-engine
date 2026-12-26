use glam::{Mat4, Vec3};

/// The camera of one frame, as the renderer gets it. Y-up render space.
#[derive(Clone, Copy, Debug)]
pub struct CameraView {
    pub position: Vec3,
    /// World to camera.
    pub view: Mat4,
    /// Camera to clip space
    /// ([`scene_projection`](super::scene_projection)).
    pub projection: Mat4,
    /// For what turns depth into a distance; do not assume the defaults.
    pub near: f32,
    pub far: f32,
}

impl CameraView {
    pub fn view_projection(&self) -> Mat4 {
        self.projection * self.view
    }
}
