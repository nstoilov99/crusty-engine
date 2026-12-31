//! What somebody changes while the game runs: Stop puts it back, and Keep brings it into the
//! scene. Checked on the file that a save would write.
//!
//! Run with: `cargo test --features editor --test play_edits`
#![cfg(feature = "editor")]

#[path = "common/prefabs.rs"]
mod prefabs;

use std::path::PathBuf;

use hecs::{Entity, World};
use prefabs::{engine, entity, id, light, link, part, prefab};
use rust_engine::engine::assets::asset_source::AssetFiles;
use rust_engine::engine::ecs::components::{EntityGuid, Name, PointLight, Transform};
use rust_engine::engine::ecs::ComponentRegistry;
use rust_engine::engine::editor::document::{Roots, SceneDocument};
use rust_engine::engine::editor::play_edits::{PlayChanges, PlayEdits};
use rust_engine::engine::editor::play_mode::PlayModeSnapshot;
use rust_engine::engine::editor::{
    Change, ChangeCommand, CommandHistory, DeleteCommand, Part, Selection,
};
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

fn change(id: Uuid, key: &'static str, path: Vec<Step>, value: Value) -> Change {
    Change {
        id,
        part: Part::Component(key.into()),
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

    /// A whole edit.
    fn change(&mut self, id: Uuid, key: &'static str, path: Vec<Step>, value: Value) {
        self.try_step(change(id, key, path, value)).expect("set");
        self.game.as_mut().expect("a game").1.finish();
    }

    fn shine(&mut self, id: Uuid, intensity: f32) {
        self.change(id, "PointLight", field(INTENSITY), intensity.to_value());
    }

    fn step_back(&mut self, back: bool) {
        let (_, edits) = self.game.as_mut().expect("a game");
        let done = match back {
            true => edits.step(CommandHistory::undo, &mut doc!(self)),
            false => edits.step(CommandHistory::redo, &mut doc!(self)),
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
        let Some(command) = changes.keep(&doc!(self)) else {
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
    assert_eq!(rows[0].now(), Some(&6.0f32.to_value()));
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

/// Physics makes a new body when one of these changes, and all that moved would jump.
#[test]
fn what_a_body_is_made_of_cannot_be_changed() {
    let body = r#"(type: "Transform"),(type: "RigidBody"),(type: "Collider"),"#;
    let mut scene = Scene::new("body", &[], &entity("Box", 1, None, body));
    scene.play();
    let one = 1.0f32.to_value();
    for (key, path, value) in [
        ("RigidBody", field("gravity_scale"), one.clone()),
        ("Collider", field("friction"), one),
        ("Transform", field("position"), glam::Vec3::ONE.to_value()),
    ] {
        let refused = scene.try_step(change(id(1), key, path, value));
        assert!(refused.is_err(), "{key}");
    }
    assert!(scene.stop().is_empty());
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
