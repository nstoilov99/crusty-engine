//! Scene files through loading and saving: nothing is lost or handed to
//! another entity.

use game_shared::components::OrbitCamera;
use glam::Vec3;
use hecs::{Entity, World};
use rust_engine::engine::assets::asset_source::AssetFiles;
use rust_engine::engine::assets::import::pack_directory;
use rust_engine::engine::assets::pak::PakReader;
use rust_engine::engine::ecs::components::{EntityGuid, Name};
use rust_engine::engine::ecs::hierarchy::{set_parent, MissingParent, Parent};
use rust_engine::engine::ecs::ComponentRegistry;
use rust_engine::engine::scene::prefab::spawn_prefab;
use rust_engine::engine::scene::scene_serializer::scene_text;
use rust_engine::engine::scene::{
    load_scene_from_string, read_scene, read_scene_with, serialize_scene_to_string, ParentInFile,
    Prefab, SceneFile,
};
use std::path::{Path, PathBuf};

fn engine() -> ComponentRegistry {
    ComponentRegistry::engine()
}

fn saved(text: &str) -> String {
    let mut world = World::new();
    let scene = load_scene_from_string(&engine(), &mut world, text, "").expect("loads");
    serialize_scene_to_string(&engine(), &world, &scene.name, &scene.roots)
}

fn named(world: &World, name: &str) -> Entity {
    let mut names = world.query::<&Name>();
    let found = names.iter().find(|(_, n)| n.0 == name);
    found.unwrap_or_else(|| panic!("{name}")).0
}

/// Name and id of every entity, in the order of the file.
fn entities(text: &str) -> Vec<(String, Option<String>)> {
    entities_at(text, "")
}

fn entities_at(text: &str, path: &str) -> Vec<(String, Option<String>)> {
    let scene = read_scene(&engine(), text, path).expect("reads");
    let entities = scene.file.entities.into_iter();
    entities.map(|e| (e.name, e.guid)).collect()
}

fn empty_folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a folder");
    folder
}

#[test]
fn every_committed_scene_comes_back_the_same() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../content/scenes");
    let mut scenes = 0;
    let old = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/scenes");
    for folder in [content.clone(), content.join("bench"), old] {
        for file in std::fs::read_dir(folder).expect("the scenes") {
            let path = file.expect("a file").path();
            if path.extension().is_none_or(|e| e != "scene") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("read");
            if text.contains("prefab: ") {
                has_links_and_comes_back_the_same(&text, &path);
                scenes += 1;
                continue;
            }
            // With `claw` off a script is kept as data, so all of them load.
            let once = saved(&text);
            assert_eq!(saved(&once), once, "{}", path.display());
            assert_eq!(entities(&once), entities(&text), "{}", path.display());
            // The first read has the parts of older versions in their new form.
            let components = |text: &str| {
                let scene = read_scene(&engine(), text, "").expect("reads");
                let all = scene.file.entities.into_iter();
                all.map(|entity| entity.components).collect::<Vec<_>>()
            };
            assert_eq!(components(&once), components(&text), "{}", path.display());
            assert!(!text.contains("parent_name") || once.contains("parent_guid"));
            let ids = text.matches(" guid: Some(").count();
            assert!(ids >= entities(&text).len(), "{}", path.display());
            scenes += 1;
        }
    }
    assert!(scenes >= 8);
}

/// The file, and not the world: what a link brings is not of the scene's file.
fn has_links_and_comes_back_the_same(text: &str, path: &Path) {
    let mut messages = Vec::new();
    let file = SceneFile::parse(&engine(), text, &mut messages).expect("reads");
    assert_eq!(messages, [""; 0], "{}", path.display());
    assert_eq!(file.to_text(&engine()), text.replace("\r\n", "\n"));

    let files = AssetFiles::in_folder(content());
    let scene = read_scene_with(&engine(), text, "", &mut |path| files.read_bytes(path));
    assert_eq!(
        scene.expect("reads").messages,
        [""; 0],
        "{}",
        path.display()
    );
}

fn content() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../content")
}

#[test]
fn every_committed_prefab_comes_back_the_same() {
    let files = AssetFiles::in_folder(content());
    let load = |text: &[u8]| {
        let mut messages = Vec::new();
        let prefab = Prefab::parse(&engine(), text, &mut messages).expect("reads");
        assert_eq!(messages, [""; 0]);
        prefab
    };
    let mut prefabs = 0;
    for file in std::fs::read_dir(content().join("prefabs")).expect("the prefabs") {
        let path = file.expect("a file").path();
        let text = std::fs::read_to_string(&path).expect("read");
        let once = load(text.as_bytes()).to_text(&engine());
        assert_eq!(once, text.replace("\r\n", "\n"), "{}", path.display());
        prefabs += 1;
    }
    assert!(prefabs >= 3);

    // And as an entity.
    let mut world = World::new();
    let path = "prefabs/graph_cube.prefab";
    let entity = spawn_prefab(&engine(), &files, &mut world, path, Vec3::ZERO).expect("spawns");
    let components = engine().read(&world, entity);
    let file = load(&files.read_bytes(path).expect("read"));
    assert_eq!(components, file.entities[0].components);
}

/// They are told, too: what the type of a field refuses is not used either.
#[test]
fn a_value_that_is_refused_is_said() {
    let text = r#"(version: 1, name: "s", entities: [
        (name: "a", components: []),
        (name: "e", components: [
            (type: "Parent", parent_name: "a", socket: "hand"),
            (type: "OrbitCamera", target: Some("nobody")),
            (type: "GraphRunner", graph: "a.graph", values: {"a": (type: "Float", value: NaN)}),
        ]),
    ])"#;
    let read = read_scene(&engine(), text, "").expect("reads");
    for part in [
        "the parent of 'e' has 'socket'",
        "what 'target' in a 'OrbitCamera' says",
        "what 'values' in a 'GraphRunner' says",
    ] {
        let is_said = read.messages.iter().any(|m| m.contains(part));
        assert!(is_said, "{part}: {:#?}", read.messages);
    }
    assert_eq!(read.messages.len(), 3, "{:#?}", read.messages);
}

#[test]
#[should_panic(expected = "the component 'Sky' of 'e' is written without its registry")]
fn a_component_is_not_written_without_its_registry() {
    let text = r#"(version: 1, name: "s", entities: [(name: "e", components: [(type: "Sky")])])"#;
    let read = read_scene(&engine(), text, "").expect("reads");
    read.file.to_text(&ComponentRegistry::default());
}

#[test]
fn a_scene_without_ids_gets_the_same_ones_from_the_project_a_copy_and_a_pak() {
    const SCENE: &str = "scenes/old.scene";
    let text = r#"(version: "1.0", name: "old", entities: [
        (name: "a", components: []),
        (name: "b", components: [(type: "Parent", parent_name: "a")]),
    ])"#;
    let folder = empty_folder("old_scene");
    let ids = |text: &str| entities_at(text, SCENE);
    let mut found = Vec::new();
    for project in ["project", "elsewhere/copy"] {
        let content = folder.join(project);
        std::fs::create_dir_all(content.join("scenes")).expect("folders");
        std::fs::write(content.join(SCENE), text).expect("written");
        let files = AssetFiles::in_folder(&content);
        let bytes = files.read_bytes(SCENE).expect("read");
        found.push(ids(&String::from_utf8(bytes).expect("text")));
    }
    let packed = folder.join("game.pak");
    pack_directory(&folder.join("project"), &packed).expect("packed");
    let bytes = PakReader::open(&packed).and_then(|pak| pak.read(SCENE));
    let text = String::from_utf8(bytes.expect("read")).expect("text");
    found.push(ids(&text));
    assert!(found[0].iter().all(|(_, id)| id.is_some()));
    assert!(found.iter().all(|ids| *ids == found[0]), "{found:?}");
}

#[test]
fn a_newer_prefab_is_refused_and_stays_as_it_is() {
    let folder = empty_folder("newer_prefab");
    let files = AssetFiles::in_folder(&folder);
    let path = folder.join("p.prefab");
    let load = |version: &str| {
        let text = format!(
            r#"(version: {version}, name: "p", description: "", template: (name: "p", components: []))"#
        );
        std::fs::write(&path, &text).expect("written");
        let mut world = World::new();
        let spawned = spawn_prefab(&engine(), &files, &mut world, "p.prefab", Vec3::ZERO);
        assert_eq!(std::fs::read_to_string(&path).expect("read"), text);
        spawned.map(|_| ())
    };
    for version in ["1", "\"1.0\""] {
        assert_eq!(load(version), Ok(()), "{version}");
    }
    for version in ["3", "10"] {
        assert!(
            load(version).is_err_and(|e| e.contains("newer")),
            "{version}"
        );
    }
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
    let scene = load_scene_from_string(&engine(), &mut world, &text, "").expect("loads");
    let names: Vec<String> = scene
        .roots
        .iter()
        .map(|&root| world.get::<&Name>(root).expect("a name").0.clone())
        .collect();
    assert_eq!(names, ["Empty", "Boss", "Child", "Camera"]);
    assert_eq!(scene.messages.len(), 1, "{:?}", scene.messages);

    let child = named(&world, "Child");
    assert!(world.get::<&MissingParent>(child).is_ok());
    let once = serialize_scene_to_string(&engine(), &world, "s", &scene.roots);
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
    load_scene_from_string(&engine(), &mut world, &twice, "").expect("loads");
    let (first, second) = (named(&world, "First"), named(&world, "Second"));
    let id = |entity| world.get::<&EntityGuid>(entity).expect("an id").0;
    assert_ne!(id(first), id(second));
    let child = named(&world, "Child");
    assert_eq!(world.get::<&Parent>(child).expect("a parent").0, first);
    let camera = named(&world, "Camera");
    let target = world.get::<&OrbitCamera>(camera).expect("one").target;
    assert_eq!(target, Some(id(first)));
}

/// In a file without ids a name finds a parent. Once it found none, no entity
/// that gets this name later is one, not even the child itself.
#[test]
fn a_parent_that_was_not_found_by_name_is_not_found_later() {
    let text = r#"(version: 1, name: "s", entities: [
        (name: "child", components: [(type: "Parent", parent_name: "Boss")]),
        (name: "other", components: []),
    ])"#;
    // Nor one that has the id that stands for nobody.
    let nil = r#"guid: Some("00000000-0000-0000-0000-000000000000"), components"#;
    for (renamed, text) in [
        ("child", text.to_string()),
        ("other", text.to_string()),
        ("other", text.replace("components", nil)),
    ] {
        let mut world = World::new();
        let scene = load_scene_from_string(&engine(), &mut world, &text, "").expect("loads");
        let entity = named(&world, renamed);
        world.insert_one(entity, Name::new("Boss")).expect("there");
        let text = serialize_scene_to_string(&engine(), &world, "s", &scene.roots);
        let read = read_scene(&engine(), &text, "").expect("reads");
        assert_eq!(read.parents, [ParentInFile::Missing, ParentInFile::Root]);
        assert_eq!(saved(&text), text);
    }
}

#[test]
fn a_scene_that_is_refused_leaves_the_world_alone() {
    let mut world = World::new();
    let there = world.spawn((Name::new("there"),));
    let circle = r#"(version: 1, name: "s", entities: [
        (name: "a", components: [(type: "Parent", parent_name: "a")]),
    ])"#;
    for text in [circle, r#"(version: 3, name: "s", entities: [])"#, "("] {
        assert!(load_scene_from_string(&engine(), &mut world, text, "").is_err());
        assert!(world.contains(there));
    }
}

const KEPT: &str = include_str!("data/kept.scene");

/// As the editor saves it.
fn saved_in_editor(text: &str) -> String {
    let mut world = World::new();
    let scene = load_scene_from_string(&engine(), &mut world, text, "").expect("loads");
    scene_text(&engine(), &world, &scene.name, &scene.roots, &scene.editor)
}

/// What this engine does not know is in the file, and said to the user.
#[test]
fn what_nobody_knows_stays_in_the_file() {
    let once = saved_in_editor(KEPT);
    for kept in KEPT.lines().filter(|line| line.contains("// kept")) {
        let kept = kept.split("// kept").next().expect("a part").trim();
        assert!(once.contains(kept), "{kept} is not in {once}");
    }
    assert_eq!(KEPT.matches("// kept").count(), 13);
    assert_eq!(saved_in_editor(&once), once);

    let mut world = World::new();
    let scene = load_scene_from_string(&engine(), &mut world, KEPT, "").expect("loads");
    let expected = [
        "the scene has 'weather', which this engine does not know: it does nothing, and it stays in the file",
        "'Odd' has 'layer', which this engine does not know: it does nothing, and it stays in the file",
        "the parent of 'Below' has 'bone', which this engine does not know: it does nothing, and it stays in the file",
        "'editor' has 'zoom', which this engine does not know: it does nothing, and it stays in the file",
        "the folder 'Trees' has 'tint', which this engine does not know: it does nothing, and it stays in the file",
        "this engine does not know the component 'Wings' ('Odd' has it): it does nothing, and it stays in the file",
    ];
    for message in expected {
        assert!(
            scene.messages.iter().any(|m| m == message),
            "{:#?}",
            scene.messages
        );
    }
    for part in [
        "'capacity' in a 'ParticleEffect'",
        "'shape' in a 'Collider'",
        "'falloff' in a 'PointLight'",
    ] {
        let message = format!("this engine does not know what {part} says");
        let is_said = scene.messages.iter().any(|m| m.starts_with(&message));
        assert!(is_said, "{part}: {:#?}", scene.messages);
    }
    // An object with a collider of another shape does collide.
    for (part, effect) in [
        (
            "'shape' in a 'Collider'",
            "a default or nothing stands in for it",
        ),
        ("'pivot' in a 'Transform'", "it does nothing"),
    ] {
        let mut messages = scene.messages.iter().filter(|m| m.contains(part));
        assert!(messages.any(|m| m.contains(effect)), "{part}");
    }
}

/// Such a name can be read in curly brackets, and not be written back.
#[test]
fn an_unknown_field_that_has_no_name_is_refused() {
    let file = |more: &str, inside: &str| {
        format!(r#"{{"name": "s", "entities": [], {more} "editor": {{{inside}}}}}"#)
    };
    let mut world = World::new();
    let good = file(r#""future-key": 7,"#, r#""a.b": 1"#);
    load_scene_from_string(&engine(), &mut world, &good, "").expect("names");
    let once = saved_in_editor(&good);
    assert!(
        once.contains("r#future-key: 7") && once.contains("r#a.b: 1"),
        "{once}"
    );
    assert_eq!(saved_in_editor(&once), once);
    for wrong in [
        file(r#""future key": 7,"#, ""),
        file("", r#""future key": 7"#),
    ] {
        let error = read_scene(&engine(), &wrong, "").expect_err("refused");
        let error = error.to_string();
        assert!(error.contains("'future key', which is no name"), "{error}");
    }
}

/// Which of the two did the author mean?
#[test]
fn an_entity_with_the_same_component_twice_is_refused() {
    let entity = |parts: &str| format!("(name: \"Lamp\", components: [\n{parts}\n])");
    let twice = [
        (
            "Sky",
            "(type: \"Sky\", hour: 7.0),\n(type: \"Sky\", hour: 8.0)",
        ),
        ("Wings", "(type: \"Wings\"),\n(type: \"Wings\")"),
        (
            "Parent",
            "(type: \"Parent\", parent_name: \"a\"),\n(type: \"Parent\", parent_name: \"b\")",
        ),
    ];
    for (key, parts) in twice {
        let entity = entity(parts);
        let scene = format!("(version: 1, name: \"s\", entities: [{entity}])");
        let prefab = format!("(name: \"p\", description: \"\", template: {entity})");
        let errors = [
            read_scene(&engine(), &scene, "")
                .expect_err("refused")
                .to_string(),
            Prefab::parse(&engine(), &prefab, &mut Vec::new()).expect_err("refused"),
        ];
        for error in errors {
            let what = format!("'Lamp' has the component '{key}' twice");
            assert!(error.contains(&what) && error.contains('3'), "{error}");
        }
    }
}
