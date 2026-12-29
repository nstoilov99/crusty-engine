//! Scene files through loading and saving: nothing is lost or handed to
//! another entity.

use game_shared::components::OrbitCamera;
use hecs::{Entity, World};
use rust_engine::engine::ecs::components::{EntityGuid, Name};
use rust_engine::engine::ecs::hierarchy::{set_parent, MissingParent, Parent};
use rust_engine::engine::scene::{load_scene_from_string, read_scene, serialize_scene_to_string};
use std::path::Path;

fn saved(text: &str) -> String {
    let mut world = World::new();
    let scene = load_scene_from_string(&mut world, text).expect("loads");
    serialize_scene_to_string(&world, &scene.name, &scene.roots).expect("saves")
}

fn named(world: &World, name: &str) -> Entity {
    let mut names = world.query::<&Name>();
    let found = names.iter().find(|(_, n)| n.0 == name);
    found.unwrap_or_else(|| panic!("{name}")).0
}

/// Name and id of every entity, in the order of the file.
fn entities(text: &str) -> Vec<(String, Option<String>)> {
    let scene = read_scene(text, "").expect("reads");
    let entities = scene.file.entities.into_iter();
    entities.map(|e| (e.name, e.guid)).collect()
}

#[test]
fn every_committed_scene_comes_back_the_same() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../content/scenes");
    let mut scenes = 0;
    for folder in [content.clone(), content.join("bench")] {
        for file in std::fs::read_dir(folder).expect("the scenes") {
            let path = file.expect("a file").path();
            if path.extension().is_none_or(|e| e != "scene") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("read");
            // With `claw` off a script is kept as data, so all of them load.
            let once = saved(&text);
            assert_eq!(saved(&once), once, "{}", path.display());
            assert_eq!(entities(&once), entities(&text), "{}", path.display());
            assert!(!text.contains("parent_name") || once.contains("parent_guid"));
            let ids = text.matches(" guid: Some(").count();
            assert!(ids >= entities(&text).len(), "{}", path.display());
            scenes += 1;
        }
    }
    assert!(scenes >= 8);
}

const CHILD: &str = "33333333-3333-4333-8333-333333333333";
const GONE: &str = "44444444-4444-4444-8444-444444444444";

/// "Boss" is the name of a parent that is gone, and of an entity that has
/// nothing to do with it. The camera follows somebody who is gone too.
#[test]
fn what_belongs_to_nobody_stays_so() {
    let text = format!(
        r#"(version: 1, name: "s", entities: [
            (name: "Empty", components: []),
            (name: "Under", components: [(type: "Parent", parent_name: "Empty")]),
            (name: "Boss", components: []),
            (name: "Child", guid: Some("{CHILD}"), components: [
                (type: "Parent", parent_name: "Boss", parent_guid: Some("{GONE}")),
            ]),
            (name: "Camera", components: [(type: "OrbitCamera", target: Some("{GONE}"))]),
        ])"#
    );
    let mut world = World::new();
    let scene = load_scene_from_string(&mut world, &text).expect("loads");
    let names: Vec<String> = scene
        .roots
        .iter()
        .map(|&root| world.get::<&Name>(root).expect("a name").0.clone())
        .collect();
    assert_eq!(names, ["Empty", "Boss", "Child", "Camera"]);
    assert_eq!(scene.messages.len(), 1, "{:?}", scene.messages);

    let child = named(&world, "Child");
    assert!(world.get::<&MissingParent>(child).is_ok());
    let once = serialize_scene_to_string(&world, "s", &scene.roots).expect("saves");
    let order: Vec<String> = entities(&once).into_iter().map(|(name, _)| name).collect();
    assert_eq!(order, ["Empty", "Under", "Boss", "Child", "Camera"]);
    assert_eq!(once.matches(GONE).count(), 2, "{once}");
    assert_eq!(saved(&once), once);

    // Another place takes the mark off.
    let boss = named(&world, "Boss");
    assert!(set_parent(&mut world, child, boss));
    assert!(world.get::<&MissingParent>(child).is_err());
}

#[test]
fn twins_are_told_apart_and_stay_so() {
    let text = format!(
        r#"(version: 1, name: "s", entities: [
            (name: "First", guid: Some("{GONE}"), components: []),
            (name: "Second", guid: Some("{GONE}"), components: []),
            (name: "Child", guid: Some("{CHILD}"), components: [
                (type: "Parent", parent_name: "First", parent_guid: Some("{GONE}")),
            ]),
            (name: "Camera", components: [(type: "OrbitCamera", target: Some("{GONE}"))]),
        ])"#
    );
    let twice = saved(&saved(&text));
    let mut world = World::new();
    load_scene_from_string(&mut world, &twice).expect("loads");
    let (first, second) = (named(&world, "First"), named(&world, "Second"));
    let id = |entity| world.get::<&EntityGuid>(entity).expect("an id").0;
    assert_ne!(id(first), id(second));
    let child = named(&world, "Child");
    assert_eq!(world.get::<&Parent>(child).expect("a parent").0, first);
    let camera = named(&world, "Camera");
    let target = world.get::<&OrbitCamera>(camera).expect("one").target;
    assert_eq!(target, Some(id(first)));
}

#[test]
fn a_scene_that_is_refused_leaves_the_world_alone() {
    let mut world = World::new();
    let there = world.spawn((Name::new("there"),));
    let circle = r#"(version: 1, name: "s", entities: [
        (name: "a", components: [(type: "Parent", parent_name: "a")]),
    ])"#;
    for text in [circle, r#"(version: 2, name: "s", entities: [])"#, "("] {
        assert!(load_scene_from_string(&mut world, text).is_err());
        assert!(world.contains(there));
    }
}
