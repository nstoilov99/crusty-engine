//! Integration tests for play mode snapshot/restore.
//!
//! These tests are gated behind `#[cfg(feature = "editor")]` because
//! play_mode.rs lives under the editor module which requires the editor feature.
//!
//! Run with: `cargo test --features editor --test play_mode`
#![cfg(feature = "editor")]

use game_shared::terrain::{Sector, Terrain};
use rust_engine::engine::assets::asset_source::AssetFiles;
use rust_engine::engine::ecs::components::*;
use rust_engine::engine::ecs::game_world::GameWorld;
use rust_engine::engine::ecs::hierarchy::{set_parent, Parent};
use rust_engine::engine::ecs::ComponentRegistry;
use rust_engine::engine::editor::document::{Roots, SceneDocument};
use rust_engine::engine::editor::play_mode::PlayModeSnapshot;
use rust_engine::engine::editor::Selection;
use rust_engine::engine::physics::{rebuild_bodies_from_world, Collider, PhysicsWorld, RigidBody};

/// Helper: set up a game world with some entities for testing.
fn setup_test_world() -> (GameWorld, Vec<hecs::Entity>) {
    let mut game_world = GameWorld::new();

    let parent = game_world.spawn((
        Name::new("Parent"),
        Transform::new(glam::Vec3::new(1.0, 2.0, 3.0)),
    ));

    let child = game_world.spawn((Name::new("Child"), Transform::new(glam::Vec3::Y)));
    set_parent(game_world.hecs_mut(), child, parent);

    let physics_entity = game_world.spawn((
        Name::new("PhysBox"),
        Transform::new(glam::Vec3::new(0.0, 0.0, 5.0)),
        RigidBody::dynamic(),
        Collider::cuboid(0.5, 0.5, 0.5),
    ));

    (game_world, vec![parent, physics_entity])
}

/// Play, and Stop: the scene as it was, in the same world.
fn play_and_stop(
    game_world: &mut GameWorld,
    roots: &mut Roots,
    selection: &mut Selection,
    playing: impl FnOnce(&mut SceneDocument),
) {
    let registry = ComponentRegistry::engine();
    let mut doc = SceneDocument {
        registry: &registry,
        world: game_world.hecs_mut(),
        roots,
        files: &AssetFiles::game(),
        path: "",
    };
    let snapshot = PlayModeSnapshot::take(&mut doc, "s", selection);
    playing(&mut doc);
    let scene = snapshot
        .read(&registry, &AssetFiles::game())
        .expect("reads");
    snapshot.restore(scene, &mut doc, selection);
}

fn names(world: &hecs::World, entities: &[hecs::Entity]) -> Vec<String> {
    let name = |&entity: &hecs::Entity| world.get::<&Name>(entity).expect("named").0.clone();
    entities.iter().map(name).collect()
}

fn find(world: &hecs::World, wanted: &str) -> hecs::Entity {
    let mut query = world.query::<&Name>();
    let found = query.iter().find(|(_, name)| name.0 == wanted);
    found.map(|(entity, _)| entity).expect(wanted)
}

#[test]
fn stop_brings_back_what_the_game_changed() {
    let (mut game_world, roots) = setup_test_world();
    let mut roots = Roots::new(roots);
    let before = game_world.hecs().len();
    play_and_stop(&mut game_world, &mut roots, &mut Selection::new(), |doc| {
        let parent = find(doc.world, "Parent");
        doc.world.get::<&mut Transform>(parent).unwrap().position.x = 50.0;
        doc.remove(find(doc.world, "PhysBox"));
        doc.world.spawn((Name::new("Bullet"),));
    });
    let world = game_world.hecs();
    assert_eq!(world.len(), before);
    assert_eq!(names(world, roots.order()), ["Parent", "PhysBox"]);
    let parent = find(world, "Parent");
    let position = world.get::<&Transform>(parent).unwrap().position;
    assert_eq!(position, glam::Vec3::new(1.0, 2.0, 3.0));
    let child = find(world, "Child");
    assert_eq!(world.get::<&Parent>(child).unwrap().0, parent);
}

/// What was sculpted before Play is neither in the text that is kept nor in a file.
#[test]
fn stop_leaves_the_ground_as_it_is() {
    let (mut game_world, roots) = setup_test_world();
    let mut roots = Roots::new(roots);
    let mut heights = Terrain::default();
    heights.insert(glam::IVec2::ZERO, Sector::new("", |_, _| 2.0));
    roots.ground_mut().loaded(&heights, &[]);
    play_and_stop(&mut game_world, &mut roots, &mut Selection::new(), |_| {});
    assert_eq!(roots.ground().heights(), &heights);
}

/// The world-population helper registers the bodies, at every content moment. This
/// test walks that sequence and also pins the idempotence the helper relies on:
/// running the rebuild twice must not double the bodies.
#[test]
fn restore_then_rebuild_registers_bodies_exactly_once() {
    let (mut game_world, roots) = setup_test_world();
    let mut roots = Roots::new(roots);
    play_and_stop(&mut game_world, &mut roots, &mut Selection::new(), |_| {});

    let mut physics = PhysicsWorld::new();
    for _ in 0..2 {
        rebuild_bodies_from_world(&mut physics, game_world.hecs_mut());
        assert_eq!(physics.rigid_body_set.len(), 1, "the one of PhysBox");
    }
}

#[test]
fn everything_selected_is_selected_again_after_play() {
    let (mut game_world, order) = setup_test_world();
    let mut roots = Roots::new(order.clone());
    let mut selection = Selection::new();
    selection.select(order[1]);
    selection.add(find(game_world.hecs(), "Child"));
    selection.add(order[0]);
    play_and_stop(&mut game_world, &mut roots, &mut selection, |doc| {
        doc.remove(order[0]);
    });
    let world = game_world.hecs();
    assert_eq!(selection.primary(), Some(find(world, "PhysBox")));
    // As they were selected: the first that has a component is the one it is copied from.
    let order = ["PhysBox", "Child", "Parent"].map(|name| find(world, name));
    assert_eq!(selection.all(), order);

    selection.select_world();
    play_and_stop(&mut game_world, &mut roots, &mut selection, |_| {});
    assert!(selection.world_selected());
}

/// Stop asks first whether the scene can come back. When it cannot, nothing is lost,
/// and it works once the cause is gone.
#[test]
fn a_scene_that_does_not_load_stops_nothing() {
    let (mut game_world, roots) = setup_test_world();
    let mut roots = Roots::new(roots);
    let mut selection = Selection::new();
    let registry = ComponentRegistry::engine();
    let mut doc = SceneDocument {
        registry: &registry,
        world: game_world.hecs_mut(),
        roots: &mut roots,
        files: &AssetFiles::game(),
        path: "",
    };
    let mut snapshot = PlayModeSnapshot::take(&mut doc, "s", &selection);
    doc.remove(find(doc.world, "PhysBox"));
    let good = std::mem::replace(&mut snapshot.scene_data, "(name: ".to_string());
    assert!(snapshot.read(&registry, &AssetFiles::game()).is_err());
    assert_eq!(doc.world.len(), 2, "the game goes on");

    snapshot.scene_data = good;
    let scene = snapshot
        .read(&registry, &AssetFiles::game())
        .expect("reads now");
    snapshot.restore(scene, &mut doc, &mut selection);
    assert_eq!(names(doc.world, doc.roots.order()), ["Parent", "PhysBox"]);
}
