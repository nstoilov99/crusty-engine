//! Integration tests for scene serialization round-trips.
//!
//! Ids, the hierarchy, and what is special about one component. That each
//! component comes back is tested for all of them in `component_files.rs`.

mod common;

use rust_engine::engine::ecs::components::*;
use rust_engine::engine::ecs::hierarchy::Parent;
use rust_engine::engine::ecs::ComponentRegistry;
use rust_engine::engine::scene::scene_serializer::spawn_subtree;
use rust_engine::engine::scene::{load_scene_from_string, serialize_scene_to_string, Prefab};

use common::{spawn_child_entity, spawn_named_entity};

fn engine() -> ComponentRegistry {
    ComponentRegistry::engine()
}

/// Reads a prefab from its text, and spawns it.
fn spawn_prefab(world: &mut hecs::World, text: &str) {
    let mut messages = Vec::new();
    let prefab = Prefab::parse(&engine(), text, &mut messages).expect("a prefab");
    assert_eq!(messages, [""; 0]);
    spawn_subtree(&engine(), world, &prefab.entities).expect("a root");
}

/// Serialize a world to RON and deserialize into a fresh world.
fn roundtrip(world: &hecs::World, root_order: &[hecs::Entity]) -> hecs::World {
    let ron_string = serialize_scene_to_string(&engine(), world, "test_scene", root_order);
    let mut new_world = hecs::World::new();
    load_scene_from_string(&engine(), &mut new_world, &ron_string, "")
        .expect("deserialize should succeed");
    new_world
}

#[test]
fn mesh_renderer_roundtrip() {
    let mut world = hecs::World::new();
    let entity = world.spawn((
        Name::new("MeshEntity"),
        EntityGuid::new(),
        Transform::default(),
        MeshRenderer {
            mesh_path: "models/cube.mesh.ron".to_string(),
            material_paths: vec![],
            mesh_index: 3,
            visible: false,
            cast_shadows: true,
            receive_shadows: false,
            ..Default::default()
        },
    ));

    let new_world = roundtrip(&world, &[entity]);
    for (_, mr) in new_world.query::<&MeshRenderer>().iter() {
        // Runtime mesh_index is not persisted; mesh_path is authoritative
        assert_eq!(mr.mesh_index, 0);
        assert_eq!(mr.mesh_path, "models/cube.mesh.ron");
        assert!(!mr.visible);
        assert!(mr.cast_shadows);
        assert!(!mr.receive_shadows);
    }
}

/// Files from before M15.2 have a bias in another unit under another name.
#[test]
fn an_old_shadow_bias_is_dropped() {
    let light = r#"(
        type: "DirectionalLight",
        direction: (0.0, 0.0, -1.0),
        color: (1.0, 1.0, 1.0),
        intensity: 1.0,
        shadow_enabled: true,
        shadow_bias: 0.005,
    )"#;
    let entity = format!(r#"(name: "Sun", components: [{light}])"#);
    let scene = format!(r#"(version: "1.0", name: "Old", entities: [{entity}])"#);
    let prefab = format!(r#"(name: "Old", description: "", template: {entity})"#);

    let mut world = hecs::World::new();
    load_scene_from_string(&engine(), &mut world, &scene, "").expect("an old scene");
    spawn_prefab(&mut world, &prefab);

    let mut lights = world.query::<&DirectionalLight>();
    let offsets: Vec<f32> = lights
        .iter()
        .map(|(_, light)| light.shadow_normal_offset)
        .collect();
    assert_eq!(
        offsets,
        [DirectionalLight::default().shadow_normal_offset; 2]
    );
}

#[test]
fn hierarchy_preserved_across_roundtrip() {
    let mut world = hecs::World::new();
    let parent = spawn_named_entity(&mut world, "Parent", 0.0, 0.0, 0.0);
    let _child = spawn_child_entity(&mut world, parent, "Child", 1.0, 0.0, 0.0);

    let new_world = roundtrip(&world, &[parent]);

    // Find the child by name
    let mut found_child = false;
    for (entity, name) in new_world.query::<&Name>().iter() {
        if name.0 == "Child" {
            assert!(
                new_world.get::<&Parent>(entity).is_ok(),
                "child should have Parent component after roundtrip"
            );
            found_child = true;
        }
    }
    assert!(found_child, "child entity should exist after roundtrip");
}

#[test]
fn guid_preserved_across_roundtrip() {
    let mut world = hecs::World::new();
    let entity = spawn_named_entity(&mut world, "GuidTest", 0.0, 0.0, 0.0);
    let original_guid = world
        .get::<&EntityGuid>(entity)
        .expect("guid should exist")
        .0;

    let new_world = roundtrip(&world, &[entity]);

    let mut found = false;
    for (_, guid) in new_world.query::<&EntityGuid>().iter() {
        if guid.0 == original_guid {
            found = true;
        }
    }
    assert!(found, "GUID should be preserved across roundtrip");
}

#[test]
fn empty_scene_roundtrip() {
    let world = hecs::World::new();
    let ron_string = serialize_scene_to_string(&engine(), &world, "empty", &[]);

    let mut new_world = hecs::World::new();
    let scene = load_scene_from_string(&engine(), &mut new_world, &ron_string, "")
        .expect("deserialize should succeed");

    assert_eq!(scene.name, "empty");
    assert!(scene.roots.is_empty());
    assert_eq!(new_world.len(), 0);
}

#[test]
fn invalid_ron_returns_error() {
    let mut world = hecs::World::new();
    let result = load_scene_from_string(&engine(), &mut world, "this is not valid RON!!!", "");
    assert!(result.is_err(), "invalid RON should return error");
}

#[test]
fn multiple_entities_roundtrip() {
    let mut world = hecs::World::new();
    let e1 = spawn_named_entity(&mut world, "A", 1.0, 0.0, 0.0);
    let e2 = spawn_named_entity(&mut world, "B", 2.0, 0.0, 0.0);
    let e3 = spawn_named_entity(&mut world, "C", 3.0, 0.0, 0.0);

    let new_world = roundtrip(&world, &[e1, e2, e3]);
    assert_eq!(new_world.len(), 3);

    // Verify names exist
    let names: Vec<String> = new_world
        .query::<&Name>()
        .iter()
        .map(|(_, n)| n.0.clone())
        .collect();
    assert!(names.contains(&"A".to_string()));
    assert!(names.contains(&"B".to_string()));
    assert!(names.contains(&"C".to_string()));
}

#[test]
fn claw_script_roundtrip() {
    use rust_engine::engine::scripting::ClawScript;

    let mut world = hecs::World::new();
    let entity = spawn_named_entity(&mut world, "Door", 0.0, 0.0, 0.0);
    let script = ClawScript::new("scripts/Door.claw", false);
    world.insert_one(entity, script).expect("insert");
    let restored = roundtrip(&world, &[entity]);
    let read = |world: &hecs::World| {
        let mut scripts = world.query::<&ClawScript>();
        let (_, s) = scripts.iter().next().expect("a script");
        (s.script().to_string(), s.enabled())
    };
    assert_eq!(read(&restored), ("scripts/Door.claw".into(), false));

    // By hand, on Windows, and without `enabled`.
    let text = r#"(type: "ClawScript", script: "scripts\\npc\\Wolf.claw")"#;
    let entity = format!(r#"(name: "Wolf", components: [{text}])"#);
    let prefab = format!(r#"(name: "Wolf", description: "", template: {entity})"#);
    let mut world = hecs::World::new();
    spawn_prefab(&mut world, &prefab);
    assert_eq!(read(&world), ("scripts/npc/Wolf.claw".into(), true));

    let scene = format!(r#"(version: "1.0", name: "t", entities: [{entity}])"#);
    let mut world = hecs::World::new();
    load_scene_from_string(&engine(), &mut world, &scene, "").expect("load");
    assert_eq!(read(&world), ("scripts/npc/Wolf.claw".into(), true));
}
