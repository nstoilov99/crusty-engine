//! The undo history of a scene, on the file that a save would write.
//!
//! Run with: `cargo test --features editor --test scene_edits`
#![cfg(feature = "editor")]

use glam::Vec3;
use hecs::{Entity, World};
use rust_engine::engine::assets::asset_source::AssetFiles;
use rust_engine::engine::audio::AudioEmitter;
use rust_engine::engine::ecs::components::{
    EditorHidden, EditorLocked, EntityGuid, Name, Transform, TransformDirty,
};
use rust_engine::engine::ecs::hierarchy::{
    despawn_recursive, id_of, set_parent, Children, MissingParent, Parent,
};
use rust_engine::engine::ecs::{Camera, ComponentRegistry, SceneView};
use rust_engine::engine::editor::commands::Command;
use rust_engine::engine::editor::document::{DropMode, DropTarget, Roots, SceneDocument};
use rust_engine::engine::editor::play_mode::PlayModeSnapshot;
use rust_engine::engine::editor::{
    Change, ChangeCommand, CommandHistory, DeleteCommand, Done, MoveCommand, OutlinerCommand, Part,
    Selection, SpawnCommand, Targets,
};
use rust_engine::engine::physics::{rebuild_bodies_from_world, Collider, PhysicsWorld, RigidBody};
use rust_engine::engine::scene::editor_data::{EditorData, Flag, Folder, OutlinerEdit};
use rust_engine::engine::scene::scene_serializer::{save_scene, serialize_subtree, spawn_scene};
use rust_engine::engine::scene::{
    load_scene_from_string, read_scene, scene_to_binary, serialize_scene_to_string, ParentInFile,
};
use rust_engine::engine::scripting::GraphRunner;
use schema::{Data, Step, Value};
use uuid::Uuid;

#[path = "common/plugin.rs"]
mod plugin;
use plugin::{with_plugin, Follows};

/// The whole component `key` of `id`.
fn whole(id: Uuid, key: &'static str, value: Option<Value>) -> Change {
    Change {
        id,
        part: Part::Component(key.into()),
        path: Vec::new(),
        value,
    }
}

fn change(id: Uuid, key: &'static str, value: Option<Value>) -> ChangeCommand {
    ChangeCommand::new(vec![whole(id, key, value)], format!("Change {key}"))
}

fn field(id: Uuid, key: &'static str, field: &'static str, value: Value) -> Change {
    Change {
        path: vec![Step::Field(field.into())],
        ..whole(id, key, Some(value))
    }
}

/// A scene and its history, as a tab has them.
struct Scene {
    registry: ComponentRegistry,
    world: World,
    roots: Roots,
    history: CommandHistory,
    files: AssetFiles,
}

impl Scene {
    fn new(max_history: usize) -> Self {
        Self {
            registry: ComponentRegistry::engine(),
            world: World::new(),
            roots: Roots::default(),
            history: CommandHistory::new(max_history),
            files: AssetFiles::game(),
        }
    }

    fn doc(&mut self) -> SceneDocument<'_> {
        SceneDocument {
            registry: &self.registry,
            world: &mut self.world,
            roots: &mut self.roots,
            files: &self.files,
            path: "",
        }
    }

    /// A step of an edit that goes on.
    fn edit(&mut self, command: ChangeCommand) {
        let mut doc = SceneDocument {
            registry: &self.registry,
            world: &mut self.world,
            roots: &mut self.roots,
            files: &self.files,
            path: "",
        };
        self.history.edit(command, &mut doc).expect("done");
    }

    /// Ends it, and gives what the console says.
    fn finish(&mut self) -> Vec<String> {
        self.history.finish();
        self.history.take_ended()
    }

    fn spawn(&mut self, name: &str, parent: Option<Entity>) -> Entity {
        let parts = (Name::new(name), Transform::default(), EntityGuid::new());
        let entity = self.world.spawn(parts);
        let mut doc = self.doc();
        let end = doc.end_of(parent);
        doc.put(entity, &end);
        entity
    }

    /// Of the file, and what the editor has of each object and folder.
    fn text(&self) -> String {
        let order = self.roots.order();
        let mut text = serialize_scene_to_string(&self.registry, &self.world, "s", order);
        let editor = self.roots.editor();
        text += &format!("\n// {:?}", editor.folders());
        let mut ids: Vec<_> = self
            .world
            .query::<&EntityGuid>()
            .iter()
            .map(|it| it.1 .0)
            .collect();
        ids.extend(editor.folders().keys());
        ids.sort();
        for id in ids {
            let flags = [Flag::Hidden, Flag::Locked].map(|flag| editor.has(flag, id));
            if flags != [false; 2] || editor.folder_of(id).is_some() {
                text += &format!("\n// {id} {flags:?} {:?}", editor.folder_of(id));
            }
        }
        text
    }

    /// Sorts something of the scene.
    fn sort(&mut self, changes: Vec<OutlinerEdit>) {
        self.run(OutlinerCommand::new(changes, "Sort"))
            .expect("sorted");
    }

    fn folder(&mut self, name: &str, parent: Option<Uuid>, inside: &[&str]) -> Uuid {
        let id = Uuid::new_v4();
        let name = name.to_string();
        let mut changes = vec![OutlinerEdit::Folder(id, Some(Folder { name, parent }))];
        changes.extend(
            inside
                .iter()
                .map(|it| OutlinerEdit::Inside(self.id(it), Some(id))),
        );
        self.sort(changes);
        id
    }

    fn drop_all(&mut self, names: &[&str], target: DropTarget) -> bool {
        let sources: Vec<_> = names.iter().map(|name| self.find(name)).collect();
        let moves = self.doc().drop_places(&sources, target);
        !moves.is_empty() && self.run(MoveCommand::all(moves)).is_ok()
    }

    /// The names of those with this mark.
    fn marked<Mark: hecs::Component>(&mut self) -> Vec<String> {
        self.doc().sync();
        let mut marked = self.world.query::<&Name>().with::<&Mark>();
        let mut names: Vec<_> = marked.iter().map(|(_, name)| name.0.clone()).collect();
        names.sort();
        names
    }

    fn run(&mut self, command: impl Command + 'static) -> Result<Done, String> {
        let mut doc = SceneDocument {
            registry: &self.registry,
            world: &mut self.world,
            roots: &mut self.roots,
            files: &self.files,
            path: "",
        };
        self.history.execute(Box::new(command), &mut doc)
    }

    fn undo(&mut self) -> Option<Done> {
        let mut doc = SceneDocument {
            registry: &self.registry,
            world: &mut self.world,
            roots: &mut self.roots,
            files: &self.files,
            path: "",
        };
        self.history.undo(&mut doc).expect("undone")
    }

    fn redo(&mut self) -> Option<Done> {
        let mut doc = SceneDocument {
            registry: &self.registry,
            world: &mut self.world,
            roots: &mut self.roots,
            files: &self.files,
            path: "",
        };
        self.history.redo(&mut doc).expect("done again")
    }

    fn find(&self, name: &str) -> Entity {
        let mut query = self.world.query::<&Name>();
        let found = query.iter().find(|(_, n)| n.0 == name);
        found.map(|(entity, _)| entity).expect(name)
    }

    fn id(&self, name: &str) -> Uuid {
        id_of(&self.world, self.find(name)).expect("an id")
    }

    /// The tree in one line: `a(b c) d`.
    fn tree(&self) -> String {
        let line = |entities: &[Entity]| {
            let of = |&entity: &Entity| self.branch(entity);
            entities.iter().map(of).collect::<Vec<_>>().join(" ")
        };
        line(self.roots.order())
    }

    fn branch(&self, entity: Entity) -> String {
        let name = self.world.get::<&Name>(entity).expect("named").0.clone();
        match self.world.get::<&Children>(entity) {
            Ok(children) if !children.is_empty() => {
                let inner: Vec<_> = children.iter().map(|&c| self.branch(c)).collect();
                format!("{name}({})", inner.join(" "))
            }
            _ => name,
        }
    }

    fn drop_on(&mut self, source: &str, target: &str, mode: DropMode) -> bool {
        let [source, target] = [source, target].map(|name| self.find(name));
        let Some(place) = self.doc().drop_place(source, target, mode) else {
            return false;
        };
        let id = id_of(&self.world, source).expect("an id");
        self.run(MoveCommand::new(id, place)).expect("moved");
        true
    }

    fn delete(&mut self, names: &[&str]) {
        let wanted: Vec<Entity> = names.iter().map(|name| self.find(name)).collect();
        let doc = self.doc();
        let roots = doc.topmost(|entity| wanted.contains(&entity));
        let command = DeleteCommand::new(&doc, &roots, "Delete");
        self.run(command).expect("deleted");
    }

    fn duplicate(&mut self, names: &[&str]) -> Done {
        let wanted: Vec<Entity> = names.iter().map(|name| self.find(name)).collect();
        let doc = self.doc();
        let roots = doc.topmost(|entity| wanted.contains(&entity));
        let subtrees: Vec<_> = roots
            .iter()
            .map(|&root| serialize_subtree(doc.registry, doc.world, root))
            .collect();
        let after = |&root: &Entity| {
            let mut place = doc.place_of(root).expect("a place");
            place.index += 1;
            place
        };
        let places = roots.iter().map(after).collect();
        let command = SpawnCommand::new(&doc, "Duplicate", &subtrees, places);
        self.run(command).expect("duplicated")
    }

    /// The same scene again, as other entities.
    fn play_and_stop(&mut self) {
        let mut doc = SceneDocument {
            registry: &self.registry,
            world: &mut self.world,
            roots: &mut self.roots,
            files: &self.files,
            path: "",
        };
        let mut selection = Selection::new();
        let snapshot = PlayModeSnapshot::take(&mut doc, "s", &selection);
        self.history.set_recording(false);
        let scene = snapshot.read(&self.registry, &self.files).expect("reads");
        snapshot.restore(scene, &mut doc, &mut selection);
        self.history.set_recording(true);
    }
}

/// `a(b c d) e f(g)`
fn some_scene(max_history: usize) -> Scene {
    let mut scene = Scene::new(max_history);
    let a = scene.spawn("a", None);
    for name in ["b", "c", "d"] {
        scene.spawn(name, Some(a));
    }
    scene.spawn("e", None);
    let f = scene.spawn("f", None);
    scene.spawn("g", Some(f));
    assert_eq!(scene.tree(), "a(b c d) e f(g)");
    scene
}

#[test]
fn a_drop_goes_where_the_line_was_drawn() {
    use DropMode::{InsertAbove, InsertBelow, MakeChild};
    for (source, target, mode, after) in [
        ("b", "c", InsertAbove, None),
        ("e", "a", InsertBelow, None),
        ("d", "a", MakeChild, None),
        ("b", "d", InsertBelow, Some("a(c d b) e f(g)")),
        ("d", "b", InsertAbove, Some("a(d b c) e f(g)")),
        ("a", "f", InsertBelow, Some("e f(g) a(b c d)")),
        ("f", "a", InsertAbove, Some("f(g) a(b c d) e")),
        ("b", "e", InsertAbove, Some("a(c d) b e f(g)")),
        ("e", "c", InsertBelow, Some("a(b c e d) f(g)")),
        ("b", "f", MakeChild, Some("a(c d) e f(g b)")),
    ] {
        let mut scene = some_scene(10);
        let before = scene.text();
        assert_eq!(scene.drop_on(source, target, mode), after.is_some());
        assert_eq!(scene.history.is_dirty(), after.is_some());
        if let Some(after) = after {
            assert_eq!(scene.tree(), after, "{source} on {target}, {mode:?}");
            scene.undo();
            assert_eq!(scene.text(), before);
        }
    }
}

/// As a plugin may spawn it.
#[test]
fn a_copy_with_the_id_of_the_original_gets_its_own() {
    let mut scene = some_scene(10);
    scene.doc().sync();
    let (original, a) = (scene.find("c"), scene.find("a"));
    let id = scene.id("c");
    let twin = scene.spawn("twin", Some(a));
    (scene.world.insert_one(twin, EntityGuid(id))).expect("there");
    scene.doc().sync();
    assert_eq!(id_of(&scene.world, original), Some(id));
    assert_ne!(id_of(&scene.world, twin), Some(id));

    let before = scene.text();
    scene.delete(&["a"]);
    scene.undo().expect("one to undo");
    assert_eq!(scene.text(), before);
}

#[test]
fn undoing_a_delete_and_the_move_before_it_ends_where_it_began() {
    let mut scene = some_scene(10);
    let before = scene.text();
    scene.drop_on("c", "e", DropMode::InsertAbove);
    let moved = scene.text();
    scene.delete(&["c"]);
    let done = scene.undo().expect("one to undo");
    assert_eq!(done.new, [scene.id("c")], "it is selected");
    assert_eq!(scene.text(), moved);
    scene.undo();
    assert_eq!(scene.text(), before);

    // Several, one of them under another.
    scene.delete(&["g", "b", "f", "d", "a"]);
    assert_eq!(scene.tree(), "e");
    scene.undo();
    assert_eq!(scene.text(), before);
    scene.delete(&["d", "e", "b"]);
    assert_eq!(scene.tree(), "a(c) f(g)");
    scene.undo();
    assert_eq!(scene.text(), before);
}

#[test]
fn a_duplicate_comes_right_after_and_refers_to_itself() {
    use game_shared::components::OrbitCamera;
    use rust_engine::engine::ecs::hierarchy::set_parent;

    let mut scene = some_scene(10);
    let [b, f] = ["b", "f"].map(|name| scene.find(name));
    let [e, g] = ["e", "g"].map(|name| Some(scene.id(name)));
    let camera = |target| OrbitCamera {
        target,
        ..Default::default()
    };
    scene.world.insert_one(f, camera(g)).unwrap();
    scene.world.insert_one(b, camera(e)).unwrap();

    // `f` was selected first: the order of the tree counts.
    let done = scene.duplicate(&["f", "d", "b"]);
    assert_eq!(scene.tree(), "a(b b c d d) e f(g) f(g)");
    assert_eq!(done.new.len(), 3);
    let doc = scene.doc();
    let [b, _, f] = [0, 1, 2].map(|i| doc.find(done.new[i]).expect("there"));
    let target_of = |world: &World, e| world.get::<&OrbitCamera>(e).unwrap().target;
    let g = scene.world.get::<&Children>(f).unwrap().0[0];
    assert_eq!(target_of(&scene.world, f), id_of(&scene.world, g));
    assert_eq!(target_of(&scene.world, b), e, "not copied: the same");
    scene.undo();
    assert_eq!(scene.tree(), "a(b c d) e f(g)");
    scene.redo();
    assert_eq!(scene.tree(), "a(b b c d d) e f(g) f(g)");

    // What is under an object that moved into another is somewhere else, too.
    let (e, a) = (scene.find("e"), scene.find("a"));
    let _ = scene.world.remove_one::<TransformDirty>(e);
    assert!(set_parent(&mut scene.world, e, a));
    assert!(scene.world.get::<&TransformDirty>(e).is_ok());
}

#[test]
fn a_command_that_fails_changes_nothing() {
    let mut scene = some_scene(10);
    scene.drop_on("b", "e", DropMode::InsertAbove);
    scene.delete(&["g"]);
    scene.undo();
    let before = scene.text();
    let (undo, redo) = ("Move in Hierarchy", "Delete g");
    let place = scene.doc().end_of(None);
    let mut under_itself = place.clone();
    under_itself.parent = Some(scene.id("c"));
    let nobody = Uuid::new_v4();
    let [a, b] = ["a", "b"].map(|name| scene.id(name));
    let mut under_nobody = place.clone();
    under_nobody.parent = Some(nobody);
    let subtree = serialize_subtree(&scene.registry, &scene.world, scene.find("a"));
    let here = Transform::default();
    let name_change = Change {
        id: b,
        part: Part::Name,
        path: Vec::new(),
        value: Some(Value::Text("x".into())),
    };

    let commands: Vec<Box<dyn Command>> = vec![
        Box::new(change(nobody, "Transform", None)),
        // A component that is not there, a place that is not there, and a value that
        // does not fit: with one that could be done before it.
        Box::new(ChangeCommand::new(
            vec![
                field(a, "Transform", "position", here.position.to_value()),
                field(a, "Camera", "fov", here.position.to_value()),
            ],
            "Set two",
        )),
        Box::new(ChangeCommand::new(
            vec![
                name_change.clone(),
                Change {
                    path: vec![Step::Index(3)],
                    ..field(a, "Transform", "position", Value::None)
                },
            ],
            "Set three",
        )),
        // It would be read as one without a position, and could not be written.
        Box::new(ChangeCommand::new(
            vec![
                name_change.clone(),
                field(a, "Transform", "position", Value::Struct(Vec::new())),
            ],
            "Set four",
        )),
        Box::new(change(a, "Transform", Some(Value::Raw("7".into())))),
        Box::new(change(a, "Nobody", Some(Value::None))),
        Box::new(ChangeCommand::rename(nobody, "x")),
        Box::new(MoveCommand::new(nobody, place.clone())),
        Box::new(MoveCommand::new(a, under_itself)),
        Box::new(MoveCommand::new(b, under_nobody.clone())),
        Box::new(SpawnCommand::new(
            &scene.doc(),
            "Paste",
            &[subtree.clone(), subtree],
            vec![place, under_nobody],
        )),
    ];
    for command in commands {
        let what = command.description().to_string();
        let mut doc = SceneDocument {
            registry: &scene.registry,
            world: &mut scene.world,
            roots: &mut scene.roots,
            files: &AssetFiles::game(),
            path: "",
        };
        assert!(scene.history.execute(command, &mut doc).is_err(), "{what}");
        assert_eq!(scene.text(), before, "{what}");
        assert_eq!(scene.history.undo_description(), Some(undo));
        assert_eq!(scene.history.redo_description(), Some(redo));
    }

    // Something else took the object away: both ways stay as they are.
    let e = scene.find("b");
    scene.doc().remove(e);
    let mut doc = SceneDocument {
        registry: &scene.registry,
        world: &mut scene.world,
        roots: &mut scene.roots,
        files: &AssetFiles::game(),
        path: "",
    };
    assert!(scene.history.undo(&mut doc).is_err());
    assert_eq!(scene.history.undo_description(), Some(undo));
    assert_eq!(scene.history.redo_description(), Some(redo));
}

#[test]
fn a_scene_is_saved_only_in_the_state_that_was_saved() {
    let mut scene = some_scene(5);
    let rename = |scene: &mut Scene, name: &str| {
        let id = id_of(&scene.world, scene.roots.order()[0]).unwrap();
        scene.run(ChangeCommand::rename(id, name)).expect("renamed");
    };
    let undo_all = |scene: &mut Scene| while scene.undo().is_some() {};

    assert!(!scene.history.is_dirty());
    rename(&mut scene, "one");
    scene.history.mark_saved();
    scene.undo();
    assert!(scene.history.is_dirty());
    scene.redo();
    assert!(!scene.history.is_dirty(), "save, undo, redo");

    scene.undo();
    rename(&mut scene, "other");
    assert!(scene.history.is_dirty(), "save, undo, another edit");
    undo_all(&mut scene);
    assert!(scene.history.is_dirty());

    // Further than the history goes.
    scene.history.mark_saved();
    for i in 0..7 {
        rename(&mut scene, &format!("name {i}"));
    }
    undo_all(&mut scene);
    assert!(scene.history.is_dirty(), "save, more edits than it holds");

    // An edit that goes on is one already, unless it leads back.
    scene.history.mark_saved();
    let id = id_of(&scene.world, scene.roots.order()[0]).unwrap();
    let fallen = |z: f32| {
        let position = Vec3::new(0.0, 0.0, z).to_value();
        ChangeCommand::new(vec![field(id, "Transform", "position", position)], "Move")
    };
    scene.edit(fallen(1.0));
    assert!(scene.history.is_dirty());
    scene.edit(fallen(0.0));
    assert!(scene.finish().is_empty() && !scene.history.is_dirty());
}

/// A drag of a value, and a text while somebody types it.
#[test]
fn an_edit_is_one_entry_however_many_steps_it_has() {
    let mut scene = some_scene(5);
    let (a, b) = (scene.id("a"), scene.id("b"));
    scene.run(ChangeCommand::rename(b, "first")).expect("done");
    scene.undo();
    let before = scene.text();
    let radius_of = |id, x: f32| {
        let position = Vec3::new(x, 0.0, 0.0).to_value();
        field(id, "Transform", "position", position)
    };
    let radius = |id, number: f32| field(id, "SpotLight", "radius", number.to_value());
    let light = scene.registry.get("SpotLight").expect("known").ty;
    let light = Some(light.default_value());

    // It leads back to where it began: no entry, and what was undone can come back.
    for name in ["b", "bo", "b"] {
        scene.edit(ChangeCommand::rename(b, name));
    }
    assert!(scene.finish().is_empty());
    assert_eq!(scene.history.redo_description(), Some("Rename first"));
    // Also with two changes at one place in a step.
    let twice = vec![radius_of(b, 1.0), radius_of(b, 2.0)];
    scene.edit(ChangeCommand::new(twice, "Move"));
    scene.edit(ChangeCommand::new(vec![radius_of(b, 0.0)], "Move"));
    assert!(scene.finish().is_empty());
    assert_eq!(scene.history.redo_description(), Some("Rename first"));

    // Another place is another edit, also without an end in between.
    scene.edit(change(a, "SpotLight", light));
    let new = scene.text();
    let mut steps = vec![radius(a, 1.0)];
    scene.edit(ChangeCommand::new(steps.clone(), "Set Radius"));
    // Later it takes another field along.
    steps.push(field(a, "SpotLight", "intensity", 9.0f32.to_value()));
    scene.edit(ChangeCommand::new(steps.clone(), "Set Radius"));
    steps = vec![radius(a, 3.0)];
    scene.edit(ChangeCommand::new(steps, "Set Radius"));
    let after = scene.text();
    assert_eq!(scene.history.undo_description(), Some("Set Radius"));
    // An undo in the middle of it ends it.
    scene.undo();
    assert_eq!(scene.text(), new);
    assert_eq!(scene.finish(), ["Change SpotLight", "Set Radius"]);
    scene.redo();
    assert_eq!(scene.text(), after);
    scene.undo();
    scene.undo();
    assert_eq!(scene.text(), before);
    assert!(scene.undo().is_none());
    for _ in 0..2 {
        scene.redo();
    }
    assert_eq!(scene.text(), after);
}

/// The menu says what the user typed, and not its first letter.
#[test]
fn an_edit_is_called_what_its_last_step_is() {
    let mut scene = some_scene(5);
    let id = scene.id("a");
    for name in ["D", "Do", "Door"] {
        scene.edit(ChangeCommand::rename(id, name));
    }
    assert_eq!(scene.history.undo_description(), Some("Rename Door"));
    assert_eq!(scene.finish(), ["Rename Door"]);
}

/// What came and went within an edit is not in the way of the rest of it.
#[test]
fn an_entry_that_came_and_went_can_be_undone_with_the_rest() {
    let mut scene = some_scene(5);
    let id = scene.id("a");
    let runner = scene.registry.get("GraphRunner").expect("known").ty;
    scene
        .run(change(id, "GraphRunner", Some(runner.default_value())))
        .expect("done");
    let before = scene.text();
    let value = |value| Change {
        path: vec![Step::Field("values".into()), Step::Key("x".into())],
        ..whole(id, "GraphRunner", value)
    };
    let one = Value::Choice("Float".into(), vec![("value".into(), Value::F32(1.0))]);
    let off = field(id, "GraphRunner", "enabled", Value::Bool(false));
    scene.edit(ChangeCommand::new(vec![value(Some(one)), off], "Set X"));
    scene.edit(ChangeCommand::new(vec![value(None)], "Set X"));
    let after = scene.text();
    assert_ne!(after, before);
    for _ in 0..2 {
        scene.undo();
        assert_eq!(scene.text(), before);
        scene.redo();
        assert_eq!(scene.text(), after);
    }
}

/// An undo puts back what the edit changed, and leaves the rest as it is by then.
#[test]
fn an_undo_leaves_the_other_fields_alone() {
    let mut scene = some_scene(5);
    let entity = scene.find("a");
    let old = Transform::default();
    let mut new = old;
    (new.position.x, new.scale.y) = (3.0, 2.0);
    let command = ChangeCommand::transform(SceneView::new(&scene.world), entity, &new);
    scene.edit(command.expect("two fields"));
    let now = |scene: &Scene| *scene.world.get::<&Transform>(entity).expect("there");
    assert_eq!(
        (now(&scene).position, now(&scene).scale),
        (new.position, new.scale)
    );
    let turn = glam::Quat::from_rotation_z(1.0);
    let transform = scene.world.get::<&mut Transform>(entity);
    transform.expect("there").rotation = turn;
    scene.undo();
    assert_eq!(
        (now(&scene).position, now(&scene).scale),
        (old.position, old.scale)
    );
    assert_eq!(now(&scene).rotation, turn);
}

/// As `an_undo_leaves_the_other_fields_alone`, for what is inside of a field, and for a
/// component that came and went on the way.
#[test]
fn an_undo_leaves_the_other_parts_alone() {
    let mut scene = some_scene(5);
    let (id, entity) = (scene.id("a"), scene.find("a"));
    let runner = scene.registry.get("GraphRunner").expect("known").ty;
    scene
        .run(change(id, "GraphRunner", Some(runner.default_value())))
        .expect("done");
    let float = |x| Value::Choice("Float".into(), vec![("value".into(), Value::F32(x))]);
    let key = |key: &str| vec![Step::Field("values".into()), Step::Key(key.into())];
    let value = |path, value| Change {
        path,
        ..whole(id, "GraphRunner", value)
    };
    let speed = value(key("speed"), Some(float(1.0)));
    scene.edit(ChangeCommand::new(vec![speed], "Set Speed"));
    scene.finish();
    // From outside the history.
    let put = |scene: &mut Scene, key: &str, change: &dyn Fn(&mut Value)| {
        let component = scene.registry.get(key).expect("known");
        let now = component.read(&scene.world, entity);
        let mut now = now.unwrap_or_else(|| component.ty.default_value());
        change(&mut now);
        assert!(component.insert(&mut scene.world, entity, &now));
        now
    };
    let mut expected = put(&mut scene, "GraphRunner", &|now| {
        assert!(now.put(&key("door"), Some(float(2.0))));
    });
    scene.undo();
    assert!(expected.put(&key("speed"), None));
    let now = |scene: &Scene, key: &str| {
        let component = scene.registry.get(key).expect("known");
        component.read(&scene.world, entity)
    };
    assert_eq!(now(&scene, "GraphRunner"), Some(expected));

    // The camera comes and goes while the name changes.
    let camera = scene.registry.get("Camera").expect("known").ty;
    let steps = [("b", Some(camera.default_value())), ("c", None)];
    let name = |name: &str| Change {
        id,
        part: Part::Name,
        path: Vec::new(),
        value: Some(Value::Text(name.into())),
    };
    for (new, value) in steps {
        let changes = vec![name(new), whole(id, "Camera", value)];
        scene.edit(ChangeCommand::new(changes, "Rename"));
    }
    scene.finish();
    let expected = put(&mut scene, "Camera", &|now| {
        now.set("fov", Value::F32(33.0));
    });
    scene.undo();
    assert_eq!(now(&scene, "Camera"), Some(expected));
    assert_eq!(scene.id("a"), id);
}

/// Nobody knows the field, so it can come and go like an entry of a map.
#[test]
fn an_unknown_field_that_came_and_went_is_not_in_the_way() {
    let mut scene = some_scene(5);
    let id = scene.id("a");
    let runner = scene.registry.get("GraphRunner").expect("known").ty;
    scene
        .run(change(id, "GraphRunner", Some(runner.default_value())))
        .expect("done");
    let before = scene.text();
    let raw = Some(Value::Raw("7".into()));
    let future = |value| Change {
        path: vec![Step::Field("future".into())],
        ..whole(id, "GraphRunner", value)
    };
    let off = field(id, "GraphRunner", "enabled", Value::Bool(false));
    scene.edit(ChangeCommand::new(vec![future(raw.clone()), off], "Set"));
    scene.edit(ChangeCommand::new(vec![future(None)], "Set"));
    let after = scene.text();
    scene.undo();
    assert_eq!(scene.text(), before);
    scene.redo();
    assert_eq!(scene.text(), after);
    // Without anything else it is no edit.
    scene.finish();
    scene.edit(ChangeCommand::new(vec![future(raw)], "Set"));
    scene.edit(ChangeCommand::new(vec![future(None)], "Set"));
    assert_eq!(scene.finish(), [""; 0]);
}

/// The order of the fields that nobody knows is part of the file.
#[test]
fn the_order_of_unknown_fields_comes_back() {
    let mut scene = some_scene(5);
    let id = scene.id("a");
    let camera = scene.registry.get("Camera").expect("known").ty;
    let text = "(fov: 50.0, future_a: 1, future_b: 2)";
    let value = camera.read(&schema::Node::parse(text).expect("a text"), "type");
    scene
        .run(change(id, "Camera", Some(value.clone())))
        .expect("done");
    let before = scene.text();
    let mut swapped = value.clone();
    let fields = swapped.fields_mut().expect("a struct");
    let last = fields.len() - 1;
    fields.swap(last - 1, last);
    let mut less = value;
    assert!(less.put(&[Step::Field("future_a".into())], None));
    for other in [swapped, less.clone()] {
        scene.edit(change(id, "Camera", Some(other)));
        assert_eq!(scene.finish().len(), 1);
        assert_ne!(scene.text(), before);
        scene.undo();
        assert_eq!(scene.text(), before);
    }

    // Another field, from outside the history, is no part of that.
    let entity = scene.find("a");
    let less = change(id, "Camera", Some(less));
    scene.edit(less);
    scene.finish();
    let camera = scene.world.get::<&mut Camera>(entity);
    camera.expect("there").fov = 33.0;
    scene.undo();
    assert_eq!(scene.text(), before.replace("fov: 50.0", "fov: 33.0"));
}

/// The place of a field says nothing about those after it, which something outside the
/// history changed or took away.
#[test]
fn a_field_comes_back_to_its_place_and_leaves_the_others_alone() {
    let key = |key: &str| [Step::Field(key.to_string().into())];
    let raw = |text: &str| Some(Value::Raw(text.into()));
    let name = |id, name: &str| Change {
        id,
        part: Part::Name,
        path: Vec::new(),
        value: Some(Value::Text(name.into())),
    };
    let text = "(future_a: 1, future_b: 2, future_c: 3)";
    let text = schema::Node::parse(text).expect("a text");
    for (outside, in_two_steps) in [(raw("9"), false), (None, false), (raw("9"), true)] {
        let mut scene = some_scene(5);
        let (id, entity) = (scene.id("a"), scene.find("a"));
        let camera = scene.registry.get("Camera").expect("known");
        let start = camera.ty.read(&text, "type");
        let put = |scene: &mut Scene| {
            let camera = scene.registry.get("Camera").expect("known");
            let mut now = camera.read(&scene.world, entity).expect("there");
            assert!(now.put(&key("future_b"), outside.clone()));
            assert!(camera.insert(&mut scene.world, entity, &now));
        };
        scene
            .run(change(id, "Camera", Some(start.clone())))
            .expect("done");
        let less = Change {
            path: key("future_a").to_vec(),
            ..whole(id, "Camera", None)
        };
        if in_two_steps {
            let steps = [vec![name(id, "b"), less], vec![name(id, "c")]];
            for (at, changes) in steps.into_iter().enumerate() {
                scene.edit(ChangeCommand::new(changes, "Rename"));
                if at == 0 {
                    put(&mut scene);
                }
            }
        } else {
            scene.edit(ChangeCommand::new(vec![less], "Remove"));
            put(&mut scene);
        }
        assert_eq!(scene.finish().len(), 1);
        scene.undo();
        assert_eq!(scene.id("a"), id);
        let mut expected = start;
        assert!(expected.put(&key("future_b"), outside));
        let camera = scene.registry.get("Camera").expect("known");
        let now = camera.read(&scene.world, entity).expect("there");
        assert_eq!(now, expected);
        let names = |value: &Value| {
            let fields = value.fields().expect("a struct").iter();
            fields.map(|(name, _)| name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(names(&now), names(&expected));
    }
}

/// The scene is not as its file then, though the history is back where it was saved.
#[test]
fn an_undo_that_leaves_something_out_is_unsaved() {
    let float = |x| Value::Choice("Float".into(), vec![("value".into(), Value::F32(x))]);
    let path = vec![Step::Field("values".into()), Step::Key("speed".into())];
    for with_name in [false, true] {
        let mut scene = some_scene(5);
        let (id, entity) = (scene.id("a"), scene.find("a"));
        let runner = scene.registry.get("GraphRunner").expect("known").ty;
        let mut start = runner.default_value();
        assert!(start.put(&path, Some(float(1.0))));
        scene
            .run(change(id, "GraphRunner", Some(start.clone())))
            .expect("done");
        scene.history.mark_saved();
        let below = [&path[..], &[Step::Case("Float".into())]].concat();
        let speed = Change {
            path: [&below[..], &[Step::Field("value".into())]].concat(),
            ..whole(id, "GraphRunner", Some(Value::F32(2.0)))
        };
        let name = Change {
            part: Part::Name,
            path: Vec::new(),
            value: Some(Value::Text("b".into())),
            ..speed.clone()
        };
        let changes = [vec![speed], if with_name { vec![name] } else { vec![] }].concat();
        scene.edit(ChangeCommand::new(changes, "Set Speed"));
        scene.finish();
        // All of it comes back, twice.
        for _ in 0..2 {
            scene.undo();
            assert!(!scene.history.is_dirty());
            scene.redo();
            assert!(scene.history.is_dirty());
        }
        let component = scene.registry.get("GraphRunner").expect("known");
        let mut now = start;
        assert!(now.put(&path, None));
        assert!(component.insert(&mut scene.world, entity, &now));
        scene.undo();
        assert_eq!(scene.id("a"), id);
        assert!(scene.history.is_dirty());
        scene.redo();
        assert!(scene.history.is_dirty());
        scene.undo();
        assert!(scene.history.is_dirty());
        scene.history.mark_saved();
        assert!(!scene.history.is_dirty());
    }
}

/// Something else took away what an edit changed. That stays, and the history goes on.
#[test]
fn what_is_gone_is_not_in_the_way_of_an_undo() {
    let mut scene = some_scene(5);
    let (id, entity) = (scene.id("a"), scene.find("a"));
    let float = |x| Value::Choice("Float".into(), vec![("value".into(), Value::F32(x))]);
    let int = schema::Node::parse("(values: {\"speed\": (type: \"Int\", value: 3)})");
    let runner = scene.registry.get("GraphRunner").expect("known").ty;
    let int = runner.read(&int.expect("a text"), "type");
    let path = vec![Step::Field("values".into()), Step::Key("speed".into())];
    let mut start = runner.default_value();
    assert!(start.put(&path, Some(float(1.0))));
    scene
        .run(change(id, "GraphRunner", Some(start.clone())))
        .expect("done");
    for other in [None, int.at(&path).cloned()] {
        let name = |name: &str| Change {
            id,
            part: Part::Name,
            path: Vec::new(),
            value: Some(Value::Text(name.into())),
        };
        let speed = Change {
            path: path.clone(),
            ..whole(id, "GraphRunner", Some(float(2.0)))
        };
        scene.edit(ChangeCommand::new(vec![name("b"), speed], "Rename"));
        let mut now = start.clone();
        assert!(now.put(&path, other));
        let component = scene.registry.get("GraphRunner").expect("known");
        assert!(component.insert(&mut scene.world, entity, &now));
        scene.edit(ChangeCommand::new(vec![name("c")], "Rename"));
        scene.undo();
        assert_eq!(scene.id("a"), id);
        let component = scene.registry.get("GraphRunner").expect("known");
        assert_eq!(component.read(&scene.world, entity), Some(now));
        assert!(component.insert(&mut scene.world, entity, &start));
    }
    scene.undo();
    assert!(scene.world.get::<&GraphRunner>(entity).is_err());
}

#[test]
fn a_command_that_changes_nothing_is_no_entry() {
    let mut scene = some_scene(5);
    let id = scene.id("a");
    let entity = scene.find("a");
    let place = scene.doc().place_of(entity).expect("one");
    scene.run(ChangeCommand::rename(id, "b")).expect("done");
    scene.undo();
    assert!(!scene.history.is_dirty() && scene.history.can_redo());
    scene.run(ChangeCommand::rename(id, "a")).expect("done");
    scene.run(MoveCommand::new(id, place)).expect("done");
    let nobody = DeleteCommand::new(&scene.doc(), &[], "Delete");
    scene.run(nobody).expect("done");
    assert!(!scene.history.is_dirty() && !scene.history.can_undo());
    scene.redo();
    assert_eq!(scene.id("b"), id);
}

/// It would make a file that nobody can read.
#[test]
fn a_value_that_no_file_can_have_is_refused() {
    let mut scene = some_scene(5);
    let id = scene.id("a");
    let camera = scene.registry.get("Camera").expect("known").ty;
    scene
        .run(change(id, "Camera", Some(camera.default_value())))
        .expect("done");
    let before = scene.text();
    let big = schema::Int {
        value: i128::MAX,
        ty: schema::IntType::I32,
    };
    for (key, value) in [
        ("fov", Value::Raw(")".into())),
        ("fov", Value::Raw("1, near: 2".into())),
        ("fov", Value::Raw("1 // one".into())),
        ("fov", Value::Raw("".into())),
        ("future", Value::Raw("(".into())),
        ("priority", Value::Int(big)),
        // The key of the component is there already.
        ("type", Value::Raw("7".into())),
    ] {
        let change = field(id, "Camera", key, value.clone());
        let command = ChangeCommand::new(vec![change], "Set");
        assert!(scene.run(command).is_err(), "{key}: {value:?}");
        assert_eq!(scene.text(), before);
    }
    let odd = field(id, "Camera", "fov", Value::Raw("Wide(2)".into()));
    scene
        .run(ChangeCommand::new(vec![odd], "Set"))
        .expect("done");
    assert!(scene.text().contains("fov: Wide(2)"));
}

/// A component that its own type refuses is kept as the file has it. No edit may put
/// another one in its place: an undo could not bring it back.
#[test]
fn a_component_that_is_refused_is_not_written_over() {
    #[derive(Debug, Default, schema::Schema)]
    #[schema(fits = is_even)]
    struct Even {
        number: i32,
    }
    fn is_even(even: &Even) -> bool {
        even.number % 2 == 0
    }
    let mut scene = some_scene(5);
    scene.registry.add::<Even>();
    let odd = schema::Node::parse("(number: 3)").expect("a text");
    let even = scene.registry.get("Even").expect("known");
    let (a, id) = (scene.find("a"), scene.id("a"));
    let odd = even.ty.read(&odd, "type");
    let mut parts = scene.registry.build([(&even.ty.key, &odd)]);
    let _ = scene.world.insert(a, parts.build());
    let before = scene.text();
    assert!(before.contains("number: 3"));
    let new = Some(even.ty.default_value());
    assert!(scene.run(change(id, "Even", new)).is_err());
    assert_eq!(scene.text(), before);
}

/// Every field of every component can be changed, and each component can come and go.
#[test]
fn any_change_of_a_component_can_be_undone() {
    let mut dice = schema::sample::Dice::new(11);
    let registry = with_plugin();
    for component in registry.iter() {
        let key: &'static str = match &component.ty.key {
            std::borrow::Cow::Borrowed(key) => key,
            std::borrow::Cow::Owned(key) => panic!("{key}"),
        };
        for _ in 0..10 {
            let mut scene = Scene::new(500);
            scene.registry = with_plugin();
            scene.spawn("e", None);
            let id = scene.id("e");
            let mut texts = vec![scene.text()];
            let (old, new) = (dice.of_type(component.ty, 0), dice.of_type(component.ty, 0));
            let mut changes = vec![whole(id, key, Some(old.clone()))];
            for (name, value) in new.fields().expect("a struct") {
                let path = vec![Step::Field(name.clone())];
                changes.push(Change {
                    path,
                    ..whole(id, key, Some(value.clone()))
                });
            }
            changes.push(whole(id, key, None));
            for change in changes {
                scene.edit(ChangeCommand::new(vec![change], "Change"));
                if !scene.finish().is_empty() {
                    texts.push(scene.text());
                }
            }
            let last = texts.len() - 1;
            for step in (0..last).rev() {
                assert!(scene.undo().is_some());
                assert_eq!(scene.text(), texts[step], "{key}, undo to {step}");
            }
            assert!(scene.undo().is_none() && !scene.history.is_dirty());
            for text in &texts[1..] {
                assert!(scene.redo().is_some());
                assert_eq!(&scene.text(), text, "{key}");
            }
        }
    }
}

#[test]
fn nothing_done_while_playing_enters_the_history() {
    let mut scene = some_scene(5);
    let id = scene.id("a");
    scene.run(ChangeCommand::rename(id, "before")).unwrap();
    scene.history.mark_saved();
    scene.history.set_recording(false);
    scene.run(ChangeCommand::rename(id, "game")).unwrap();
    assert!(!scene.history.can_undo() && scene.undo().is_none());
    scene.history.set_recording(true);
    assert!(!scene.history.is_dirty());
    assert_eq!(scene.history.undo_description(), Some("Rename before"));
}

/// What no command made is in the file, too, and gets an id.
#[test]
fn an_entity_from_elsewhere_is_in_the_tree_and_in_the_file() {
    let mut scene = some_scene(5);
    let bare = scene.world.spawn(());
    let child = scene.world.spawn((Name::new("child"),));
    set_parent(&mut scene.world, child, bare);
    let lost = scene.world.spawn((
        Name::new("lost"),
        MissingParent {
            name: "gone".into(),
            guid: Some(Uuid::new_v4().to_string()),
            ..Default::default()
        },
    ));
    assert!(scene.text().contains(r#"parent_name: "gone""#));
    scene.doc().sync();
    assert!(id_of(&scene.world, bare).is_some() && id_of(&scene.world, lost).is_some());
    let before = scene.text();
    let count = before.matches("guid: Some(").count();
    assert_eq!(
        count,
        scene.world.len() as usize + 1 + 5,
        "with the parents"
    );

    let read = read_scene(&scene.registry, &before, "").expect("reads");
    let of = |name: &str| {
        let named = read.file.entities.iter().position(|e| e.name == name);
        &read.parents[named.expect("in the file")]
    };
    assert!(
        matches!(of("child"), ParentInFile::Entity(_)),
        "a parent without a name"
    );

    // Another place among the roots gives it no parent. A parent does.
    scene.drop_on("lost", "a", DropMode::InsertAbove);
    assert!(scene.world.get::<&MissingParent>(lost).is_ok());
    scene.drop_on("lost", "a", DropMode::MakeChild);
    assert!(scene.world.get::<&MissingParent>(lost).is_err());
    scene.undo();
    scene.undo();
    assert_eq!(scene.text(), before);
    scene.delete(&["lost"]);
    scene.undo();
    assert_eq!(scene.text(), before);
}

/// It is below the instance only because the part of the prefab is gone.
#[test]
fn a_child_of_a_lost_part_stays_where_it_is_moved() {
    let mut scene = some_scene(9);
    let (a, instance) = (scene.find("a"), scene.id("a").to_string());
    for name in ["sign", "other"] {
        let child = scene.spawn(name, Some(a));
        let lost = MissingParent {
            name: "arm".into(),
            guid: Some(Uuid::new_v4().to_string()),
            instance: Some(instance.clone()),
        };
        scene.world.insert_one(child, lost).expect("there");
    }
    let is_lost = |scene: &Scene| {
        let sign = scene.find("sign");
        scene.world.get::<&MissingParent>(sign).is_ok()
    };
    scene.play_and_stop();
    let before = scene.text();
    // Another place among the children says nothing about the part.
    assert!(scene.drop_on("sign", "other", DropMode::InsertBelow));
    assert!(is_lost(&scene));

    // Out of the instance.
    scene.undo();
    for (target, mode) in [("a", DropMode::InsertBelow), ("e", DropMode::MakeChild)] {
        assert!(scene.drop_on("sign", target, mode));
        assert!(!is_lost(&scene), "{target}");
        let moved = scene.tree();
        scene.play_and_stop();
        assert_eq!(scene.tree(), moved);
        scene.undo();
        assert_eq!(scene.text(), before);
    }
}

/// Numbers that look random, and are the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }
}

fn random_edit(scene: &mut Scene, dice: &mut Dice, number: usize) -> bool {
    let all: Vec<Entity> = scene.world.iter().map(|e| e.entity()).collect();
    let pick = |dice: &mut Dice| (!all.is_empty()).then(|| all[dice.roll(all.len())]);
    let (Some(one), Some(other)) = (pick(dice), pick(dice)) else {
        return false;
    };
    let id = id_of(&scene.world, one).expect("an id");
    let kind = dice.roll(10);
    let folders: Vec<Uuid> = scene.roots.editor().folders().keys().copied().collect();
    let folder = (!folders.is_empty()).then(|| folders[dice.roll(folders.len())]);
    let doc = scene.doc();
    let done = match kind {
        0 => {
            let position = Vec3::splat(number as f32 / 3.0).to_value();
            let command =
                ChangeCommand::new(vec![field(id, "Transform", "position", position)], "Move");
            scene.run(command)
        }
        1 => scene.run(ChangeCommand::rename(id, format!("name {number}"))),
        2 | 3 => {
            let modes = [
                DropMode::InsertAbove,
                DropMode::MakeChild,
                DropMode::InsertBelow,
            ];
            let Some(place) = doc.drop_place(one, other, modes[dice.roll(3)]) else {
                return false;
            };
            scene.run(MoveCommand::new(id, place))
        }
        // Few enough that something is left.
        4 if all.len() > 8 => {
            let roots = doc.topmost(|e| e == one || e == other);
            // They can have all the others under them.
            if roots.len() == doc.roots.order().len() {
                return false;
            }
            let command = DeleteCommand::new(&doc, &roots, "Delete");
            scene.run(command)
        }
        7 => {
            let flag = [Flag::Hidden, Flag::Locked][dice.roll(2)];
            let change = OutlinerEdit::Flag(flag, folder.unwrap_or(id), dice.roll(2) == 0);
            scene.run(OutlinerCommand::new(vec![change], "Flag"))
        }
        8 => {
            let (name, parent) = (format!("folder {number}"), folder);
            let new = Uuid::from_u128(number as u128 + 1);
            let made = OutlinerEdit::Folder(new, Some(Folder { name, parent }));
            let is_root = doc.roots.order().contains(&one);
            let inside = is_root.then_some(OutlinerEdit::Inside(id, Some(new)));
            let changes = std::iter::once(made).chain(inside).collect();
            scene.run(OutlinerCommand::new(changes, "New Folder"))
        }
        9 => {
            let target = match dice.roll(3) {
                0 => DropTarget::Row(other, DropMode::InsertAbove),
                1 => DropTarget::Folder(folder),
                _ => DropTarget::Folder(None),
            };
            let three = [one, pick(dice).unwrap_or(one)];
            let sources = doc.topmost(|e| three.contains(&e));
            let moves = doc.drop_places(&sources, target);
            scene.run(MoveCommand::all(moves))
        }
        _ if all.len() < 60 => {
            let roots = doc.topmost(|e| e == one || e == other);
            let data = |&root: &Entity| serialize_subtree(doc.registry, doc.world, root);
            let subtrees: Vec<_> = roots.iter().map(data).collect();
            let parent = doc.world.get::<&Parent>(other).ok().map(|p| p.0);
            let places = vec![doc.end_of(parent); subtrees.len()];
            let command = SpawnCommand::new(&doc, "Paste", &subtrees, places);
            scene.run(command)
        }
        _ => return false,
    };
    done.is_ok()
}

#[test]
fn two_hundred_edits_undone_and_done_again_are_the_same_bytes() {
    for (seed, play) in [(1, false), (2, false), (3, true), (4, true)] {
        let mut scene = some_scene(250);
        let mut dice = Dice(0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(seed));
        let first = scene.text();
        let mut texts = vec![first.clone()];
        for number in 0.. {
            if texts.len() > 200 {
                break;
            }
            assert!(number < 5000, "too few of them can be done");
            // One that changes nothing is no step of the history.
            let done = random_edit(&mut scene, &mut dice, number);
            if done && texts.last() != Some(&scene.text()) {
                texts.push(scene.text());
            }
        }
        let steps = texts.len() - 1;
        for step in (0..steps).rev() {
            if play && step % 20 == 0 {
                scene.play_and_stop();
            }
            assert!(scene.undo().is_some());
            assert_eq!(scene.text(), texts[step], "seed {seed}, undo to {step}");
        }
        assert!(scene.undo().is_none() && !scene.history.is_dirty());
        for (step, text) in texts.iter().enumerate().skip(1) {
            if play && step % 20 == 0 {
                scene.play_and_stop();
            }
            assert!(scene.redo().is_some());
            assert_eq!(&scene.text(), text, "seed {seed}, redo to {step}");
        }
        assert!(scene.redo().is_none());
    }
}

/// The part of the text of a scene that is the entity with this id.
fn entity_text(scene: &Scene, id: Uuid) -> String {
    let text = scene.text();
    let start = format!("guid: Some(\"{id}\"),\n");
    let (_, rest) = text.split_once(&start).expect("in the file");
    let (entity, _) = rest.split_once("\n        ),\n").expect("its end");
    entity.to_string()
}

/// What nobody knows goes wherever the object goes that has it.
#[test]
fn what_nobody_knows_survives_every_edit() {
    let mut scene = Scene::new(50);
    let file = include_str!("data/kept.scene");
    let loaded = load_scene_from_string(&scene.registry, &mut scene.world, file, "");
    scene.roots = Roots::new(loaded.expect("loads").roots);
    let first = scene.text();
    let id = scene.id("Odd");
    let before = entity_text(&scene, id);

    // An edit in a component that has such parts.
    let there = Vec3::new(4.0, 2.0, 3.0).to_value();
    let moved = ChangeCommand::new(vec![field(id, "Transform", "position", there)], "Move");
    scene.run(moved).expect("moved");
    let moved = entity_text(&scene, id);
    assert_eq!(moved, before.replace("(1.0, 2.0, 3.0)", "(4.0, 2.0, 3.0)"));
    assert_ne!(moved, before);

    scene.play_and_stop();
    assert_eq!(entity_text(&scene, id), moved);
    scene.delete(&["Odd"]);
    assert!(!scene.text().contains("Wings"));
    scene.undo();
    assert_eq!(entity_text(&scene, id), moved);

    scene.duplicate(&["Odd"]);
    let mut query = scene.world.query::<(&Name, &EntityGuid)>();
    let copy = query
        .iter()
        .find(|(_, (name, i))| name.0 == "Odd" && i.0 != id);
    let copy = copy.expect("a copy").1 .1 .0;
    drop(query);
    let its_own = moved.replace(&id.to_string(), &copy.to_string());
    assert_eq!(entity_text(&scene, copy), its_own);
    scene.play_and_stop();
    assert_eq!(entity_text(&scene, copy), its_own);

    scene.undo();
    scene.undo();
    scene.undo();
    assert_eq!(scene.text(), first);
}

/// A move replaces a position that nobody knows, and its undo brings it back.
#[test]
fn a_move_that_is_undone_leaves_what_nobody_knows() {
    let mut scene = Scene::new(50);
    let file = r#"(version: 1, name: "s", entities: [(name: "e", components: [
        (type: "Transform", position: Socket("hand"), pivot: 1)])])"#;
    let loaded = load_scene_from_string(&scene.registry, &mut scene.world, file, "");
    scene.roots = Roots::new(loaded.expect("loads").roots);
    let before = scene.text();
    assert!(before.contains("Socket(\"hand\")"));
    // As the gizmo does it.
    let view = SceneView::new(&scene.world);
    let moved = ChangeCommand::transform(view, scene.find("e"), &Transform::new(Vec3::X));
    scene.edit(moved.expect("somewhere else"));
    assert_eq!(scene.history.undo_description(), Some("Move e"));
    let moved = scene.text();
    assert!(!moved.contains("Socket") && moved.contains("pivot: 1"));
    scene.play_and_stop();
    assert_eq!(scene.text(), moved);
    for _ in 0..2 {
        scene.undo();
        assert_eq!(scene.text(), before);
        scene.play_and_stop();
        assert_eq!(scene.text(), before);
        scene.redo();
        assert_eq!(scene.text(), moved);
    }
}

#[test]
fn a_reference_in_a_component_of_a_plugin_that_is_off_follows_a_copy() {
    let mut scene = Scene::new(50);
    scene.registry = with_plugin();
    let (leader, follower) = (scene.spawn("leader", None), scene.spawn("follower", None));
    let whom = Some(scene.id("leader"));
    let follows = Follows { whom, speed: 2.0 };
    scene
        .world
        .insert_one(follower, follows.clone())
        .expect("there");
    let _ = leader;
    let of = |scene: &Scene, entity| {
        scene
            .world
            .get::<&Follows>(entity)
            .ok()
            .map(|f| (*f).clone())
    };

    scene.play_and_stop();
    assert_eq!(of(&scene, scene.find("follower")), Some(follows.clone()));
    scene.delete(&["leader", "follower"]);
    scene.undo();
    assert_eq!(of(&scene, scene.find("follower")), Some(follows.clone()));

    let old = scene.roots.order().to_vec();
    scene.duplicate(&["leader", "follower"]);
    let new: Vec<_> = scene.roots.order().to_vec();
    let new: Vec<_> = new.into_iter().filter(|e| !old.contains(e)).collect();
    let copy = new.iter().find_map(|&entity| of(&scene, entity));
    let copy = copy.expect("a copy of the follower");
    assert_ne!(copy.whom, whom);
    assert!(new.iter().any(|&e| id_of(&scene.world, e) == copy.whom));
    assert_eq!(copy.speed, 2.0);
}

/// All that an edit does with an object, for every component there is.
#[test]
fn any_component_survives_every_edit() {
    let mut dice = schema::sample::Dice::new(5);
    let registry = with_plugin();
    for component in registry.iter() {
        let mut scene = Scene::new(50);
        scene.registry = with_plugin();
        let mut values = Vec::new();
        for number in 0..40 {
            let value = dice.of_type(component.ty, 0);
            let entity = scene.spawn(&format!("e{number}"), None);
            assert!(component.insert(&mut scene.world, entity, &value));
            values.push(value);
        }
        let check = |scene: &Scene| {
            for (number, value) in values.iter().enumerate() {
                let entity = scene.find(&format!("e{number}"));
                let now = component.read(&scene.world, entity);
                assert_eq!(now.as_ref(), Some(value));
            }
        };
        let names: Vec<_> = (0..40).map(|number| format!("e{number}")).collect();
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        check(&scene);
        let before = scene.text();
        scene.play_and_stop();
        check(&scene);
        scene.delete(&names);
        assert!(scene.roots.order().is_empty());
        scene.undo();
        check(&scene);
        assert_eq!(scene.text(), before);
        // Every one of them is there once more.
        scene.duplicate(&names);
        let mut copies: Vec<_> = scene.roots.order().to_vec();
        copies.retain(|&entity| {
            let name = scene.world.get::<&Name>(entity).expect("named");
            entity != scene.find(&name.0)
        });
        assert_eq!(copies.len(), 40);
        for entity in copies {
            let name = scene.world.get::<&Name>(entity).expect("named").0.clone();
            let number: usize = name[1..].parse().expect("a number");
            let copy = component.read(&scene.world, entity);
            assert_eq!(copy.as_ref(), Some(&values[number]));
        }
    }
}

/// Whether each object with all three parts has a body and a collider of its own, and
/// no other one says that it has.
fn check_handles(scene: &Scene, physics: &PhysicsWorld, step: &str) {
    type Parts<'a> = (
        Option<&'a Transform>,
        Option<&'a RigidBody>,
        Option<&'a Collider>,
    );
    let mut seen = std::collections::HashSet::new();
    for (_, (transform, body, collider)) in scene.world.query::<Parts>().iter() {
        let is_whole = transform.is_some() && body.is_some() && collider.is_some();
        let body = body.and_then(RigidBody::physics_handle);
        let collider = collider.and_then(Collider::physics_handle);
        assert_eq!(
            (body.is_some(), collider.is_some()),
            (is_whole, is_whole),
            "{step}"
        );
        let Some((body, collider)) = body.zip(collider) else {
            continue;
        };
        assert!(seen.insert(body), "{step}");
        assert_eq!(
            physics.rigid_body_set[body].colliders(),
            [collider],
            "{step}"
        );
    }
    assert_eq!(seen.len(), physics.rigid_body_set.len(), "{step}");
}

/// Each body with its colliders, in an order that does not depend on how it was made.
fn bodies(physics: &PhysicsWorld) -> Vec<String> {
    let mut all: Vec<String> = physics
        .rigid_body_set
        .iter()
        .map(|(_, body)| {
            let colliders: Vec<_> = body
                .colliders()
                .iter()
                .map(|&handle| &physics.collider_set[handle])
                .map(|c| {
                    (
                        c.shape().as_typed_shape(),
                        c.position(),
                        c.material(),
                        c.is_sensor(),
                    )
                })
                .map(|parts| format!("{parts:?}"))
                .collect();
            format!(
                "{:?} {:?} {} {} {} {} {:?} {colliders:?}",
                body.body_type(),
                body.position(),
                body.linear_damping(),
                body.angular_damping(),
                body.gravity_scale(),
                body.is_ccd_enabled(),
                body.locked_axes(),
            )
        })
        .collect();
    all.sort();
    all
}

/// The bodies that this scene gets when it is loaded from its file.
fn bodies_of_file(scene: &Scene) -> Vec<String> {
    let mut world = World::new();
    load_scene_from_string(&scene.registry, &mut world, &scene.text(), "").expect("loads");
    let mut physics = PhysicsWorld::new();
    rebuild_bodies_from_world(&mut physics, &mut world);
    bodies(&physics)
}

#[test]
fn the_bodies_are_those_of_the_scene_after_every_edit() {
    let mut dice = schema::sample::Dice::new(5);
    let mut pick = Dice(5);
    let mut scene = Scene::new(500);
    let mut physics = PhysicsWorld::new();
    // The same edits while physics is off, which is turned on at the end.
    let mut quiet = Scene::new(500);
    for scene in [&mut scene, &mut quiet] {
        let parent = scene.spawn("parent", None);
        scene.spawn("box", Some(parent));
        scene.spawn("floor", None);
    }
    let mut seen = std::collections::HashSet::new();
    let mut check = |scene: &Scene, step: &str| {
        physics.follow(&scene.world);
        let now = bodies(&physics);
        assert_eq!(now, bodies_of_file(scene), "{step}");
        assert_eq!(physics.collider_set.len(), now.len(), "{step}");
        check_handles(scene, &physics, step);
        seen.insert(now.len());
    };
    check(&scene, "start");

    let names = ["parent", "box", "floor"];
    for round in 0..60 {
        let key = ["Transform", "RigidBody", "Collider"][pick.roll(3)];
        let ty = scene.registry.get(key).expect("registered").ty;
        let removed = key != "Transform" && pick.roll(3) == 0;
        let value = (!removed).then(|| dice.of_type(ty, 0));
        for scene in [&mut scene, &mut quiet] {
            let id = scene.id(names[round % 3]);
            scene.edit(change(id, key, value.clone()));
            scene.finish();
        }
        check(&scene, &format!("edit {round}"));
    }
    // It comes back as it was before the bodies are looked at again.
    scene.undo();
    scene.redo();
    check(&scene, "there and back");
    for scene in [&mut scene, &mut quiet] {
        scene.delete(&["parent"]);
    }
    check(&scene, "delete");
    while scene.undo().is_some() {
        quiet.undo();
        check(&scene, "undo");
    }
    while scene.redo().is_some() {
        quiet.redo();
        check(&scene, "redo");
    }
    scene.undo();
    quiet.undo();
    check(&scene, "the parent is back");
    assert!(seen.len() > 2, "bodies came and went: {seen:?}");

    let mut late = PhysicsWorld::new();
    late.follow(&quiet.world);
    check_handles(&quiet, &late, "turned on");
    assert_eq!(bodies(&late), bodies_of_file(&quiet));
    assert_eq!(bodies(&late), bodies_of_file(&scene));
}

/// What this build does not know, or cannot read, stays in the file. It can go, and an undo
/// brings the same back.
#[test]
fn a_component_that_this_build_cannot_make_can_go() {
    #[derive(Debug, Default, schema::Schema)]
    #[schema(fits = is_even)]
    struct Even {
        number: i32,
    }
    fn is_even(even: &Even) -> bool {
        even.number % 2 == 0
    }
    let mut scene = Scene::new(50);
    scene.registry.add::<Even>();
    let file = r#"(version: 1, name: "s", entities: [(name: "e", components: [
        (type: "Hologram", lens: Round("x", 2), power: 3),
        (type: "Transform", scale: (1.0, 2.0, 3.0)),
        (type: "Even", number: 3),
        (type: "Smoke")])])"#;
    let loaded = load_scene_from_string(&scene.registry, &mut scene.world, file, "");
    scene.roots = Roots::new(loaded.expect("loads").roots);
    let mut texts = vec![scene.text()];
    let remove = |scene: &Scene, key: &str| {
        let entities = [scene.find("e")];
        let targets = Targets {
            scene: SceneView::new(&scene.world),
            registry: &scene.registry,
            entities: &entities,
        };
        assert!(targets.add(key).is_err(), "{key}");
        targets.remove(key).expect("one object")
    };
    for (key, inside) in [
        ("Hologram", r#"Round("x", 2)"#),
        ("Even", "number: 3"),
        ("Smoke", "Smoke"),
    ] {
        assert!(scene.text().contains(inside), "{key}");
        let done = scene.run(remove(&scene, key)).expect("done");
        assert_eq!(done.description, format!("Remove {key} from e"));
        assert!(!scene.text().contains(inside), "{key}");
        texts.push(scene.text());
    }
    scene.play_and_stop();
    for text in texts.iter().rev().skip(1) {
        scene.undo();
        assert_eq!(scene.text(), *text);
    }
    for text in &texts[1..] {
        scene.redo();
        assert_eq!(scene.text(), *text);
    }
    assert!(scene.registry.read(&scene.world, scene.find("e")).len() == 1);
}

/// All of them, or none, and one entry.
#[test]
fn several_objects_are_edited_together() {
    let mut scene = some_scene(5);
    let entities = ["a", "b"].map(|name| scene.find(name));
    let runner = scene.registry.get("GraphRunner").expect("known").ty;
    let graph = |text: &str| Some(Value::Text(text.into()));
    let path = || vec![Step::Field("graph".into())];
    assert!(targets(&scene, &entities[..1]).add("Sky").is_ok());
    assert!(
        targets(&scene, &entities).add("Sky").is_err(),
        "one at most"
    );
    let id = scene.id("a");
    scene
        .run(change(id, "GraphRunner", Some(runner.default_value())))
        .expect("done");
    let set = targets(&scene, &entities).set("GraphRunner", path(), graph("x.graph"));
    assert!(set.is_err(), "one has none");
    let remove = targets(&scene, &entities).remove("GraphRunner");
    assert!(remove.is_err(), "one has none");

    let before = scene.text();
    let add = targets(&scene, &entities).add("GraphRunner");
    let done = scene
        .run(add.expect("the other one gets it"))
        .expect("done");
    assert_eq!(done.description, "Add Graph Runner to 2 Entities");
    let added = scene.text();
    let set = targets(&scene, &entities).set("GraphRunner", path(), graph("x.graph"));
    scene.edit(set.expect("both have it"));
    assert_eq!(scene.finish(), ["Set Graph of 2 Entities"]);
    assert_eq!(scene.text().matches("x.graph").count(), 2);
    let remove = targets(&scene, &entities).remove("GraphRunner");
    scene.run(remove.expect("two")).expect("done");
    assert!(!scene.text().contains("GraphRunner"));
    scene.undo();
    scene.undo();
    assert_eq!(scene.text(), added);
    scene.undo();
    assert_eq!(scene.text(), before);

    let not_there = [entities[0], Entity::DANGLING];
    let remove = targets(&scene, &not_there).remove("GraphRunner");
    assert!(remove.is_err(), "all of them, or none");
}

fn targets<'a>(scene: &'a Scene, entities: &'a [Entity]) -> Targets<'a> {
    Targets {
        scene: SceneView::new(&scene.world),
        registry: &scene.registry,
        entities,
    }
}

/// The lights of an object go with its place, and come back with it.
#[test]
fn a_component_goes_with_those_that_need_it() {
    let mut scene = some_scene(20);
    let entities = [scene.find("a"), scene.find("b")];
    let run = |scene: &mut Scene, command: Result<ChangeCommand, _>| {
        let command = command.expect("both can");
        scene.run(command).expect("done").description
    };
    let light = targets(&scene, &entities[..1]).add("PointLight");
    run(&mut scene, light);
    let before = scene.text();
    let places = before.matches("type: \"Transform\"").count();
    let remove = targets(&scene, &entities).remove("Transform");
    let what = run(&mut scene, remove);
    assert_eq!(what, "Remove Transform and Point Light from 2 Entities");
    let without = scene.text();
    assert_eq!(without.matches("type: \"Transform\"").count(), places - 2);
    assert!(!without.contains("PointLight"));
    scene.undo();
    assert_eq!(scene.text(), before);
    scene.redo();
    assert_eq!(scene.text(), without);

    // A sound that is the same everywhere works without a place. A character does not.
    scene.undo();
    for key in ["AudioEmitter", "CharacterMovement", "RigidBody"] {
        let add = targets(&scene, &entities).add(key);
        run(&mut scene, add);
    }
    for (entity, spatial) in entities.into_iter().zip([true, false]) {
        let mut emitter = scene.world.get::<&mut AudioEmitter>(entity).expect("added");
        emitter.spatial = spatial;
    }
    let before = scene.text();
    let remove = targets(&scene, &entities).remove("Transform");
    assert_eq!(
        run(&mut scene, remove),
        "Remove Transform, Point Light, Rigid Body, Character Movement and Audio Emitter from 2 \
         Entities"
    );
    let has_sound = entities.map(|it| scene.world.get::<&AudioEmitter>(it).is_ok());
    assert_eq!(has_sound, [false, true]);
    let text = scene.text();
    assert!(!text.contains("CharacterMovement") && !text.contains("RigidBody"));
    scene.undo();
    assert_eq!(scene.text(), before);
    for _ in 0..3 {
        scene.undo();
    }
    let remove = targets(&scene, &entities).remove("Transform");
    run(&mut scene, remove);
    assert_eq!(scene.text(), without);

    // And one brings the other.
    let light = targets(&scene, &entities[1..]).add("SpotLight");
    assert_eq!(run(&mut scene, light), "Add Spot Light to b");
    let with = scene.text();
    assert_eq!(with.matches("type: \"Transform\"").count(), places - 1);
    scene.undo();
    assert_eq!(scene.text(), without);
}

/// What the gizmo does with a selection: each step is of all of them, and the drag is one edit.
#[test]
fn a_drag_of_twenty_is_undone_at_once_to_the_same_bytes() {
    let mut scene = Scene::new(10);
    let mut selection = Selection::new();
    for i in 0..19 {
        let entity = scene.spawn(&format!("box {i}"), None);
        let at = Transform::new(Vec3::new(0.1 * i as f32, 1.0 / 3.0, -7.7));
        scene.world.insert_one(entity, at).expect("there");
        selection.add(entity);
    }
    let parent = scene.find("box 7");
    let child = scene.spawn("child", Some(parent));
    selection.add(child);
    let before = scene.text();
    let of_child = *scene.world.get::<&Transform>(child).expect("there");

    let moved = selection.topmost(&scene.world);
    assert_eq!((selection.count(), moved.len()), (20, 19));
    for step in 1..=5 {
        let to = moved.iter().enumerate().map(|(place, &entity)| {
            let mut to = *scene.world.get::<&Transform>(entity).expect("there");
            // The first one comes back to where it was on the way.
            to.position.x += if place == 0 && step == 3 { 0.0 } else { 0.3 };
            to.rotation = glam::Quat::from_rotation_z(0.1 * step as f32);
            (entity, to)
        });
        let to: Vec<_> = to.collect();
        let command = ChangeCommand::transforms(SceneView::new(&scene.world), &to);
        scene.edit(command.expect("a step"));
    }
    assert_eq!(scene.finish(), ["Rotate 19 Entities"]);
    let after = scene.text();
    let same = *scene.world.get::<&Transform>(child).expect("there");
    assert_eq!(same.position, of_child.position, "it goes with its parent");
    for _ in 0..2 {
        assert!(scene.undo().is_some());
        assert_eq!(scene.text(), before);
        assert!(!scene.history.can_undo() && !scene.history.is_dirty());
        assert!(scene.redo().is_some());
        assert_eq!(scene.text(), after);
    }
}

#[test]
fn what_is_hidden_or_locked_is_undone_and_comes_back_after_play() {
    let mut scene = some_scene(9);
    let before = scene.text();
    let (a, e) = (scene.id("a"), scene.id("e"));
    let street = scene.folder("Street", None, &[]);
    let lamps = scene.folder("Lamps", Some(street), &["e"]);
    assert_eq!(scene.marked::<EditorHidden>(), [""; 0]);
    scene.sort(vec![OutlinerEdit::Flag(Flag::Hidden, street, true)]);
    // The folder of its folder is.
    assert_eq!(scene.marked::<EditorHidden>(), ["e"]);
    scene.sort(vec![
        OutlinerEdit::Flag(Flag::Hidden, a, true),
        OutlinerEdit::Flag(Flag::Locked, lamps, true),
        OutlinerEdit::Flag(Flag::Locked, a, true),
    ]);
    let done = scene.text();
    for _ in 0..2 {
        assert_eq!(scene.marked::<EditorHidden>(), ["a", "e"]);
        assert_eq!(scene.marked::<EditorLocked>(), ["a", "e"]);
        scene.play_and_stop();
        assert_eq!(scene.text(), done);
    }
    // What is below another one is in no folder.
    assert!(scene.drop_on("e", "a", DropMode::MakeChild));
    assert_eq!(scene.marked::<EditorHidden>(), ["a"]);
    scene.undo();
    assert_eq!(scene.text(), done);
    // One that is deleted comes back as it was.
    scene.delete(&["a", "e"]);
    assert_eq!(scene.marked::<EditorHidden>(), [""; 0]);
    scene.play_and_stop();
    scene.undo();
    assert_eq!(scene.text(), done);
    assert_eq!(scene.marked::<EditorHidden>(), ["a", "e"]);
    // The same again changes nothing.
    let same = vec![
        OutlinerEdit::Flag(Flag::Locked, a, true),
        OutlinerEdit::Inside(e, Some(lamps)),
    ];
    scene.sort(same);
    assert_eq!(scene.undo().expect("one").description, "Sort");
    assert_eq!(scene.marked::<EditorLocked>(), [""; 0]);
    while scene.undo().is_some() {}
    assert_eq!(scene.text(), before);
}

/// An importer can take an entity away and have another one with its id in the same frame.
#[test]
fn another_entity_in_the_place_of_one_has_its_marks() {
    let mut scene = some_scene(9);
    let parent = scene.find("a");
    let child = scene.spawn("child", Some(parent));
    let id = scene.id("child");
    let flags = [Flag::Hidden, Flag::Locked].map(|flag| OutlinerEdit::Flag(flag, id, true));
    scene.sort(flags.to_vec());
    assert_eq!(scene.marked::<EditorHidden>(), ["child"]);
    despawn_recursive(&mut scene.world, child);
    let other = (scene.world).spawn((Name::new("other"), EntityGuid(id), Transform::default()));
    assert!(set_parent(&mut scene.world, other, parent));
    assert_eq!(scene.marked::<EditorHidden>(), ["other"]);
    assert_eq!(scene.marked::<EditorLocked>(), ["other"]);
}

#[test]
fn a_folder_cannot_be_in_itself() {
    let mut scene = some_scene(9);
    let street = scene.folder("Street", None, &[]);
    let lamps = scene.folder("Lamps", Some(street), &[]);
    let before = scene.text();
    let into = |id: Uuid, parent: Uuid| {
        let (name, parent) = ("F".to_string(), Some(parent));
        OutlinerEdit::Folder(id, Some(Folder { name, parent }))
    };
    let new = Uuid::from_u128(5);
    for changes in [
        vec![into(street, lamps)],
        vec![into(new, new)],
        // None of them is done.
        vec![into(new, lamps), into(street, new)],
        // The first one is in one that comes after it.
        vec![into(new, Uuid::from_u128(6)), into(Uuid::from_u128(6), new)],
    ] {
        assert!(scene.run(OutlinerCommand::new(changes, "Sort")).is_err());
        assert_eq!(scene.text(), before);
    }
}

/// A prefab knows its parts by their ids, so it is the folder that gets another one.
#[test]
fn a_folder_with_the_id_of_an_entity_gets_another_one() {
    let mut scene = some_scene(9);
    let (a, b) = (scene.id("a"), scene.id("b"));
    let folder = |name: &str, parent| {
        let name = name.to_string();
        Some(Folder { name, parent })
    };
    let below = Uuid::from_u128(5);
    let mut editor = EditorData::default();
    editor.set(OutlinerEdit::Folder(a, folder("Street", None)));
    editor.set(OutlinerEdit::Folder(below, folder("Lamps", Some(a))));
    editor.set(OutlinerEdit::Inside(b, Some(a)));
    scene.roots = Roots::with(scene.roots.order().to_vec(), editor);
    scene.doc().sync();
    assert_eq!((scene.id("a"), scene.id("b")), (a, b));
    let editor = scene.roots.editor();
    let street = editor.folder_of(b).expect("in it");
    assert_ne!(street, a);
    assert_eq!(editor.folders()[&street].name, "Street");
    assert_eq!(editor.folders()[&below].parent, Some(street));
    assert_eq!(editor.folders().len(), 2);
}

/// While the game runs it is as in the package.
#[test]
fn play_shows_what_is_hidden() {
    let mut scene = some_scene(9);
    let a = scene.id("a");
    let flags = [Flag::Hidden, Flag::Locked].map(|flag| OutlinerEdit::Flag(flag, a, true));
    scene.sort(flags.to_vec());
    let selection = Selection::new();
    let mut doc = scene.doc();
    let _ = PlayModeSnapshot::take(&mut doc, "s", &selection);
    assert_eq!(scene.marked::<EditorHidden>(), [""; 0]);
    assert_eq!(scene.marked::<EditorLocked>(), ["a"]);
}

#[test]
fn several_move_together_and_go_back_together() {
    let mut scene = Scene::new(20);
    for name in ["a", "b", "c", "d", "e"] {
        scene.spawn(name, None);
    }
    let row = |scene: &Scene, name: &str, mode| DropTarget::Row(scene.find(name), mode);
    let before = scene.text();
    let steps: [(&[&str], &str, DropMode, &str); 6] = [
        (&["a", "c"], "d", DropMode::InsertBelow, "b d a c e"),
        (&["a", "e"], "b", DropMode::InsertAbove, "a e b c d"),
        (&["b", "d"], "e", DropMode::MakeChild, "a c e(b d)"),
        // Next to one of themselves.
        (&["b", "d"], "d", DropMode::InsertBelow, "a c b d e"),
        (&["a", "b"], "b", DropMode::InsertAbove, "a b c d e"),
        (&["b", "c"], "a", DropMode::InsertBelow, "a b c d e"),
    ];
    for (names, target, mode, expected) in steps {
        let target = row(&scene, target, mode);
        let moved = scene.drop_all(names, target);
        assert_eq!(scene.tree(), expected);
        assert_eq!(moved, expected != "a b c d e", "nothing to undo");
        if moved {
            let after = scene.text();
            scene.undo();
            assert_eq!(scene.text(), before);
            scene.redo();
            assert_eq!(scene.text(), after);
            scene.undo();
        }
    }
    // All of them, or none.
    let target = row(&scene, "b", DropMode::MakeChild);
    assert!(!scene.drop_all(&["a", "b"], target));
    assert_eq!(scene.text(), before);
}

#[test]
fn a_drop_puts_it_in_the_folder_of_its_new_neighbour() {
    let mut scene = Scene::new(20);
    for name in ["a", "b", "c", "d"] {
        scene.spawn(name, None);
    }
    let folder = scene.folder("F", None, &["b"]);
    let inside = |scene: &Scene| {
        let editor = scene.roots.editor();
        let is_in = |name: &&str| editor.folder_of(scene.id(name)) == Some(folder);
        ["a", "b", "c", "d"]
            .into_iter()
            .filter(is_in)
            .collect::<Vec<_>>()
    };
    let b = scene.find("b");
    assert!(scene.drop_all(&["a", "d"], DropTarget::Row(b, DropMode::InsertBelow)));
    assert_eq!(
        (inside(&scene), scene.tree()),
        (vec!["a", "b", "d"], "b a d c".into())
    );
    // It has its place already, and only the folder is another one.
    assert!(scene.drop_all(&["c"], DropTarget::Folder(Some(folder))));
    assert_eq!(inside(&scene).len(), 4);
    assert!(!scene.drop_all(&["c"], DropTarget::Folder(Some(folder))));
    assert!(scene.drop_all(&["b", "a"], DropTarget::Folder(None)));
    assert_eq!(
        (inside(&scene), scene.tree()),
        (vec!["c", "d"], "d c b a".into())
    );
    // A copy is where the first one is, and with its folder gone it is in none.
    let c = scene.find("c");
    assert_eq!(scene.doc().after(c).folder, Some(folder));
    scene.sort(vec![OutlinerEdit::Folder(folder, None)]);
    assert_eq!(inside(&scene), [""; 0]);
    let c = scene.find("c");
    assert_eq!(scene.doc().place_of(c).expect("there").folder, None);
}

#[test]
fn the_file_has_it_and_a_package_does_not() {
    let mut scene = some_scene(9);
    let folder = scene.folder("Lights", None, &["e"]);
    let gone = Uuid::from_u128(77);
    scene.sort(vec![
        OutlinerEdit::Flag(Flag::Hidden, folder, true),
        OutlinerEdit::Flag(Flag::Locked, scene.id("a"), true),
        OutlinerEdit::Flag(Flag::Locked, gone, true),
    ]);
    let path = std::env::temp_dir().join(format!("sorted-{}.scene", std::process::id()));
    let (order, editor) = (scene.roots.order(), scene.roots.editor());
    let to = path.to_string_lossy();
    save_scene(&scene.registry, &scene.world, &to, "s", order, editor).expect("saved");
    let text = std::fs::read_to_string(&path).expect("there");
    let _ = std::fs::remove_file(path);
    assert!(text.contains("Lights") && !text.contains(&gone.to_string()));

    let read = read_scene(&scene.registry, &text, "s.scene").expect("reads");
    assert_eq!(read.messages, [""; 0]);
    let mut world = World::new();
    let loaded = spawn_scene(&scene.registry, &mut world, read);
    let mut expected = scene.roots.editor().clone();
    expected.set(OutlinerEdit::Flag(Flag::Locked, gone, false));
    assert_eq!(loaded.editor, expected);

    let binary = scene_to_binary(text.as_bytes()).expect("a package has it");
    let with = String::from_utf8_lossy(&binary).contains("Lights");
    assert!(!with, "the game does not need it");
}
