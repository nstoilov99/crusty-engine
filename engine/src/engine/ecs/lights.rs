use crate::engine::ecs::components::DirectionalLight;
use crate::engine::ecs::hierarchy::NotInScene;
use crate::engine::ecs::sky::{sky, sun_path};
use hecs::Satisfies;

/// The sun: the one directional light the renderer lights with and casts
/// shadows from. The first one the world has, and one that is [`NotInScene`] only if there is
/// no other; `None` without any.
pub fn sun(world: &hecs::World) -> Option<DirectionalLight> {
    let mut suns = world.query::<(Satisfies<&NotInScene>, &DirectionalLight)>();
    let first = suns.iter().min_by_key(|(_, (stand_in, _))| *stand_in);
    first.map(|(_, (_, light))| *light)
}

/// Whether the sun can cast a shadow: by its own switch, and by the hour if the scene
/// has a sky.
pub fn sun_casts_shadows(world: &hecs::World) -> bool {
    sun(world).is_some_and(|sun| sun.shadow_enabled)
        && sky(world).is_none_or(|sky| sun_path(&sky).to_sun.z > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::components::Sky;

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
        assert!(sun_casts_shadows(&world));
        let sky = world.spawn((Sky::default(),));
        assert!(sun_casts_shadows(&world));
        world.get::<&mut Sky>(sky).expect("a sky").hour = 20.0;
        assert!(!sun_casts_shadows(&world));
    }
}
