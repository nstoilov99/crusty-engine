use glam::{Mat4, Vec2, Vec3};

/// Which camera shows which world, for what goes from one frame to the next: a
/// picture of another shot than the last one's has nothing to do with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shot {
    /// The cut this shot began with
    /// ([`GameWorld::camera_cut_id`](crate::engine::ecs::game_world::GameWorld::camera_cut_id)):
    /// another number after every
    /// [`GameWorld::camera_cut`](crate::engine::ecs::game_world::GameWorld::camera_cut),
    /// whatever it is for — a new world, a camera jump, anything after which
    /// the last picture means nothing to this one.
    pub cut: u64,
    /// The camera's entity; `None` for the editor's own camera.
    pub camera: Option<hecs::Entity>,
}

/// The camera of one frame, as the renderer gets it. Y-up render space.
#[derive(Clone, Copy, Debug)]
pub struct CameraView {
    pub position: Vec3,
    /// World to camera.
    pub view: Mat4,
    /// Camera to clip space, without the jitter
    /// ([`scene_projection`](super::scene_projection)).
    pub projection: Mat4,
    /// For what turns depth into a distance; do not assume the defaults.
    pub near: f32,
    pub far: f32,
    /// Moves the picture by so many render pixels, right and down. Zero is off.
    /// The renderer puts it in the projection; `projection` itself has none.
    pub jitter: Vec2,
    pub shot: Shot,
}

impl CameraView {
    pub fn view_projection(&self) -> Mat4 {
        self.projection * self.view
    }

    /// `projection` with `jitter` in it, for a picture of `render_size` pixels.
    /// `jitter` rather than the camera's own, because the last frame's camera
    /// gets this frame's.
    pub fn jittered_projection(&self, jitter: Vec2, render_size: Vec2) -> Mat4 {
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
        projection
    }
}
