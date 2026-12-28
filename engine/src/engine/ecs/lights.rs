use crate::engine::ecs::components::DirectionalLight;

/// The sun: the one directional light the renderer lights with and casts
/// shadows from. The first one the world has; `None` without any.
pub fn sun(world: &hecs::World) -> Option<DirectionalLight> {
    world
        .query::<&DirectionalLight>()
        .iter()
        .next()
        .map(|(_, light)| *light)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_directional_light_is_the_sun() {
        let mut world = hecs::World::new();
        assert!(sun(&world).is_none());
        world.spawn((DirectionalLight {
            shadow_enabled: true,
            ..DirectionalLight::default()
        },));
        world.spawn((DirectionalLight::default(),));
        assert!(sun(&world).is_some_and(|sun| sun.shadow_enabled));
    }
}
