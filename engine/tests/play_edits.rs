//! What somebody changes while the game runs: Stop puts it back, and Keep brings it into the
//! scene. Checked on the file that a save would write.
//!
//! Run with: `cargo test --features editor --test play_edits`
#![cfg(feature = "editor")]

#[path = "common/prefabs.rs"]
mod prefabs;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{Quat, Vec3};
use hecs::{Entity, World};
use prefabs::{engine, entity, id, light, link, part, prefab};
use rust_engine::engine::assets::asset_source::AssetFiles;
use rust_engine::engine::ecs::components::{
    EntityGuid, MeshRenderer, ModelMaterials, Name, PointLight, Transform,
};
use rust_engine::engine::ecs::{ComponentRegistry, SceneView};
use rust_engine::engine::editor::commands::State;
use rust_engine::engine::editor::document::{Roots, SceneDocument};
use rust_engine::engine::editor::play_edits::{AfterPlay, PlayChanges, PlayEdits};
use rust_engine::engine::editor::play_mode::PlayModeSnapshot;
use rust_engine::engine::editor::scene_tab::SceneId;
use rust_engine::engine::editor::{
    Change, ChangeCommand, CommandHistory, DeleteCommand, Part, Selection, Targets,
};
use rust_engine::engine::physics::{rebuild_bodies_from_world, BeforeEdit, PhysicsWorld};
use rust_engine::engine::scene::instance::Instance;
use rust_engine::engine::scene::scene_serializer::spawn_scene;
use rust_engine::engine::scene::{read_scene_with, serialize_scene_to_string};
use schema::{Data, Step, Value};
use uuid::Uuid;

const INTENSITY: &str = "intensity";
/// A number that no short text has.
const ODD: f32 = 0.1 + 0.7;

/// A scene in a tab, the folder of its prefabs, and the game that runs in it.
struct Scene {
    registry: ComponentRegistry,
    folder: PathBuf,
    files: AssetFiles,
    world: World,
    roots: Roots,
    history: CommandHistory,
    selection: Selection,
    game: Option<(PlayModeSnapshot, PlayEdits)>,
}

impl Drop for Scene {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Its fields, so that the histories can be used beside it.
macro_rules! doc {
    ($scene:expr) => {
        SceneDocument {
            registry: &$scene.registry,
            world: &mut $scene.world,
            roots: &mut $scene.roots,
            files: &$scene.files,
            path: "s.scene",
        }
    };
}

fn field(name: &'static str) -> Vec<Step> {
    vec![Step::Field(name.into())]
}

fn change(id: Uuid, key: &str, path: Vec<Step>, value: Value) -> Change {
    Change {
        id,
        part: Part::Component(key.to_string().into()),
        path,
        value: Some(value),
    }
}

impl Scene {
    fn new(test: &str, prefabs: &[(&str, &str)], entities: &str) -> Self {
        let name = format!("play_edits_{}_{test}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).expect("a folder");
        for (path, entities) in prefabs {
            std::fs::write(folder.join(path), prefab(path, entities)).expect("written");
        }
        let mut scene = Self {
            registry: engine(),
            files: AssetFiles::in_folder(&folder),
            folder,
            world: World::new(),
            roots: Roots::default(),
            history: CommandHistory::new(100),
            selection: Selection::new(),
            game: None,
        };
        let read = &mut |path: &str| scene.files.read_bytes(path);
        let text = prefabs::scene(entities);
        let read = read_scene_with(&scene.registry, &text, "s.scene", read).expect("reads");
        let loaded = spawn_scene(&scene.registry, &mut scene.world, read);
        scene.roots = Roots::new(loaded.roots);
        scene
    }

    fn text(&self) -> String {
        serialize_scene_to_string(&self.registry, &self.world, "s", self.roots.order())
    }

    fn play(&mut self) {
        let snapshot = PlayModeSnapshot::take(&mut doc!(self), "s", &self.selection);
        self.history.set_recording(false);
        self.game = Some((snapshot, PlayEdits::default()));
    }

    /// One step of an edit, as a field of the Inspector makes it.
    fn try_step(&mut self, change: Change) -> Result<(), String> {
        let (_, edits) = self.game.as_mut().expect("a game");
        edits.edit(ChangeCommand::new(vec![change], "Set"), &mut doc!(self))
    }

    fn step(&mut self, step: ChangeCommand) {
        let (_, edits) = self.game.as_mut().expect("a game");
        edits.edit(step, &mut doc!(self)).expect("set");
        edits.finish();
    }

    /// A whole edit.
    fn change(&mut self, id: Uuid, key: &'static str, path: Vec<Step>, value: Value) {
        self.try_step(change(id, key, path, value)).expect("set");
        self.game.as_mut().expect("a game").1.finish();
    }

    /// An edit in the Inspector of several objects, with what it takes along.
    fn set_each(&mut self, ids: &[Uuid], key: &str, path: Vec<Step>, values: Vec<Value>) {
        let entities: Vec<_> = ids.iter().map(|id| self.find(*id)).collect();
        let targets = Targets {
            scene: SceneView::new(&self.world),
            registry: &self.registry,
            entities: &entities,
        };
        let values = values.into_iter().map(Some).collect();
        let step = targets.set_each(key, path, values).expect("an edit");
        let doc = &mut doc!(self);
        match &mut self.game {
            Some((_, edits)) => {
                edits.edit(step, doc).expect("set");
                edits.finish();
            }
            None => {
                self.history.execute(Box::new(step), doc).expect("set");
            }
        }
    }

    fn set(&mut self, id: Uuid, key: &str, path: Vec<Step>, value: Value) {
        self.set_each(&[id], key, path, vec![value]);
    }

    /// The game moves it, past all commands.
    fn game_moves(&mut self, id: Uuid, to: [f32; 3]) {
        let entity = self.find(id);
        let place = self.world.get::<&mut Transform>(entity);
        place.expect("a place").position = to.into();
    }

    fn position(&mut self, id: Uuid) -> [f32; 3] {
        let entity = self.find(id);
        let place = self.world.get::<&Transform>(entity).expect("a place");
        place.position.to_array()
    }

    /// What the scene has there.
    fn value(&mut self, id: Uuid, key: &str, path: &[Step]) -> Option<Value> {
        let entity = self.find(id);
        let component = self.registry.get(key)?.read(&self.world, entity)?;
        component.at(path).cloned()
    }

    fn shine(&mut self, id: Uuid, intensity: f32) {
        self.change(id, "PointLight", field(INTENSITY), intensity.to_value());
    }

    fn step_back(&mut self, back: bool) {
        let (_, edits) = self.game.as_mut().expect("a game");
        let done = match back {
            true => edits.undo(&mut doc!(self)),
            false => edits.redo(&mut doc!(self)),
        };
        assert!(done.expect("it can be done").is_some());
    }

    /// Stop, as the app does it.
    fn stop(&mut self) -> PlayChanges {
        let (snapshot, edits) = self.game.take().expect("a game");
        let scene = snapshot.read(&self.registry, &self.files).expect("reads");
        snapshot.restore(scene, &mut doc!(self), &mut self.selection);
        self.history.set_recording(true);
        edits.changed(&doc!(self))
    }

    fn keep(&mut self, changes: &PlayChanges) -> bool {
        // One that is asked again later.
        let Some(command) = changes.clone().keep(&doc!(self)) else {
            return false;
        };
        let done = self.history.execute(Box::new(command), &mut doc!(self));
        done.expect("kept");
        true
    }

    fn undo(&mut self) {
        let undone = self.history.undo(&mut doc!(self)).expect("undone");
        assert!(undone.is_some());
    }

    fn redo(&mut self) {
        let done = self.history.redo(&mut doc!(self)).expect("done again");
        assert!(done.is_some());
    }

    fn find(&mut self, id: Uuid) -> Entity {
        doc!(self).find(id).unwrap_or_else(|| panic!("no {id}"))
    }

    fn intensity(&mut self, id: Uuid) -> f32 {
        let entity = self.find(id);
        let light = self.world.get::<&PointLight>(entity);
        light.expect("a light").intensity
    }

    /// The game does it, past all commands.
    fn game_shines(&mut self, id: Uuid, intensity: f32) {
        let entity = self.find(id);
        let light = self.world.get::<&mut PointLight>(entity);
        light.expect("a light").intensity = intensity;
    }

    fn overrides(&mut self, root: Uuid) -> usize {
        let root = self.find(root);
        let instance = self.world.get::<&Instance>(root).expect("an instance");
        instance.compare(&self.registry, &self.world, root).len()
    }
}

fn two_lights(test: &str) -> Scene {
    let place = r#"(type: "Transform", position: (1.0, 2.0, 3.0)),"#;
    let entities = [
        entity("Left", 1, None, &format!("{place}{}", light(ODD))),
        entity("Right", 2, None, &format!("{place}{}", light(4.0))),
    ];
    Scene::new(test, &[], &entities.concat())
}

#[test]
fn stop_gives_the_old_value_exactly() {
    let mut scene = two_lights("stop");
    let before = scene.text();
    scene.play();
    scene.shine(id(1), 9.0);
    scene.change(
        id(2),
        "Transform",
        field("position"),
        glam::Vec3::ONE.to_value(),
    );
    assert_eq!(scene.intensity(id(1)), 9.0, "the game has it at once");
    let changes = scene.stop();
    assert_eq!(scene.text(), before);
    assert_eq!(scene.intensity(id(1)).to_bits(), ODD.to_bits());
    assert_eq!(changes.len(), 2);
    // Neither of them was an edit of the scene.
    assert!(!scene.history.is_dirty() && !scene.history.can_undo());
}

#[test]
fn a_change_in_the_game_leaves_the_history_of_the_scene_alone() {
    let mut scene = two_lights("history");
    let set = change(id(2), "PointLight", field(INTENSITY), 5.0f32.to_value());
    let command = ChangeCommand::new(vec![set], "Set");
    let done = scene.history.execute(Box::new(command), &mut doc!(scene));
    done.expect("set");
    scene.history.mark_saved();
    let saved = scene.text();
    scene.play();
    scene.shine(id(1), 9.0);
    scene.shine(id(2), 9.0);
    scene.stop();
    assert!(!scene.history.is_dirty() && !scene.history.can_redo());
    assert_eq!(scene.text(), saved);
    scene.undo();
    assert_eq!(scene.intensity(id(2)), 4.0);
}

#[test]
fn what_is_kept_is_one_step_of_undo() {
    let mut scene = two_lights("keep");
    let before = scene.text();
    scene.play();
    scene.shine(id(1), 9.0);
    scene.shine(id(2), 8.0);
    let changes = scene.stop();
    assert!(scene.keep(&changes) && scene.history.is_dirty());
    assert_eq!((scene.intensity(id(1)), scene.intensity(id(2))), (9.0, 8.0));
    let kept = scene.text();
    scene.undo();
    assert_eq!(scene.text(), before);
    assert!(!scene.history.is_dirty() && !scene.history.can_undo());
    scene.redo();
    assert_eq!(scene.text(), kept);
}

#[test]
fn several_changes_of_one_field_are_one() {
    let mut scene = two_lights("one_field");
    scene.play();
    scene.shine(id(1), 2.0);
    scene.shine(id(1), 3.0);
    // The steps of a drag.
    for value in [4.0f32, 5.0, 6.0] {
        let step = change(id(1), "PointLight", field(INTENSITY), value.to_value());
        scene.try_step(step).expect("set");
    }
    let changes = scene.stop();
    let rows: Vec<_> = changes.iter().collect();
    assert_eq!(rows.len(), 1);
    assert_eq!((&*rows[0].object, &*rows[0].field), ("Left", "Intensity"));
    assert_eq!(rows[0].old, Some(ODD.to_value()));
    assert_eq!(rows[0].now.as_ref(), Some(&6.0f32.to_value()));
    assert!(scene.keep(&changes));
    assert_eq!(scene.intensity(id(1)), 6.0);
}

#[test]
fn what_is_as_before_in_the_end_is_no_change() {
    let mut scene = two_lights("same");
    scene.play();
    scene.shine(id(1), 9.0);
    scene.shine(id(1), ODD);
    assert!(scene.stop().is_empty());
}

#[test]
fn what_was_undone_in_the_game_is_not_kept() {
    let mut scene = two_lights("undone");
    scene.play();
    scene.shine(id(1), 2.0);
    scene.shine(id(1), 3.0);
    scene.shine(id(2), 9.0);
    scene.step_back(true);
    scene.step_back(true);
    assert_eq!((scene.intensity(id(1)), scene.intensity(id(2))), (2.0, 4.0));
    scene.step_back(false);
    assert_eq!(scene.intensity(id(1)), 3.0);
    // An edit that goes back to where it began is none, and what can be redone still can.
    for value in [7.0f32, 4.0] {
        let step = change(id(2), "PointLight", field(INTENSITY), value.to_value());
        scene.try_step(step).expect("set");
    }
    scene.step_back(false);
    assert_eq!(scene.intensity(id(2)), 9.0);
    scene.step_back(true);
    let changes = scene.stop();
    assert_eq!(changes.len(), 1);
    assert!(scene.keep(&changes));
    assert_eq!((scene.intensity(id(1)), scene.intensity(id(2))), (3.0, 4.0));
}

/// Only what somebody typed goes into the scene, and nothing that the game made of it.
#[test]
fn what_the_game_changed_is_not_kept() {
    let mut scene = two_lights("the_game");
    scene.play();
    scene.game_shines(id(2), 50.0);
    scene.shine(id(1), 2.0);
    scene.game_shines(id(1), 70.0);
    // In the same component as the change of the game.
    scene.change(id(2), "PointLight", field("radius"), 33.0f32.to_value());
    let changes = scene.stop();
    assert_eq!(changes.len(), 2);
    assert!(scene.keep(&changes));
    assert_eq!((scene.intensity(id(1)), scene.intensity(id(2))), (2.0, 4.0));
}

#[test]
fn an_object_that_is_gone_is_left_out() {
    let mut scene = two_lights("gone");
    scene.play();
    scene.shine(id(1), 2.0);
    scene.shine(id(2), 3.0);
    let changes = scene.stop();
    let left = scene.find(id(1));
    let delete = DeleteCommand::new(&doc!(scene), &[left], "Delete");
    let done = scene.history.execute(Box::new(delete), &mut doc!(scene));
    done.expect("deleted");
    assert!(scene.keep(&changes));
    assert_eq!(scene.intensity(id(2)), 3.0);

    let right = scene.find(id(2));
    let delete = DeleteCommand::new(&doc!(scene), &[right], "Delete");
    let done = scene.history.execute(Box::new(delete), &mut doc!(scene));
    done.expect("deleted");
    assert!(!scene.keep(&changes), "nothing of it is left");
}

/// The game took it away; Stop brings it back with what it had.
#[test]
fn an_object_that_the_game_deleted_can_be_kept() {
    let mut scene = two_lights("deleted");
    scene.play();
    scene.shine(id(1), 2.0);
    let left = scene.find(id(1));
    doc!(scene).remove(left);
    let changes = scene.stop();
    assert!(scene.keep(&changes));
    assert_eq!(scene.intensity(id(1)), 2.0);
}

#[test]
fn an_object_that_the_game_made_has_nothing_to_keep() {
    let mut scene = two_lights("made");
    let before = scene.text();
    scene.play();
    let made = (
        Name::new("Spark"),
        EntityGuid(id(7)),
        Transform::default(),
        PointLight::default(),
    );
    scene.world.spawn(made);
    scene.shine(id(7), 2.0);
    let changes = scene.stop();
    assert!(changes.is_empty() && !scene.keep(&changes));
    assert_eq!(scene.text(), before);
}

#[test]
fn a_part_of_an_instance_gets_one_override() {
    let lamp = [
        entity("Lamp", 1, None, r#"(type: "Transform"),"#),
        entity(
            "Bulb",
            2,
            Some(id(1)),
            &format!(r#"(type: "Transform"),{}"#, light(1.0)),
        ),
    ];
    let place = link("Left", 20, None, "lamp.prefab", "");
    let mut scene = Scene::new("instance", &[("lamp.prefab", &lamp.concat())], &place);
    let (root, bulb) = (id(20), part(id(20), &[2]));
    let before = scene.text();
    assert_eq!(scene.overrides(root), 0);
    scene.play();
    scene.shine(bulb, 5.0);
    scene.shine(bulb, 6.0);
    assert_eq!(scene.overrides(root), 1);
    let changes = scene.stop();
    assert_eq!((scene.overrides(root), scene.text()), (0, before.clone()));
    assert!(scene.keep(&changes));
    assert_eq!((scene.overrides(root), scene.intensity(bulb)), (1, 6.0));
    scene.undo();
    assert_eq!((scene.overrides(root), scene.text()), (0, before));
    scene.redo();
    assert_eq!((scene.overrides(root), scene.intensity(bulb)), (1, 6.0));
}

/// Physics makes these bodies again, for an undo as for the edit: the editor asks which.
#[test]
fn what_a_body_is_made_of_can_be_changed() {
    let body = r#"(type: "Transform"),(type: "RigidBody"),(type: "Collider"),"#;
    let mut scene = Scene::new("body", &[], &entity("Box", 1, None, body));
    scene.play();
    // The default is 1, and no change.
    let two = 2.0f32.to_value();
    for (key, path, value) in [
        ("RigidBody", field("gravity_scale"), two.clone()),
        ("Collider", field("friction"), two),
        ("Transform", field("position"), glam::Vec3::ONE.to_value()),
    ] {
        let done = scene.try_step(change(id(1), key, path, value));
        assert!(done.is_ok(), "{key}: {done:?}");
    }
    assert_eq!(scene.stop().len(), 3);
}

/// The same in an instance of a prefab, whose way back is a list of overrides.
#[test]
fn a_body_of_an_instance_is_made_again_for_an_undo() {
    let body = r#"(type: "Transform"),(type: "RigidBody", body_type: "Dynamic"),"#;
    let boxes = entity("Box", 1, None, &format!("{body}{}", light(1.0)));
    let place = link("Left", 20, None, "box.prefab", "");
    let plain = entity("Other", 2, None, body);
    let mut scene = Scene::new(
        "instance_body",
        &[("box.prefab", &boxes)],
        &(place + &plain),
    );
    let root = id(20);
    scene.play();
    let gravity = || field("gravity_scale");
    scene.change(id(2), "RigidBody", gravity(), 0.5f32.to_value());
    scene.change(root, "RigidBody", gravity(), 0.0f32.to_value());
    let bodies = |scene: &mut Scene, back: bool| {
        let (_, edits) = scene.game.as_ref().expect("a game");
        match back {
            true => edits.undo_bodies(&doc!(scene)),
            false => edits.redo_bodies(&doc!(scene)),
        }
    };
    for (next, value) in [(root, 1.0f32), (id(2), 1.0)] {
        assert_eq!(bodies(&mut scene, true), [next].into());
        scene.step_back(true);
        let now = scene.value(next, "RigidBody", &gravity());
        assert_eq!(now, Some(value.to_value()));
    }
    for (next, value) in [(id(2), 0.5f32), (root, 0.0)] {
        assert_eq!(bodies(&mut scene, false), [next].into());
        scene.step_back(false);
        let now = scene.value(next, "RigidBody", &gravity());
        assert_eq!(now, Some(value.to_value()));
    }
    // Of the light it is no body.
    scene.shine(root, 5.0);
    assert!(bodies(&mut scene, true).is_empty());
}

/// Somebody moves a body that falls, takes that back and does it again. It falls on, and only
/// the number that was typed can be kept.
#[test]
fn a_body_that_falls_can_be_moved() {
    let body = r#"(type: "Transform", position: (1.0, 2.0, 50.0)),
        (type: "RigidBody", body_type: "Dynamic"),(type: "Collider"),"#;
    let mut scene = Scene::new("falls", &[], &entity("Box", 1, None, body));
    scene.play();
    let mut physics = PhysicsWorld::new();
    rebuild_bodies_from_world(&mut physics, &mut scene.world);
    let mut before = 50.0;
    let mut falls_at = |scene: &mut Scene, physics: &mut PhysicsWorld, x: f32| {
        for _ in 0..10 {
            physics.step(physics.fixed_dt(), &scene.world);
        }
        let [now_x, y, z] = scene.position(id(1));
        assert!((now_x - x).abs() < 1e-3 && (y - 2.0).abs() < 1e-3);
        assert!(z < before, "{z} is not below {before}");
        before = z;
    };
    // As the app does it: physics gets the bodies that the step is about.
    let with_bodies = |scene: &mut Scene, physics: &mut PhysicsWorld, step: &str| {
        let (_, edits) = scene.game.as_ref().expect("a game");
        let bodies = match step {
            "undo" => edits.undo_bodies(&doc!(scene)),
            "redo" => edits.redo_bodies(&doc!(scene)),
            _ => [id(1)].into(),
        };
        assert_eq!(bodies, [id(1)].into(), "{step}");
        let entity = scene.find(id(1));
        let edit = BeforeEdit::of(&scene.world, vec![entity]);
        match step {
            "undo" => scene.step_back(true),
            "redo" => scene.step_back(false),
            _ => {
                let [_, y, z] = scene.position(id(1));
                let to = [9.0, y, z].to_value();
                scene.set(id(1), "Transform", field("position"), to);
            }
        }
        edit.make_bodies(physics, &mut scene.world);
    };
    falls_at(&mut scene, &mut physics, 1.0);
    with_bodies(&mut scene, &mut physics, "edit");
    falls_at(&mut scene, &mut physics, 9.0);
    with_bodies(&mut scene, &mut physics, "undo");
    falls_at(&mut scene, &mut physics, 1.0);
    with_bodies(&mut scene, &mut physics, "redo");
    falls_at(&mut scene, &mut physics, 9.0);

    let changes = scene.stop();
    assert_eq!(scene.position(id(1)), [1.0, 2.0, 50.0]);
    assert!(scene.keep(&changes));
    assert_eq!(scene.position(id(1)), [9.0, 2.0, 50.0]);
    scene.undo();
    assert_eq!(scene.position(id(1)), [1.0, 2.0, 50.0]);
    scene.redo();
    assert_eq!(scene.position(id(1)), [9.0, 2.0, 50.0]);
}

/// Values change, and nothing comes or goes.
#[test]
fn no_component_comes_goes_or_is_renamed() {
    let mut scene = two_lights("whole");
    scene.play();
    let whole = change(
        id(1),
        "PointLight",
        Vec::new(),
        PointLight::default().to_value(),
    );
    assert!(scene.try_step(whole.clone()).is_err());
    let gone = Change {
        value: None,
        ..whole.clone()
    };
    assert!(scene.try_step(gone).is_err());
    let name = Change {
        part: Part::Name,
        value: Some(Value::Text("x".into())),
        ..whole
    };
    assert!(scene.try_step(name).is_err());
    assert!(scene.stop().is_empty());
}

/// A script moves an object along Y, and somebody types X while the game is paused.
#[test]
fn only_the_numbers_that_were_typed_are_kept() {
    let mut scene = two_lights("one_axis");
    scene.play();
    scene.game_moves(id(1), [1.0, 50.0, 3.0]);
    scene.set(
        id(1),
        "Transform",
        field("position"),
        [9.0f32, 50.0, 3.0].to_value(),
    );
    assert_eq!(scene.position(id(1)), [9.0, 50.0, 3.0]);
    let changes = scene.stop();
    let rows: Vec<_> = changes.iter().collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].now.as_ref(), Some(&[9.0f32, 2.0, 3.0].to_value()));
    assert!(scene.keep(&changes));
    assert_eq!(scene.position(id(1)), [9.0, 2.0, 3.0]);
}

/// Both get the X, and each keeps its own rest. One of them had that X already in the game,
/// but not in the scene.
#[test]
fn only_the_numbers_that_were_typed_are_kept_of_several() {
    let mut scene = two_lights("one_axis_of_two");
    scene.play();
    scene.game_moves(id(1), [1.0, 50.0, 3.0]);
    scene.game_moves(id(2), [9.0, 2.0, 60.0]);
    let new = [[9.0f32, 50.0, 3.0], [9.0, 2.0, 60.0]];
    scene.set_each(
        &[id(1), id(2)],
        "Transform",
        field("position"),
        new.iter().map(Data::to_value).collect(),
    );
    let changes = scene.stop();
    assert!(scene.keep(&changes));
    assert_eq!(scene.position(id(1)), [9.0, 2.0, 3.0]);
    assert_eq!(scene.position(id(2)), [9.0, 2.0, 3.0]);
}

/// One drag changes X while the game goes on.
#[test]
fn a_drag_while_the_game_moves_the_object_keeps_its_own_number() {
    let mut scene = two_lights("drag_and_move");
    scene.play();
    for step in 1..4u8 {
        let (x, y) = (f32::from(step), 10.0 * f32::from(step));
        scene.game_moves(id(1), [x, y, 3.0]);
        let to = [x + 1.0, y, 3.0].to_value();
        let step = change(id(1), "Transform", field("position"), to);
        scene.try_step(step).expect("set");
    }
    let changes = scene.stop();
    assert!(scene.keep(&changes));
    assert_eq!(scene.position(id(1)), [4.0, 2.0, 3.0]);
}

/// What the scene has by the time of Keep is not put back to what it had at Stop.
#[test]
fn keep_leaves_what_was_changed_in_the_scene_since_then() {
    let mut scene = two_lights("since_then");
    scene.play();
    scene.set(
        id(1),
        "Transform",
        field("position"),
        [9.0f32, 2.0, 3.0].to_value(),
    );
    let changes = scene.stop();
    scene.set(
        id(1),
        "Transform",
        field("position"),
        [1.0f32, 77.0, 3.0].to_value(),
    );
    assert!(scene.keep(&changes));
    assert_eq!(scene.position(id(1)), [9.0, 77.0, 3.0]);
}

fn door_graph(own: &str) -> String {
    format!(r#"(type: "GraphRunner", graph: "graphs/door.graph", values: {{{own}}}),"#)
}

fn target() -> Vec<Step> {
    vec![Step::Field("values".into()), Step::Key("target".into())]
}

/// The value of a variable that is this object.
fn object(id: Uuid) -> Value {
    let id = Value::Text(id.to_string());
    Value::Choice("Object".into(), vec![("id".into(), id)])
}

/// Of three objects, the first runs a graph.
fn a_runner(test: &str) -> Scene {
    let place = r#"(type: "Transform"),"#;
    let entities = [
        entity(
            "Door",
            1,
            None,
            &format!("{place}{}{}", light(4.0), door_graph("")),
        ),
        entity("Lamp", 2, None, place),
    ];
    Scene::new(test, &[], &entities.concat())
}

#[test]
fn an_object_of_the_game_is_no_value_for_the_scene() {
    let mut scene = a_runner("made_target");
    let before = scene.text();
    scene.play();
    let spark = (Name::new("Spark"), EntityGuid(id(7)), Transform::default());
    scene.world.spawn(spark);
    scene.set(id(1), "GraphRunner", target(), object(id(7)));
    let changes = scene.stop();
    // The list has it, and says why.
    let rows: Vec<_> = changes.iter().collect();
    assert_eq!(
        (rows.len(), &*rows[0].object, &*rows[0].field),
        (1, "Door", "Target")
    );
    assert!(rows[0].left_out.is_some() && changes.left_out().is_some());
    assert!(!scene.keep(&changes));
    assert_eq!(scene.value(id(1), "GraphRunner", &target()), None);
    assert_eq!(scene.text(), before);
}

#[test]
fn an_object_of_the_scene_can_be_kept_until_it_is_gone() {
    let mut scene = a_runner("target");
    scene.play();
    scene.set(id(1), "GraphRunner", target(), object(id(2)));
    scene.shine(id(1), 9.0);
    let changes = scene.stop();
    assert!(scene.keep(&changes));
    assert_eq!(
        scene.value(id(1), "GraphRunner", &target()),
        Some(object(id(2)))
    );
    scene.undo();
    let lamp = scene.find(id(2));
    let delete = DeleteCommand::new(&doc!(scene), &[lamp], "Delete");
    let done = scene.history.execute(Box::new(delete), &mut doc!(scene));
    done.expect("deleted");
    // The other value can still be kept.
    assert!(scene.keep(&changes));
    let mut changes = changes;
    changes.look_again(&doc!(scene));
    assert_eq!(changes.iter().filter(|it| it.left_out.is_some()).count(), 1);
    assert_eq!(scene.value(id(1), "GraphRunner", &target()), None);
    assert_eq!(scene.intensity(id(1)), 9.0);
}

/// What somebody tried and put back is no change, also once the scene has another value there.
#[test]
fn what_was_put_back_in_the_game_never_comes() {
    let mut scene = two_lights("put_back");
    scene.play();
    scene.shine(id(2), 9.0);
    scene.shine(id(2), 4.0);
    scene.change(id(2), "PointLight", field("radius"), 33.0f32.to_value());
    // Of a place, one of the numbers.
    for to in [[9.0f32, 2.0, 3.0], [1.0, 2.0, 3.0], [1.0, 5.0, 3.0]] {
        scene.set(id(2), "Transform", field("position"), to.to_value());
    }
    let mut changes = scene.stop();
    assert_eq!((changes.kept(), changes.len()), (2, 2));
    scene.set(id(2), "PointLight", field(INTENSITY), 7.0f32.to_value());
    let to = [8.0f32, 2.0, 3.0].to_value();
    scene.set(id(2), "Transform", field("position"), to);
    assert!(scene.keep(&changes));
    assert_eq!(scene.intensity(id(2)), 7.0);
    assert_eq!(scene.position(id(2)), [8.0, 5.0, 3.0]);
    let radius = scene.value(id(2), "PointLight", &field("radius"));
    assert_eq!(radius, Some(33.0f32.to_value()));
    scene.undo();
    changes.look_again(&doc!(scene));
    assert_eq!(changes.len(), 2, "the list does not offer it either");
}

/// The same of the angles of a rotation, which are one value in the scene.
#[test]
fn an_angle_that_was_put_back_in_the_game_never_comes() {
    let turned = |x: f32, y: f32, z: f32| {
        let about = |axis, angle: f32| Quat::from_axis_angle(axis, angle.to_radians());
        about(Vec3::Z, z) * about(Vec3::Y, y) * about(Vec3::X, x)
    };
    let mut scene = two_lights("angle_back");
    let turn = |scene: &mut Scene, to: Quat| {
        let to = to.to_array().to_value();
        scene.set(id(1), "Transform", field("rotation"), to);
    };
    turn(&mut scene, turned(33.0, 21.0, 0.0));
    scene.play();
    for (typed, now) in [
        ([Some(40.0), None, None], turned(40.0, 21.0, 0.0)),
        ([Some(33.0), None, None], turned(33.0, 21.0, 0.0)),
        ([None, None, Some(30.0)], turned(33.0, 21.0, 30.0)),
    ] {
        let to = now.to_array().to_value();
        let set = change(id(1), "Transform", field("rotation"), to);
        let step = ChangeCommand::new(vec![set], "Turn").turned(Some(typed));
        scene.step(step);
    }
    let changes = scene.stop();
    assert_eq!(changes.len(), 1);
    turn(&mut scene, turned(70.0, 21.0, 0.0));
    assert!(scene.keep(&changes));
    let entity = scene.find(id(1));
    let now = scene.world.get::<&Transform>(entity).expect("a place");
    let angle = now.rotation.angle_between(turned(70.0, 21.0, 30.0));
    assert!(angle < 0.01, "{angle}");
}

/// The button counts what it does: what the scene had no place for then, or had already, does
/// not come with the rest.
#[test]
fn keep_does_no_more_than_was_offered() {
    let mut scene = two_lights("offered");
    scene.play();
    scene.shine(id(1), 9.0);
    scene.shine(id(2), 8.0);
    let mut changes = scene.stop();
    let right = scene.find(id(2));
    let delete = DeleteCommand::new(&doc!(scene), &[right], "Delete");
    let done = scene.history.execute(Box::new(delete), &mut doc!(scene));
    done.expect("deleted");
    changes.look_again(&doc!(scene));
    assert_eq!((changes.kept(), changes.len()), (1, 2));
    scene.undo();
    assert!(scene.keep(&changes));
    assert_eq!((scene.intensity(id(1)), scene.intensity(id(2))), (9.0, 4.0));
    scene.undo();
    // Whoever looks again is offered both.
    changes.look_again(&doc!(scene));
    assert_eq!(changes.kept(), 2);

    scene.set(id(2), "PointLight", field(INTENSITY), 8.0f32.to_value());
    changes.look_again(&doc!(scene));
    assert_eq!((changes.kept(), changes.len()), (1, 1));
    scene.set(id(2), "PointLight", field(INTENSITY), 5.0f32.to_value());
    assert!(scene.keep(&changes));
    assert_eq!((scene.intensity(id(1)), scene.intensity(id(2))), (9.0, 5.0));
}

/// Near and Far as the Inspector keeps them, also when the Far is another one since Stop.
#[test]
fn what_is_kept_fits_what_the_scene_has_by_then() {
    let camera = r#"(type: "Transform"),(type: "Camera", near: 0.1, far: 1000.0),"#;
    let mut scene = Scene::new("near_far", &[], &entity("Eye", 1, None, camera));
    scene.play();
    scene.set(id(1), "Camera", field("near"), 10.0f32.to_value());
    let changes = scene.stop();
    scene.set(id(1), "Camera", field("far"), 5.0f32.to_value());
    scene.keep(&changes);
    let mut number = |name| match scene.value(id(1), "Camera", &field(name)) {
        Some(Value::F32(number)) => number,
        other => panic!("{other:?}"),
    };
    let (near, far) = (number("near"), number("far"));
    assert!(near < far, "{near} and {far}");
    // As if somebody typed the Near in the Inspector now.
    assert_eq!(near, 10.0);
}

#[test]
fn an_undo_skips_what_the_game_took_away() {
    let mut scene = two_lights("undo_gone");
    scene.play();
    scene.shine(id(2), 6.0);
    let both = vec![9.0f32.to_value(); 2];
    scene.set_each(&[id(1), id(2)], "PointLight", field(INTENSITY), both);
    scene.shine(id(1), 11.0);
    let left = scene.find(id(1));
    doc!(scene).remove(left);
    // Of the last edit nothing is left, so the one before it is undone.
    scene.step_back(true);
    assert_eq!(scene.intensity(id(2)), 6.0);
    scene.step_back(true);
    assert_eq!(scene.intensity(id(2)), 4.0);
    scene.step_back(false);
    scene.step_back(false);
    assert_eq!(scene.intensity(id(2)), 9.0);
}

#[test]
fn a_redo_gives_what_was_typed() {
    let mut scene = two_lights("redo_typed");
    scene.play();
    scene.shine(id(2), 9.0);
    scene.game_shines(id(2), 70.0);
    scene.step_back(true);
    assert_eq!(scene.intensity(id(2)), 4.0);
    scene.step_back(false);
    assert_eq!(scene.intensity(id(2)), 9.0);
    let changes = scene.stop();
    assert!(scene.keep(&changes));
    assert_eq!(scene.intensity(id(2)), 9.0);
}

/// An undo of the X leaves the Y, which the game changed since.
#[test]
fn an_undo_leaves_what_the_game_did() {
    let mut scene = two_lights("undo_axis");
    scene.play();
    scene.set(
        id(1),
        "Transform",
        field("position"),
        [9.0f32, 2.0, 3.0].to_value(),
    );
    scene.game_moves(id(1), [9.0, 50.0, 3.0]);
    scene.step_back(true);
    assert_eq!(scene.position(id(1)), [1.0, 50.0, 3.0]);
    scene.step_back(false);
    assert_eq!(scene.position(id(1)), [9.0, 50.0, 3.0]);
}

/// The row says which one it is, and not how many there are.
#[test]
fn a_change_in_a_list_is_that_of_its_item() {
    let mesh = r#"(type: "Transform"),(type: "MeshRenderer", mesh_path: "a.fbx",
        material_paths: ["red.material", "blue.material"]),"#;
    let mut scene = Scene::new("materials", &[], &entity("Box", 1, None, mesh));
    scene.play();
    let text = |path: &str| Value::Text(path.into());
    let new = Value::List(vec![text("red.material"), text("green.material")]);
    scene.set(id(1), "MeshRenderer", field("material_paths"), new.clone());
    let changes = scene.stop();
    let rows: Vec<_> = changes.iter().collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].field, "Material 2");
    assert_eq!(rows[0].old, Some(text("blue.material")));
    assert_eq!(rows[0].now.as_ref(), Some(&text("green.material")));
    assert!(scene.keep(&changes));
    let kept = scene.value(id(1), "MeshRenderer", &field("material_paths"));
    assert_eq!(kept, Some(new));
}

/// Of a rotation, too: the angles that somebody typed, one after another.
#[test]
fn only_the_angles_that_were_typed_are_kept() {
    let turned = |x: f32, y: f32, z: f32| {
        let about = |axis, angle: f32| Quat::from_axis_angle(axis, angle.to_radians());
        about(Vec3::Z, z) * about(Vec3::Y, y) * about(Vec3::X, x)
    };
    let mut scene = two_lights("angles");
    scene.play();
    let mut type_angles = |turn, now: Quat| {
        let set = change(
            id(1),
            "Transform",
            field("rotation"),
            now.to_array().to_value(),
        );
        let step = ChangeCommand::new(vec![set], "Turn").turned(Some(turn));
        let (_, edits) = scene.game.as_mut().expect("a game");
        edits.edit(step, &mut doc!(scene)).expect("set");
        edits.finish();
    };
    // The game has turned it about X by then.
    type_angles([None, Some(120.0), None], turned(50.0, 120.0, 0.0));
    type_angles([None, None, Some(30.0)], turned(50.0, 120.0, 30.0));
    let changes = scene.stop();
    assert_eq!(changes.len(), 1);
    assert!(scene.keep(&changes));
    let entity = scene.find(id(1));
    let now = scene
        .world
        .get::<&Transform>(entity)
        .expect("a place")
        .rotation;
    let angle = now.angle_between(turned(0.0, 120.0, 30.0));
    assert!(angle < 0.01, "{angle}");
}

/// The first material of its own that an object gets makes the list name them all.
#[test]
fn the_materials_of_the_mesh_are_no_change() {
    let mesh = r#"(type: "Transform"),(type: "MeshRenderer", mesh_path: "a.fbx"),"#;
    let mut scene = Scene::new("own_materials", &[], &entity("Box", 1, None, mesh));
    scene.play();
    let entity = scene.find(id(1));
    let own = ["red.material", "blue.material"].map(String::from);
    let mesh = scene.world.get::<&mut MeshRenderer>(entity);
    mesh.expect("a mesh").model_materials = Some(Arc::new(ModelMaterials {
        mesh_path: "a.fbx".into(),
        material_paths: own.into(),
    }));
    let new = ["red.material", "green.material"].map(|path| Value::Text(path.into()));
    let new = Value::List(new.into());
    scene.set(id(1), "MeshRenderer", field("material_paths"), new);
    let changes = scene.stop();
    let rows: Vec<_> = changes.iter().map(|it| &*it.field).collect();
    assert_eq!(rows, ["Material 2"]);
}

/// As the Inspector calls the slot of a mesh that has one alone.
#[test]
fn the_only_item_of_a_list_has_no_number() {
    let mesh = r#"(type: "Transform"),(type: "MeshRenderer", mesh_path: "a.fbx",
        material_paths: ["red.material"]),"#;
    let mut scene = Scene::new("one_material", &[], &entity("Box", 1, None, mesh));
    scene.play();
    let new = Value::List(vec![Value::Text("green.material".into())]);
    scene.set(id(1), "MeshRenderer", field("material_paths"), new);
    let changes = scene.stop();
    let rows: Vec<_> = changes.iter().map(|it| &*it.field).collect();
    assert_eq!(rows, ["Material"]);
}

/// Takes the check from these rows, one after another.
fn without(scene: &mut Scene, changes: &PlayChanges, rows: &[usize]) -> PlayChanges {
    let mut changes = changes.clone();
    for row in rows {
        changes.set_kept(*row, false, &doc!(scene));
        assert!(!changes.iter().nth(*row).expect("a row").is_kept, "{row}");
    }
    changes
}

#[test]
fn only_what_is_checked_is_kept_as_one_step() {
    let mut scene = two_lights("checked");
    let before = scene.text();
    scene.play();
    scene.shine(id(1), 9.0);
    scene.change(id(1), "PointLight", field("radius"), 33.0f32.to_value());
    scene.shine(id(2), 8.0);
    let all = scene.stop();
    assert_eq!((all.kept(), all.len()), (3, 3));
    let changes = without(&mut scene, &all, &[1]);
    assert_eq!((changes.kept(), changes.len()), (2, 3));
    assert_eq!(scene.text(), before, "a check writes nothing");
    let old = scene.value(id(1), "PointLight", &field("radius"));
    assert!(scene.keep(&changes));
    assert_eq!((scene.intensity(id(1)), scene.intensity(id(2))), (9.0, 8.0));
    assert_eq!(scene.value(id(1), "PointLight", &field("radius")), old);
    assert_eq!(
        scene.history.undo_description(),
        Some("Keep 2 Values from Play")
    );
    scene.undo();
    assert_eq!(scene.text(), before);
    assert!(!scene.history.can_undo());

    let changes = without(&mut scene, &all, &[0, 1]);
    assert!(scene.keep(&changes));
    assert_eq!(
        scene.history.undo_description(),
        Some("Keep Intensity of Right")
    );
    scene.undo();
    let mut changes = without(&mut scene, &all, &[2, 0, 1]);
    assert!(!scene.keep(&changes), "nothing is checked");
    assert_eq!(scene.text(), before);
    // The check of all of them.
    changes.set_all_kept(true, &doc!(scene));
    assert_eq!(changes.kept(), 3);
    changes.set_all_kept(false, &doc!(scene));
    assert_eq!(changes.kept(), 0);
    // The list stays as it was: what lost its check can get it back, as it was typed.
    changes.set_kept(0, true, &doc!(scene));
    let rows: Vec<_> = changes.iter().map(|it| it.is_kept).collect();
    assert_eq!(rows, [true, false, false]);
    assert_eq!(
        changes.iter().next().expect("a row").now,
        Some(9.0f32.to_value())
    );
    assert!(scene.keep(&changes));
    assert_eq!((scene.intensity(id(1)), scene.intensity(id(2))), (9.0, 4.0));
}

/// The earlier values of a field go with the last one: they were nobody's last word.
#[test]
fn a_field_without_its_check_has_none_of_its_values() {
    let mut scene = two_lights("typed_twice");
    let before = scene.text();
    scene.play();
    for x in [5.0f32, 6.0, 7.0] {
        scene.set(
            id(1),
            "Transform",
            field("position"),
            [x, 2.0, 3.0].to_value(),
        );
    }
    scene.set(
        id(1),
        "Transform",
        field("position"),
        [7.0f32, 8.0, 3.0].to_value(),
    );
    scene.set(
        id(1),
        "Transform",
        field("scale"),
        [2.0f32, 1.0, 1.0].to_value(),
    );
    let all = scene.stop();
    assert_eq!(all.len(), 2);
    let changes = without(&mut scene, &all, &[0]);
    assert!(scene.keep(&changes));
    assert_eq!(scene.position(id(1)), [1.0, 2.0, 3.0]);
    scene.undo();
    assert_eq!(scene.text(), before);
    let mut changes = without(&mut scene, &all, &[1]);
    changes.set_kept(1, true, &doc!(scene));
    changes.set_kept(1, false, &doc!(scene));
    assert!(scene.keep(&changes));
    assert_eq!(scene.position(id(1)), [7.0, 8.0, 3.0]);
}

/// Of a mesh that has the materials of its file, too: there the first one that somebody gives
/// makes the whole list.
#[test]
fn each_material_has_a_check_of_its_own() {
    for has_own_list in [true, false] {
        let list = match has_own_list {
            true => r#"material_paths: ["red.material", "blue.material"]"#,
            false => "",
        };
        let mesh =
            format!(r#"(type: "Transform"),(type: "MeshRenderer", mesh_path: "a.fbx", {list}),"#);
        let mut scene = Scene::new("slots", &[], &entity("Box", 1, None, &mesh));
        let model = Arc::new(ModelMaterials {
            mesh_path: "a.fbx".into(),
            material_paths: ["red.material", "blue.material"].map(String::from).into(),
        });
        let load = |scene: &mut Scene| {
            let entity = scene.find(id(1));
            let mesh = scene.world.get::<&mut MeshRenderer>(entity);
            mesh.expect("a mesh").model_materials = Some(model.clone());
        };
        let before = scene.text();
        scene.play();
        load(&mut scene);
        let text = |path: &str| Value::Text(path.into());
        let list = |all: [&str; 2]| Value::List(all.map(text).into());
        let path = || field("material_paths");
        let first = list(["red.material", "green.material"]);
        scene.set(id(1), "MeshRenderer", path(), first);
        let both = list(["pink.material", "green.material"]);
        scene.set(id(1), "MeshRenderer", path(), both.clone());
        let all = scene.stop();
        load(&mut scene);
        assert_eq!(all.len(), 2);
        for (gone, wanted) in [
            (0, ["red.material", "green.material"]),
            (1, ["pink.material", "blue.material"]),
        ] {
            let changes = without(&mut scene, &all, &[gone]);
            assert_eq!(changes.kept(), 1, "{has_own_list} {gone}");
            assert!(scene.keep(&changes));
            let kept = scene.value(id(1), "MeshRenderer", &path());
            assert_eq!(kept, Some(list(wanted)), "{has_own_list}");
            scene.undo();
            assert_eq!(scene.text(), before);
        }
        assert!(scene.keep(&all));
        let kept = scene.value(id(1), "MeshRenderer", &path());
        assert_eq!(kept, Some(both));
    }
}

/// A Near above the Far takes that along, and another graph has other values: what cannot
/// stand alone goes and comes together, and the checks say so.
#[test]
fn what_belongs_together_has_its_checks_together() {
    let camera = r#"(type: "Transform"),(type: "Camera", near: 0.1, far: 100.0),"#;
    let mut scene = Scene::new("together", &[], &entity("Eye", 1, None, camera));
    let before = scene.text();
    scene.play();
    scene.set(id(1), "Camera", field("near"), 200.0f32.to_value());
    let all = scene.stop();
    let names: Vec<_> = all.iter().map(|it| &*it.field).collect();
    assert_eq!(names.len(), 2, "{names:?}");
    for row in 0..2 {
        let mut changes = without(&mut scene, &all, &[row]);
        assert_eq!(changes.kept(), 0, "{row}");
        assert!(!scene.keep(&changes));
        changes.set_kept(row, true, &doc!(scene));
        assert_eq!(changes.kept(), 2, "{row}");
    }
    assert_eq!(scene.text(), before);
}

/// Whatever is checked: the scene gets the values of the rows with a check, as the list shows
/// them, and nothing else is another one.
#[test]
fn the_list_says_what_keep_does_for_every_choice() {
    let things = |more: &str| {
        format!(
            r#"(type: "Transform", position: (1.0, 2.0, 3.0)),(type: "Camera", near: 0.1,
            far: 100.0),(type: "MeshRenderer", mesh_path: "a.fbx",
            material_paths: ["red.material", "blue.material"]),{more}"#
        )
    };
    let entities = [
        entity(
            "Left",
            1,
            None,
            &things(&door_graph(r#""speed": Float(1.0)"#)),
        ),
        entity("Right", 2, None, &things(&light(4.0))),
    ];
    let mut scene = Scene::new("every_choice", &[], &entities.concat());
    let before = scene.text();
    scene.play();
    let text = |path: &str| Value::Text(path.into());
    let list = |all: [&str; 2]| Value::List(all.map(text).into());
    scene.set(id(1), "Camera", field("near"), 200.0f32.to_value());
    scene.set(id(1), "Camera", field("far"), 900.0f32.to_value());
    scene.set(id(1), "GraphRunner", target(), object(id(2)));
    scene.set(
        id(1),
        "GraphRunner",
        field("graph"),
        text("graphs/gate.graph"),
    );
    let both = vec![[1.0f32, 7.0, 3.0].to_value(); 2];
    scene.set_each(&[id(1), id(2)], "Transform", field("position"), both);
    let first = list(["red.material", "green.material"]);
    scene.set(id(2), "MeshRenderer", field("material_paths"), first);
    let second = list(["pink.material", "green.material"]);
    scene.set(id(2), "MeshRenderer", field("material_paths"), second);
    scene.shine(id(2), 9.0);
    let all = scene.stop();
    let count = all.len();
    assert!((8..12).contains(&count), "{count}");
    for choice in 0..1usize << count {
        let gone: Vec<_> = (0..count).filter(|row| choice >> row & 1 == 1).collect();
        let changes = without_all(&mut scene, &all, &gone);
        let rows: Vec<_> = changes.iter().cloned().collect();
        let is_kept = scene.keep(&changes);
        assert_eq!(is_kept, changes.kept() > 0);
        for row in &rows {
            let (id, key, path) = row.place();
            let wanted = if row.is_kept { &row.now } else { &row.old };
            let is = scene.value(id, key, path);
            assert_eq!(&is, wanted, "{choice:b}: {} of {}", row.field, row.object);
        }
        if is_kept {
            // With those that are kept put back by hand, nothing is left.
            for row in rows.iter().filter(|it| it.is_kept) {
                let (id, key, path) = row.place();
                let mut put = change(id, key, path.to_vec(), Value::None);
                put.value = row.old.clone();
                let step = ChangeCommand::new(vec![put], "Back").at_once();
                let done = scene.history.execute(Box::new(step), &mut doc!(scene));
                done.expect("put back");
            }
            assert_eq!(scene.text(), before, "{choice:b}");
            while scene.history.can_undo() {
                scene.undo();
            }
        }
        assert_eq!(scene.text(), before, "{choice:b}");
    }
}

/// As [`without`], where some went with another one already.
fn without_all(scene: &mut Scene, changes: &PlayChanges, rows: &[usize]) -> PlayChanges {
    let mut changes = changes.clone();
    for row in rows {
        changes.set_kept(*row, false, &doc!(scene));
    }
    for row in rows {
        assert!(!changes.iter().nth(*row).expect("a row").is_kept, "{row}");
    }
    changes
}

/// The checks are about what was typed, and stay when the scene becomes another one.
#[test]
fn a_check_stays_off_after_an_edit_of_the_scene() {
    let mut scene = two_lights("stays_off");
    scene.play();
    scene.shine(id(1), 9.0);
    scene.shine(id(2), 8.0);
    let all = scene.stop();
    let mut changes = without(&mut scene, &all, &[0]);
    scene.set(id(1), "PointLight", field("radius"), 5.0f32.to_value());
    changes.look_again(&doc!(scene));
    let rows: Vec<_> = changes.iter().map(|it| it.is_kept).collect();
    assert_eq!(rows, [false, true]);
    // The other object is gone: what lost its check does not take its place.
    let right = scene.find(id(2));
    let delete = DeleteCommand::new(&doc!(scene), &[right], "Delete");
    let done = scene.history.execute(Box::new(delete), &mut doc!(scene));
    done.expect("deleted");
    assert!(!scene.keep(&changes));
    assert_eq!(scene.intensity(id(1)), ODD);
}

/// Discard touches nothing, so for a while all of it can come back: also the checks, and also
/// if the scene was edited meanwhile.
#[test]
fn what_was_discarded_can_come_back_for_a_while() {
    let mut scene = two_lights("discarded");
    let before = scene.text();
    scene.play();
    scene.shine(id(1), 9.0);
    scene.shine(id(2), 8.0);
    let all = scene.stop();
    let mut after = AfterPlay::new(SceneId(3), all);
    after.changes.set_kept(1, false, &doc!(scene));
    let (start, state) = (Instant::now(), State::default());
    let later = |ms: u64| start + Duration::from_millis(ms);
    assert!(after.is_in(SceneId(3)) && !after.is_in(SceneId(4)));
    assert!(
        !after.is_over(later(60_000), state),
        "it waits for an answer"
    );

    after.show();
    after.discard(start);
    assert!(after.is_discarded() && !after.is_listed());
    assert_eq!(scene.text(), before, "nothing of it is in the scene");
    assert!(!after.is_over(later(4_900), state) && after.is_over(later(5_000), state));

    // An edit of the scene stays, and is undone alone.
    scene.set(id(1), "PointLight", field("radius"), 5.0f32.to_value());
    let edited = scene.text();
    after.bring_back(&doc!(scene));
    assert!(!after.is_discarded() && !after.is_over(later(60_000), state));
    assert_eq!((after.changes.kept(), after.changes.len()), (1, 2));
    assert_eq!(scene.text(), edited);
    assert!(scene.keep(&after.changes));
    assert_eq!((scene.intensity(id(1)), scene.intensity(id(2))), (9.0, 4.0));
    let radius = scene.value(id(1), "PointLight", &field("radius"));
    assert_eq!(radius, Some(5.0f32.to_value()));
    scene.undo();
    assert_eq!(scene.text(), edited);
    scene.undo();
    assert_eq!(scene.text(), before);
}

/// What was kept is offered for a while, too, as long as it is the last edit of the scene.
#[test]
fn what_was_kept_can_be_taken_out_again_for_a_while() {
    let mut scene = two_lights("kept");
    let before = scene.text();
    scene.play();
    scene.shine(id(1), 9.0);
    scene.shine(id(2), 8.0);
    let mut after = AfterPlay::new(SceneId(0), scene.stop());
    after.changes.set_kept(1, false, &doc!(scene));
    assert!(scene.keep(&after.changes));
    let (start, state) = (Instant::now(), scene.history.state());
    after.keep(start, state);
    assert_eq!((after.kept(), after.waits()), (Some(1), false));
    assert!(!after.is_over(start + Duration::from_millis(4_900), state));
    assert!(after.is_over(start + Duration::from_secs(5), state));

    // Another edit: an undo would be of that one.
    scene.set(id(1), "PointLight", field("radius"), 5.0f32.to_value());
    assert!(after.is_over(start, scene.history.state()));
    scene.undo();
    assert!(!after.is_over(start, scene.history.state()));

    scene.undo();
    assert_eq!(scene.text(), before);
    after.bring_back(&doc!(scene));
    assert_eq!((after.kept(), after.waits()), (None, true));
    assert_eq!((after.changes.kept(), after.changes.len()), (1, 2));
}

/// Another click on Discard, or Escape, does not make it last longer.
#[test]
fn what_is_discarded_already_goes_in_its_time() {
    let mut scene = two_lights("discarded_twice");
    scene.play();
    scene.shine(id(1), 9.0);
    let mut after = AfterPlay::new(SceneId(0), scene.stop());
    let start = Instant::now();
    after.discard(start);
    after.discard(start + Duration::from_secs(4));
    assert!(after.is_over(start + Duration::from_secs(5), State::default()));
}

/// For the marks in the Inspector. What the game changes itself has none.
#[test]
fn what_was_there_is_known_until_it_is_so_again() {
    let mut scene = two_lights("was_before");
    let entity = scene.find(id(1));
    scene.play();
    let was = |scene: &Scene| {
        let (_, edits) = scene.game.as_ref().expect("a game");
        let view = SceneView::new(&scene.world);
        let was = edits.was_before(view, &scene.registry, &[entity]);
        let was = was.into_iter().map(|it| {
            assert_eq!(it.id, id(1));
            (it.component.to_string(), it.path, it.old)
        });
        was.collect::<Vec<_>>()
    };
    scene.game_shines(id(1), 7.0);
    assert_eq!(was(&scene), []);
    scene.shine(id(2), 9.0);
    assert_eq!(was(&scene), [], "it is another one");
    // The first value, also after several edits of it.
    scene.shine(id(1), 8.0);
    scene.shine(id(1), 9.0);
    let light = || "PointLight".to_string();
    let intensity = (light(), field(INTENSITY), Some(7.0f32.to_value()));
    assert_eq!(was(&scene), std::slice::from_ref(&intensity));

    // Of a vector the axes that are new.
    let place = Vec3::new(1.0, 9.0, 3.0).to_value();
    scene.change(id(1), "Transform", field("position"), place);
    let y = [field("position"), vec![Step::Index(1)]].concat();
    let y = ("Transform".to_string(), y, Some(2.0f32.to_value()));
    assert_eq!(was(&scene), [intensity.clone(), y]);
    scene.step_back(true);
    assert_eq!(was(&scene), [intensity]);
    // As it was: by hand, or with an undo.
    scene.shine(id(1), 7.0);
    assert_eq!(was(&scene), []);
}
