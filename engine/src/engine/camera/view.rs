use glam::{Mat4, Vec2, Vec3};

/// Which camera shows which world, for what goes from one frame to the next: a
/// picture of another shot than the last one's has nothing to do with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shot {
    /// [`GameWorld::shot`](crate::engine::ecs::game_world::GameWorld::shot).
    pub world: u64,
    /// The camera's entity; `None` for the editor's own camera.
    pub camera: Option<hecs::Entity>,
}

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
    /// Moves the picture by so many render pixels, right and down. Zero is off.
    pub jitter: Vec2,
    pub shot: Shot,
}

impl CameraView {
    pub fn view_projection(&self) -> Mat4 {
        self.projection * self.view
    }

    /// The camera with its jitter in the projection, for a picture of
    /// `render_size` pixels.
    pub fn jittered(&self, jitter: Vec2, render_size: Vec2) -> Self {
        let shift = jitter * 2.0 / render_size;
        let mut projection = self.projection;
        for column in [
            &mut projection.x_axis,
            &mut projection.y_axis,
            &mut projection.z_axis,
            &mut projection.w_axis,
        ] {
            column.x += shift.x * column.w;
            column.y += shift.y * column.w;
        }
        Self {
            projection,
            jitter,
            ..*self
        }
    }
}
