use crate::engine::ecs::components::{Camera, Transform};

/// The camera the game looks through: the first active one.
pub fn active_camera(world: &hecs::World) -> Option<hecs::Entity> {
    let mut cameras = world.query::<(&Transform, &Camera)>();
    let found = cameras.iter().find(|(_, (_, camera))| camera.active);
    found.map(|(entity, _)| entity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_active_camera_is_the_one_in_use() {
        let mut world = hecs::World::new();
        let off = Camera {
            active: false,
            ..Camera::default()
        };
        world.spawn((Transform::default(), off));
        assert_eq!(active_camera(&world), None);
        let first = world.spawn((Transform::default(), Camera::default()));
        world.spawn((Transform::default(), Camera::default()));
        assert_eq!(active_camera(&world), Some(first));
    }
}
