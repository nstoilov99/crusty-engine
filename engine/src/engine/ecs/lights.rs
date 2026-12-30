use crate::engine::ecs::components::DirectionalLight;
use crate::engine::ecs::hierarchy::{is_editor_visible, NotInScene};
use crate::engine::ecs::sky::{sky, sun_path};
use hecs::Satisfies;

/// The sun: the one directional light the renderer lights with and casts
/// shadows from. The first one the world has, and one that is [`NotInScene`] only if there is
/// no other; `None` without any that the editor shows.
pub fn sun(world: &hecs::World) -> Option<DirectionalLight> {
    let mut suns = world.query::<(Satisfies<&NotInScene>, &DirectionalLight)>();
    let shown = suns.iter().filter(|(it, _)| is_editor_visible(world, *it));
    let first = shown.min_by_key(|(_, (stand_in, _))| *stand_in);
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
    use crate::engine::ecs::components::{EditorHidden, Sky};
    use crate::engine::ecs::hierarchy::set_parent;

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

    /// Itself, or something that it is below. What only stands in comes in its place.
    #[test]
    fn a_hidden_sun_or_sky_gives_no_light() {
        let mut world = hecs::World::new();
        let group = world.spawn(());
        let sun_of = |intensity| DirectionalLight {
            intensity,
            ..DirectionalLight::default()
        };
        let own = world.spawn((sun_of(1.0),));
        let sky_of = |hour| Sky {
            hour,
            ..Sky::default()
        };
        let own_sky = world.spawn((sky_of(1.0),));
        assert!(set_parent(&mut world, own, group) && set_parent(&mut world, own_sky, group));
        let seen = |world: &hecs::World| {
            let sun = sun(world).map(|it| it.intensity);
            (sun, sky(world).map(|it| it.hour))
        };
        assert_eq!(seen(&world), (Some(1.0), Some(1.0)));
        world.insert_one(own_sky, EditorHidden).expect("there");
        assert_eq!(seen(&world), (Some(1.0), None));
        world.insert_one(group, EditorHidden).expect("there");
        assert_eq!(seen(&world), (None, None));
        world.spawn((NotInScene, sun_of(2.0)));
        world.spawn((NotInScene, sky_of(2.0)));
        assert_eq!(seen(&world), (Some(2.0), Some(2.0)));
        let _ = world.remove_one::<EditorHidden>(group);
        assert_eq!(seen(&world), (Some(1.0), None));
    }
}
