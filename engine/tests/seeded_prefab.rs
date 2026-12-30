//! With a seed, the ids that a prefab draws. Alone in its program: the seed is
//! that of all of it.

use rust_engine::engine::ecs::components::EntityGuid;
use rust_engine::engine::ecs::ComponentRegistry;
use rust_engine::engine::scene::{EntityData, Prefab};
use rust_engine::engine::utils::run_seed;

/// The next run draws the ids again that the scene was given in this one.
#[test]
fn a_prefab_gets_no_id_that_the_scene_has() {
    let mut world = hecs::World::new();
    run_seed::set(7);
    let there = world.spawn((EntityGuid::new(),));
    run_seed::set(7);
    let prefab = Prefab {
        name: "p".into(),
        description: String::new(),
        template: EntityData::new("p"),
    };
    let new = prefab.instantiate(&ComponentRegistry::engine(), &mut world);
    let id = |entity| world.get::<&EntityGuid>(entity).expect("an id").0;
    assert_ne!(id(new), id(there));
}
