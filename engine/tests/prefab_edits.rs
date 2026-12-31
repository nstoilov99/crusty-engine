//! Editing the instances of prefabs in a scene, on the file that a save would write: ADR
//! 0008, decisions 9 to 14.
//!
//! Run with: `cargo test --features editor --test prefab_edits`
#![cfg(feature = "editor")]

#[path = "common/prefabs.rs"]
mod prefabs;

use std::path::PathBuf;

use glam::{Mat4, Vec2, Vec3};
use hecs::{Entity, World};
use prefabs::{at, bright, engine, entity, id, light, link, part, prefab};
use rust_engine::engine::assets::asset_source::AssetFiles;
use rust_engine::engine::ecs::components::{
    EditorHidden, EditorLocked, EntityGuid, MeshRenderer, Name, PointLight, Transform,
};
use rust_engine::engine::ecs::hierarchy::{id_of, set_parent, Children, MissingParent, Parent};
use rust_engine::engine::ecs::{ComponentRegistry, SceneView};
use rust_engine::engine::editor::commands::Command;
use rust_engine::engine::editor::document::{
    is_between_parts, DropMode, DropTarget, Roots, SceneDocument,
};
use rust_engine::engine::editor::instance_look::lost_when_unlinked;
use rust_engine::engine::editor::instance_look::{clicked, Role};
use rust_engine::engine::editor::instances::{
    has_changed_prefabs, update_instances, RelinkCommand, RevertCommand, Target, UnlinkCommand,
    Updated,
};
use rust_engine::engine::editor::make_prefab::{make_prefab, variant_of, NewPrefab};
use rust_engine::engine::editor::play_mode::PlayModeSnapshot;
use rust_engine::engine::editor::prefab_apply::{ends, plan_apply, Applied};
use rust_engine::engine::editor::scene_template::load_prefab;
use rust_engine::engine::editor::viewport::{in_box, EditorCamera, PickGeometry, PickSource};
use rust_engine::engine::editor::{
    Change, ChangeCommand, CommandHistory, DeleteCommand, Done, MoveCommand, OutlinerCommand, Part,
    Selection, SpawnCommand,
};
use rust_engine::engine::math::Aabb;
use rust_engine::engine::physics::{Collider, ColliderShape};
use rust_engine::engine::scene::editor_data::{Flag, OutlinerEdit};
use rust_engine::engine::scene::instance::Instance;
use rust_engine::engine::scene::links::{self, Override};
use rust_engine::engine::scene::prefab::{save_prefab, users_of};
use rust_engine::engine::scene::scene_serializer::{save_scene, serialize_subtree, spawn_scene};
use rust_engine::engine::scene::{
    read_scene_with, serialize_scene_to_string, EntityData, ParentData, Prefab,
};
use rust_engine::engine::scripting::{GraphRunner, ObjectValue};
use schema::{Data, Step, Value};
use uuid::Uuid;

const LAMP: &str = "lamp.prefab";
const POST: &str = "post.prefab";

/// A scene in a tab, and the folder of its prefabs.
struct Scene {
    registry: ComponentRegistry,
    folder: PathBuf,
    files: AssetFiles,
    path: String,
    world: World,
    roots: Roots,
    history: CommandHistory,
}

impl Drop for Scene {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Its fields, so that the history can be used beside it.
macro_rules! doc {
    ($scene:expr) => {
        SceneDocument {
            registry: &$scene.registry,
            world: &mut $scene.world,
            roots: &mut $scene.roots,
            files: &$scene.files,
            path: &$scene.path,
        }
    };
}

impl Scene {
    fn new(test: &str) -> Self {
        let name = format!("prefab_edits_{}_{test}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).expect("a folder");
        Self {
            registry: engine(),
            files: AssetFiles::in_folder(&folder),
            folder,
            path: "s.scene".into(),
            world: World::new(),
            roots: Roots::default(),
            history: CommandHistory::new(1000),
        }
    }

    /// `entities` as the file has them, the root first.
    fn prefab(&self, path: &str, entities: &str) {
        std::fs::write(self.folder.join(path), prefab(path, entities)).expect("written");
    }

    fn without_prefab(&self, path: &str) {
        std::fs::remove_file(self.folder.join(path)).expect("removed");
    }

    fn update_and_say(&mut self) -> Updated {
        update_instances(&mut doc!(self), &mut Selection::new())
    }

    /// As the watcher has it done.
    fn update(&mut self) -> bool {
        let updated = self.update_and_say();
        assert_eq!(updated.error, None);
        updated.is_new
    }

    /// Opens this file, for which it gives what a save would write.
    fn open(&mut self, entities: &str) -> String {
        self.open_text(&prefabs::scene(entities));
        self.text()
    }

    fn open_text(&mut self, text: &str) {
        let read = &mut |path: &str| self.files.read_bytes(path);
        let read = read_scene_with(&self.registry, text, "s.scene", read).expect("reads");
        let loaded = spawn_scene(&self.registry, &mut self.world, read);
        self.roots = Roots::new(loaded.roots);
    }

    /// The prefab at `path`, as its own tab has it.
    fn open_prefab(&mut self, path: &str) -> Result<(), String> {
        let mut world = World::new();
        let loaded = load_prefab(&self.registry, &mut world, &self.files, path);
        let loaded = loaded.map_err(|error| error.to_string())?;
        (self.world, self.roots) = (world, Roots::with(loaded.roots, loaded.editor));
        self.path = path.into();
        doc!(self).sync();
        Ok(())
    }

    fn save_prefab(&self) -> Result<String, String> {
        let (files, path) = (&self.files, &self.path);
        let roots = self.roots.order();
        save_prefab(
            &self.registry,
            &self.world,
            files,
            path,
            roots,
            self.roots.editor(),
        )?;
        let file = self.files.read_bytes(path).map_err(|e| e.to_string())?;
        Ok(String::from_utf8_lossy(&file).into_owned())
    }

    fn text(&self) -> String {
        serialize_scene_to_string(&self.registry, &self.world, "s", self.roots.order())
    }

    /// Saves it and opens it again.
    fn reopen(&mut self) {
        let text = self.text();
        self.open_text(&text);
        assert_eq!(self.text(), text, "opened and saved again");
    }

    fn play_and_stop(&mut self) {
        let mut selection = Selection::new();
        let doc = &mut doc!(self);
        let snapshot = PlayModeSnapshot::take(doc, "s", &selection);
        let scene = snapshot.read(&self.registry, &self.files).expect("reads");
        snapshot.restore(scene, doc, &mut selection);
    }

    fn run(&mut self, command: impl Command + 'static) -> Result<Done, String> {
        self.history.execute(Box::new(command), &mut doc!(self))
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
        self.try_find(id).unwrap_or_else(|| panic!("no {id}"))
    }

    fn try_find(&mut self, id: Uuid) -> Option<Entity> {
        doc!(self).find(id)
    }

    /// Another value for a field, as the Inspector sets it.
    fn set(&mut self, id: Uuid, key: &'static str, path: &[Step], value: Value) {
        self.try_set(id, key, path, Some(value)).expect("set");
    }

    fn try_set(
        &mut self,
        id: Uuid,
        key: &'static str,
        path: &[Step],
        value: Option<Value>,
    ) -> Result<Done, String> {
        let change = Change {
            id,
            part: Part::Component(key.into()),
            path: path.to_vec(),
            value,
        };
        self.run(ChangeCommand::new(vec![change], "Change"))
    }

    fn shine(&mut self, id: Uuid, intensity: f32) {
        self.set(id, "PointLight", &[INTENSITY], intensity.to_value());
    }

    fn intensity(&mut self, id: Uuid) -> f32 {
        let entity = self.find(id);
        self.world
            .get::<&PointLight>(entity)
            .expect("a light")
            .intensity
    }

    fn delete(&mut self, id: Uuid) {
        let entity = self.find(id);
        let command = DeleteCommand::new(&doc!(self), &[entity], "Delete");
        self.run(command).expect("deleted");
    }

    fn add(&mut self, name: &str, own: u128, below: Uuid) {
        let parent = self.find(below);
        let new = (Name::new(name), Transform::default(), EntityGuid(id(own)));
        let entity = self.world.spawn(new);
        let data = serialize_subtree(&self.registry, &self.world, entity);
        let _ = self.world.despawn(entity);
        let end = doc!(self).end_of(Some(parent));
        self.run(SpawnCommand::of_new("Add", data, end))
            .expect("added");
    }

    /// A copy right after it, and its id.
    fn duplicate(&mut self, id: Uuid) -> Uuid {
        let entity = self.find(id);
        let doc = doc!(self);
        let data = serialize_subtree(doc.registry, doc.world, entity);
        let command = SpawnCommand::new(&doc, "Duplicate", &[data], vec![doc.after(entity)]);
        self.run(command).expect("duplicated").new[0]
    }

    fn revert(&mut self, root: Uuid, which: impl Fn(&Override) -> bool) {
        let list = self.overrides(root);
        let targets = list.iter().filter(|it| which(it)).map(Target::of);
        let command = RevertCommand::new(root, targets.collect());
        self.run(command).expect("reverted");
    }

    /// Those that a save would write now.
    fn overrides(&mut self, root: Uuid) -> Vec<Override> {
        let root = self.find(root);
        let instance = self.world.get::<&Instance>(root).expect("an instance");
        instance.compare(&self.registry, &self.world, root)
    }

    fn unused(&mut self, root: Uuid) -> usize {
        let root = self.find(root);
        let instance = self.world.get::<&Instance>(root).expect("an instance");
        instance.unused().len()
    }

    fn name(&mut self, id: Uuid) -> String {
        let entity = self.find(id);
        self.world.get::<&Name>(entity).expect("named").0.clone()
    }

    fn parent(&mut self, id: Uuid) -> Option<Uuid> {
        let entity = self.find(id);
        let parent = self.world.get::<&Parent>(entity).ok()?.0;
        id_of(&self.world, parent)
    }

    fn count(&self, entity: Entity) -> usize {
        let children = self.world.get::<&Children>(entity);
        let children = children.map(|it| it.0.clone()).unwrap_or_default();
        1 + children.iter().map(|it| self.count(*it)).sum::<usize>()
    }

    /// The prefab at `path` in another tab.
    fn beside(&self, path: &str) -> Scene {
        let mut tab = Scene {
            registry: engine(),
            // It is not this one's to remove.
            folder: self.folder.join("nothing"),
            files: AssetFiles::in_folder(&self.folder),
            path: String::new(),
            world: World::new(),
            roots: Roots::default(),
            history: CommandHistory::new(1000),
        };
        tab.open_prefab(path).expect("opens");
        tab
    }

    /// Applies those overrides of `root` to its prefab, which is open in `tab`. Returns what
    /// was, and why the rest was not.
    fn apply(
        &mut self,
        root: Uuid,
        tab: &mut Scene,
        which: impl Fn(&Override) -> bool,
    ) -> (Vec<Applied>, Vec<String>) {
        let list = self.overrides(root);
        let targets: Vec<_> = list.iter().filter(|it| which(it)).map(Target::of).collect();
        let before = self.text();
        let plan = plan_apply(&doc!(self), root, &targets, &doc!(tab)).expect("a plan");
        tab.run(plan.command).expect("applied");
        assert!((plan.applied.iter()).all(|it| it.is_in(&doc!(tab))));
        assert_eq!(self.text(), before, "until it is saved");
        (plan.applied, plan.refused)
    }

    /// Saves the prefab in `tab`, for which `applied` waited here.
    fn save_beside(&mut self, tab: &mut Scene, applied: &[Applied]) {
        tab.save_prefab().expect("saved");
        tab.history.mark_saved();
        self.update();
        let all = ends(&doc!(self), applied);
        for command in all {
            let done = self
                .history
                .execute_keeping_redo(Box::new(command), &mut doc!(self));
            done.expect("ended");
        }
    }

    /// Create Prefab. A file that nobody has is not left behind.
    fn make(&mut self, id: Uuid, path: &str) -> Result<(), String> {
        let root = self.find(id);
        let (prefab, command) = make_prefab(&doc!(self), root, path)?;
        prefab.save(&self.registry, &self.files, path)?;
        let done = self.run(command);
        if done.is_err() {
            self.without_prefab(path);
        }
        done.map(|_| ())
    }

    /// What there is, whatever id it has: names, components and places, but for ids in values.
    fn picture(&self) -> Vec<String> {
        self.picture_with(|id| *id = "one".into())
    }

    /// The same with `change` done to the ids in values.
    fn picture_with(&self, change: impl Fn(&mut String)) -> Vec<String> {
        let mut open: Vec<_> = self.roots.order().iter().map(|it| (0, *it)).rev().collect();
        let mut all = Vec::new();
        while let Some((depth, entity)) = open.pop() {
            let mut line = format!("{depth}");
            line += &self.world.get::<&Name>(entity).expect("named").0;
            for component in self.registry.iter() {
                if let Some(mut value) = component.read(&self.world, entity) {
                    component.ty.entities(&mut value, &mut |id| change(id));
                    line += &format!(" {}{value:?}", component.ty.key);
                }
            }
            all.push(line);
            let children = self.world.get::<&Children>(entity).ok();
            let children = children.map(|it| it.0.clone()).unwrap_or_default();
            open.extend(children.into_iter().rev().map(|it| (depth + 1, it)));
        }
        all
    }

    /// The names, like `a(b c) d`.
    fn tree(&self) -> String {
        let all = self.roots.order().iter().map(|root| self.branch(*root));
        all.collect::<Vec<_>>().join(" ")
    }

    fn branch(&self, entity: Entity) -> String {
        let name = self.world.get::<&Name>(entity).expect("named").0.clone();
        let children = self.world.get::<&Children>(entity);
        let children = children.map(|it| it.0.clone()).unwrap_or_default();
        let inner: Vec<_> = children.iter().map(|it| self.branch(*it)).collect();
        match inner.is_empty() {
            true => name,
            false => format!("{name}({})", inner.join(" ")),
        }
    }
}

const INTENSITY: Step = Step::Field(std::borrow::Cow::Borrowed("intensity"));
const RADIUS: Step = Step::Field(std::borrow::Cow::Borrowed("radius"));

fn step(field: &'static str) -> Step {
    Step::Field(field.into())
}

/// A lamp with a bulb, and the components of that.
fn lamp(bulb: &str) -> String {
    entity("lamp", 1, None, TRANSFORM) + &entity("bulb", 2, Some(id(1)), bulb)
}

const TRANSFORM: &str = r#"(type: "Transform", position: (0.0, 0.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)),"#;

/// A scene with one lamp, whose id is 9.
fn one_lamp(test: &str) -> Scene {
    let mut scene = Scene::new(test);
    scene.prefab(LAMP, &lamp(&light(10.0)));
    scene.open(&link("lamp", 9, None, LAMP, ""));
    scene
}

fn bulb() -> Uuid {
    part(id(9), &[2])
}

#[test]
fn a_changed_prefab_reaches_every_instance_and_each_keeps_its_own() {
    let mut scene = Scene::new("hundred");
    scene.prefab(LAMP, &lamp(&light(10.0)));
    let all: String = (100..200)
        .map(|own| link("lamp", own, None, LAMP, &bright(&[2], own as f32)))
        .collect();
    scene.open(&all);
    scene.add("sign", 5, part(id(100), &[2]));
    scene.delete(part(id(101), &[2]));
    let before = scene.text();
    let bulb_with = |radius: f32, intensity: f32| {
        format!(r#"(type: "PointLight", intensity: {intensity:?}, radius: {radius:?}),"#)
    };
    // The second time, the prefab has the value that one of them had set.
    for (radius, intensity) in [(3.0, 20.0), (4.0, 150.0), (5.0, 30.0)] {
        scene.prefab(LAMP, &lamp(&bulb_with(radius, intensity)));
        assert!(scene.update());
        assert!(!scene.update(), "nothing is new");
        for own in 100..200 {
            let bulb = scene.try_find(part(id(own), &[2]));
            assert_eq!(bulb.is_none(), own == 101);
            let Some(bulb) = bulb else {
                continue;
            };
            let light = scene.world.get::<&PointLight>(bulb).expect("a light");
            assert_eq!((light.radius, light.intensity), (radius, own as f32));
        }
        assert_eq!(scene.parent(id(5)), Some(part(id(100), &[2])));
        assert_eq!(scene.text(), before, "no override came or went");
        scene.reopen();
    }

    // Taken back while it is the same.
    scene.prefab(LAMP, &lamp(&bulb_with(5.0, 150.0)));
    scene.update();
    scene.revert(id(150), |_| true);
    assert_eq!(scene.overrides(id(150)), []);
    assert!(scene.history.is_dirty());
    let bulb = part(id(150), &[2]);
    scene.undo();
    assert_eq!(scene.text(), before);
    scene.redo();
    scene.prefab(LAMP, &lamp(&bulb_with(5.0, 1.0)));
    scene.update();
    assert_eq!(scene.intensity(bulb), 1.0);
    scene.undo();
    assert_eq!(scene.intensity(bulb), 150.0);
    assert_eq!(scene.text(), before);
}

/// The gate of M18: the innermost of three prefabs changes, and 100 instances of the outermost
/// follow, in the scene that is open, in one behind another tab and in one that was closed.
#[test]
fn a_hundred_instances_of_three_prefabs_follow_the_innermost() {
    const STREET: &str = "street.prefab";
    const AT: [u128; 3] = [4, 3, 2];
    let bulb = |own: u128| part(id(own), &AT);
    let light = |radius: f32, intensity: f32| {
        lamp(&format!(
            r#"(type: "PointLight", intensity: {intensity:?}, radius: {radius:?}),"#
        ))
    };
    let check = |scene: &mut Scene, radius: f32| {
        for own in 100..200 {
            let bulb = scene.find(bulb(own));
            let light = scene.world.get::<&PointLight>(bulb).expect("a light");
            assert_eq!((light.radius, light.intensity), (radius, own as f32));
        }
    };
    let mut scenes = ["open", "parked", "closed"].map(|name| {
        let scene = Scene::new(&format!("hundred_{name}"));
        scene.prefab(LAMP, &light(1.0, 10.0));
        let root = |name| entity(name, 1, None, TRANSFORM);
        scene.prefab(
            POST,
            &(root("post") + &link("lamp", 3, Some(id(1)), LAMP, "")),
        );
        scene.prefab(
            STREET,
            &(root("street") + &link("post", 4, Some(id(1)), POST, "")),
        );
        scene
    });
    // Each has another value. Half of them are in the file, and half are not saved.
    let is_saved = |own: &u128| own.is_multiple_of(2);
    let all = |own: u128| {
        let change = is_saved(&own).then(|| bright(&AT, own as f32));
        link("street", own, None, STREET, &change.unwrap_or_default())
    };
    let all: String = (100..200).map(all).collect();
    let mut saved = String::new();
    for scene in &mut scenes {
        saved = scene.open(&all);
        for own in (100..200).filter(|own| !is_saved(own)) {
            scene.shine(bulb(own), own as f32);
        }
        check(scene, 1.0);
    }
    let edited = scenes[0].text();
    assert_eq!(edited.matches("Set(").count(), 100);
    assert_eq!(saved.matches("Set(").count(), 50);

    // It gets the value of one that is saved, and then that of one that is not.
    let steps = [(3.0, 150.0), (4.0, 151.0), (5.0, 30.0)];
    for (radius, intensity) in steps {
        for scene in &scenes {
            scene.prefab(LAMP, &light(radius, intensity));
        }
        let [open, _, closed] = &mut scenes;
        assert!(open.update());
        check(open, radius);
        assert_eq!(open.text(), edited);
        closed.open_text(&edited);
        check(closed, radius);
        assert_eq!(closed.text(), edited);
    }
    // Nobody looked at this one meanwhile.
    let [open, parked, _] = &mut scenes;
    check(parked, 1.0);
    assert!(parked.update());
    check(parked, 5.0);
    assert_eq!(parked.text(), edited);

    for scene in [open, parked] {
        for _ in 0..50 {
            scene.undo();
        }
        assert_eq!(scene.text(), saved);
        for own in 100..200 {
            let expected = if is_saved(&own) { own as f32 } else { 30.0 };
            assert_eq!(scene.intensity(bulb(own)), expected);
        }
    }
}

/// Of a plugin, say.
#[test]
fn what_was_written_past_the_commands_is_an_override_afterwards() {
    let mut scene = one_lamp("past");
    let write = |scene: &mut Scene, radius: f32| {
        let bulb = scene.find(bulb());
        scene
            .world
            .get::<&mut PointLight>(bulb)
            .expect("a light")
            .radius = radius;
    };
    write(&mut scene, 7.0);
    scene.prefab(LAMP, &lamp(&light(20.0)));
    scene.update();
    let bulb_now = scene.find(bulb());
    let light_now = *scene.world.get::<&PointLight>(bulb_now).expect("a light");
    assert_eq!((light_now.radius, light_now.intensity), (7.0, 20.0));
    assert_eq!(scene.overrides(id(9)).len(), 1);

    // An undo of something else leaves it alone, and so does one of what came before.
    scene.shine(bulb(), 5.0);
    write(&mut scene, 8.0);
    scene.undo();
    let radius = |scene: &mut Scene| {
        let bulb = scene.find(bulb());
        let radius = scene
            .world
            .get::<&PointLight>(bulb)
            .expect("a light")
            .radius;
        radius
    };
    assert_eq!((radius(&mut scene), scene.intensity(bulb())), (8.0, 20.0));
    let text = scene.text();
    write(&mut scene, 9.0);
    scene.shine(bulb(), 5.0);
    scene.undo();
    assert_eq!(radius(&mut scene), 9.0);
    assert_eq!(scene.text(), text.replace("value: 8.0", "value: 9.0"));
}

#[test]
fn the_same_value_again_ends_an_override_and_the_next_one_is_one() {
    let mut scene = one_lamp("same");
    let before = scene.text();
    scene.shine(bulb(), 10.0);
    assert!(!scene.history.is_dirty() && scene.text() == before);
    scene.shine(bulb(), f32::from_bits(10.0_f32.to_bits() + 1));
    assert_eq!(scene.overrides(id(9)).len(), 1);
    scene.shine(bulb(), 10.0);
    assert_eq!(scene.text(), before);
    scene.undo();
    assert_eq!(scene.overrides(id(9)).len(), 1);

    // The prefab met the value. It stays, until somebody sets it again.
    scene.shine(bulb(), 12.0);
    scene.prefab(LAMP, &lamp(&light(12.0)));
    scene.update();
    let met = scene.text();
    assert_eq!(scene.overrides(id(9)).len(), 1);
    scene.shine(bulb(), 12.0);
    assert_eq!(scene.text(), before);
    scene.undo();
    assert_eq!(scene.text(), met);
}

#[test]
fn a_drag_is_one_step() {
    let mut scene = one_lamp("drag");
    let before = scene.text();
    let drag = |scene: &mut Scene, values: &[f32]| {
        for value in values {
            let change = Change {
                id: bulb(),
                part: Part::Component("PointLight".into()),
                path: vec![INTENSITY],
                value: Some(value.to_value()),
            };
            let step = ChangeCommand::new(vec![change], "Change");
            scene.history.edit(step, &mut doc!(scene)).expect("done");
        }
        scene.history.finish();
    };
    drag(&mut scene, &[11.0, 12.0, 13.0]);
    let dragged = scene.text();
    scene.undo();
    assert_eq!(
        (scene.text(), scene.intensity(bulb())),
        (before.clone(), 10.0)
    );
    scene.redo();
    assert_eq!(scene.text(), dragged);
    // From an override to the prefab's value, and back to where it was.
    drag(&mut scene, &[12.0, 10.0]);
    assert_eq!(scene.text(), before);
    scene.undo();
    assert_eq!(scene.text(), dragged);
    let steps = scene.history.undo_description().map(str::to_string);
    drag(&mut scene, &[10.0, 13.0]);
    assert_eq!(scene.text(), dragged);
    scene.undo();
    assert_eq!(scene.text(), before, "{steps:?}: the last one was no step");
}

/// The place of an instance is its own, its scale is not.
#[test]
fn an_undo_leaves_the_place_of_an_instance_alone() {
    let mut scene = one_lamp("place");
    let there = Vec3::new(4.0, 0.0, 0.0);
    scene.set(
        id(9),
        "Transform",
        &[step("scale")],
        Vec3::splat(2.0).to_value(),
    );
    let scaled = scene.text();
    // Past the commands.
    let root = scene.find(id(9));
    scene
        .world
        .get::<&mut Transform>(root)
        .expect("one")
        .position = there;
    scene.undo();
    let transform = *scene.world.get::<&Transform>(root).expect("one");
    assert_eq!((transform.position, transform.scale), (there, Vec3::ONE));
    assert_eq!(scene.overrides(id(9)), []);

    scene.redo();
    scene.set(
        id(9),
        "Transform",
        &[step("position")],
        Vec3::ZERO.to_value(),
    );
    assert_eq!(scene.text(), scaled);
    scene.reopen();
    scene
        .run(ChangeCommand::rename(id(9), "mine"))
        .expect("renamed");
    assert_eq!(scene.overrides(id(9)).len(), 1);
    scene.reopen();
    assert_eq!(scene.name(id(9)), "mine");
    // Without a place it would be none.
    let refused = scene.try_set(id(9), "Transform", &[], None);
    assert!(refused.is_err_and(|why| why.contains("always has a place")));
}

#[test]
fn a_list_that_an_instance_changed_stays_as_it_is() {
    let mut scene = Scene::new("list");
    let mesh = |paths: &str| {
        format!(r#"(type: "MeshRenderer", mesh_path: "m", material_paths: [{paths}]),"#)
    };
    scene.prefab(LAMP, &lamp(&mesh(r#""a", "b""#)));
    scene.open(&link("lamp", 9, None, LAMP, ""));
    let slot = [step("material_paths"), Step::Index(1)];
    scene.set(bulb(), "MeshRenderer", &slot, "mine".to_string().to_value());
    let changed = scene.text();
    let paths = |scene: &mut Scene| {
        let list = scene.overrides(id(9));
        let entity = scene.find(bulb());
        let component = scene.registry.get("MeshRenderer").expect("known");
        let value = component.read(&scene.world, entity).expect("there");
        let Some(Value::List(paths)) = value.field("material_paths").cloned() else {
            panic!("no list");
        };
        let paths = paths
            .iter()
            .filter_map(|it| it.as_text().map(str::to_string));
        (paths.collect::<Vec<_>>(), list.len())
    };
    scene.prefab(LAMP, &lamp(&mesh(r#""new", "a", "b""#)));
    scene.update();
    assert_eq!(paths(&mut scene), (vec!["a".into(), "mine".into()], 1));
    assert_eq!(scene.text(), changed);
    scene.revert(id(9), |_| true);
    assert_eq!(
        paths(&mut scene),
        (vec!["new".into(), "a".into(), "b".into()], 0)
    );
}

/// All components with values of all kinds, one that nobody knows, and one that has no
/// place in Rust.
#[test]
fn an_instance_that_nobody_changed_has_no_override() {
    let mut scene = Scene::new("random");
    let mut dice = schema::sample::Dice::new(11);
    for round in 0..20 {
        let mut root = EntityData::new("root").with_id(id(1));
        let mut child = EntityData::new("child").with_id(id(2));
        child.parent = Some(rust_engine::engine::scene::ParentData {
            guid: Some(id(1).to_string()),
            ..Default::default()
        });
        for component in scene.registry.iter() {
            let value = dice.of_type(component.ty, round);
            root.components.push((component.ty.key.clone(), value));
            let value = dice.of_type(component.ty, round + 1);
            child.components.push((component.ty.key.clone(), value));
        }
        let unknown = Value::Raw(r#"(type: "Later", x: Some(1), y: "a")"#.into());
        child.components.push(("Later".into(), unknown));
        let odd = r#"(type: "Camera", fov: 60.0, lens: Fish(2))"#;
        let (_, camera) = child
            .components
            .iter_mut()
            .find(|(key, _)| key == "Camera")
            .expect("one");
        let known = scene.registry.get("Camera").expect("known");
        *camera = known
            .ty
            .read(&schema::Node::parse(odd).expect("a text"), "type");
        let prefab = rust_engine::engine::scene::Prefab {
            name: "p".into(),
            description: String::new(),
            entities: vec![root, child],
            editor: Default::default(),
        };
        std::fs::write(scene.folder.join(LAMP), prefab.to_text(&scene.registry)).expect("written");
        let text = scene.open(&link("x", 9, None, LAMP, ""));
        assert_eq!(scene.overrides(id(9)), [], "round {round}");
        scene.play_and_stop();
        scene.reopen();
        assert_eq!(scene.text(), text);
    }
}

#[test]
fn a_save_never_reads_a_prefab() {
    let mut scene = one_lamp("save");
    scene.shine(bulb(), 11.0);
    let before = scene.text();
    scene.prefab(LAMP, &lamp(&light(30.0)));
    assert_eq!(scene.text(), before);
    let text = scene.text();
    scene.open_text(&text);
    scene.revert(id(9), |_| true);
    assert_eq!(scene.intensity(bulb()), 30.0);
}

#[test]
fn an_undo_gives_what_the_prefab_has_by_then() {
    let with = |rest: &str| format!(r#"(type: "PointLight", {rest}),"#);
    // The same field, and another one of the component.
    let mut scene = one_lamp("undo");
    let before = scene.text();
    scene.shine(bulb(), 5.0);
    scene.prefab(LAMP, &lamp(&with("intensity: 30.0, radius: 3.0")));
    scene.update();
    scene.undo();
    assert_eq!(
        (scene.intensity(bulb()), scene.text()),
        (30.0, before.clone())
    );
    scene.redo();
    assert_eq!(scene.intensity(bulb()), 5.0);
    scene.undo();

    // A component that was removed.
    scene
        .try_set(bulb(), "PointLight", &[], None)
        .expect("removed");
    let without = scene.text();
    scene.prefab(LAMP, &lamp(&with("intensity: 40.0")));
    scene.update();
    assert_eq!(scene.text(), without);
    scene.undo();
    assert_eq!(
        (scene.intensity(bulb()), scene.text()),
        (40.0, before.clone())
    );

    // A part that was deleted, with what the scene has below it.
    scene.add("sign", 5, bulb());
    let with_sign = scene.text();
    scene.delete(bulb());
    assert_eq!(
        (scene.tree(), scene.overrides(id(9)).len()),
        ("lamp".into(), 1)
    );
    scene.prefab(LAMP, &lamp(&with("intensity: 50.0")));
    scene.update();
    assert_eq!(scene.tree(), "lamp");
    scene.undo();
    assert_eq!(scene.tree(), "lamp(bulb(sign))");
    assert_eq!(
        (scene.intensity(bulb()), scene.text()),
        (50.0, with_sign.clone())
    );
    scene.redo();
    assert_eq!(scene.tree(), "lamp");
    scene.undo();
    assert_eq!(scene.text(), with_sign);
}

#[test]
fn an_undo_goes_on_past_a_part_that_is_gone() {
    let mut scene = one_lamp("gone");
    let before = scene.text();
    scene.shine(bulb(), 5.0);
    scene.add("sign", 5, bulb());
    scene.shine(bulb(), 6.0);
    assert!(scene.tree() == "lamp(bulb(sign))");
    let (sign, lamp_root) = (scene.find(id(5)), scene.find(id(9)));
    let place = doc!(scene).drop_place(sign, lamp_root, DropMode::InsertBelow);
    scene
        .run(MoveCommand::new(id(5), place.expect("another")))
        .expect("moved");
    let all = scene.text();

    scene.prefab(LAMP, &entity("lamp", 1, None, TRANSFORM));
    scene.update();
    assert_eq!((scene.unused(id(9)), scene.text()), (1, all.clone()));
    // Back under the bulb, which is no more: it is below the instance and marked.
    scene.undo();
    assert_eq!(scene.tree(), "lamp(sign)");
    let sign = scene.find(id(5));
    let missing = scene
        .world
        .get::<&MissingParent>(sign)
        .expect("marked")
        .guid
        .clone();
    assert_eq!(missing, Some(bulb().to_string()));
    scene.undo();
    scene.undo();
    assert_eq!((scene.tree(), scene.unused(id(9))), ("lamp".into(), 1));
    scene.undo();
    assert_eq!((scene.unused(id(9)), scene.text()), (0, before));
    for _ in 0..4 {
        scene.redo();
    }
    assert_eq!(scene.text(), all);
    scene.undo();

    // And all is as before when it is back.
    scene.prefab(LAMP, &lamp(&light(10.0)));
    scene.update();
    assert_eq!(scene.tree(), "lamp(bulb(sign))");
    assert_eq!(scene.intensity(bulb()), 6.0);
    scene.redo();
    assert_eq!(scene.text(), all);
}

#[test]
fn an_added_child_can_be_deleted_after_its_parent_was_lost() {
    let mut scene = one_lamp("lost_child");
    scene.add("sign", 5, bulb());
    scene.delete(id(5));
    scene.prefab(LAMP, &entity("lamp", 1, None, TRANSFORM));
    scene.update();
    scene.undo();
    assert_eq!(scene.tree(), "lamp(sign)");
    scene.undo();
    scene.redo();
    assert_eq!(scene.tree(), "lamp(sign)");
    scene.redo();
    assert_eq!(scene.tree(), "lamp");
    scene.undo();
    scene.prefab(LAMP, &lamp(""));
    scene.update();
    assert_eq!(scene.tree(), "lamp(bulb(sign))");
}

fn runner(names: Uuid) -> String {
    format!(
        r#"(type: "GraphRunner", graph: "g", values: {{"it": (type: "Object", id: "{names}")}}),"#
    )
}

fn named(scene: &mut Scene, id: Uuid) -> Option<Uuid> {
    let entity = scene.find(id);
    let runner = scene.world.get::<&GraphRunner>(entity).expect("a runner");
    match &runner.values["it"] {
        ObjectValue::Object { id } => Uuid::parse_str(id).ok(),
        _ => None,
    }
}

#[test]
fn a_graph_value_names_the_right_entity_everywhere() {
    let mut scene = Scene::new("values");
    // The root names its bulb, and a switch of the scene that of its lamp.
    let with = |first: &str| {
        entity("lamp", 1, None, &(TRANSFORM.to_string() + &runner(id(2))))
            + first
            + &entity("bulb", 2, Some(id(1)), &light(1.0))
    };
    scene.prefab(LAMP, &with(""));
    let lamps = [8, 9].map(|own| {
        let bulb = part(id(own), &[2]);
        link("lamp", own, None, LAMP, "")
            + &entity("switch", own + 10, Some(id(own)), &runner(bulb))
    });
    scene.open(&lamps.concat());
    let check = |scene: &mut Scene| {
        for own in [8, 9] {
            assert_eq!(named(scene, id(own)), Some(part(id(own), &[2])));
            assert_eq!(named(scene, id(own + 10)), Some(part(id(own), &[2])));
        }
    };
    check(&mut scene);
    scene.reopen();
    check(&mut scene);
    scene.prefab(LAMP, &with(&entity("new", 3, Some(id(1)), "")));
    scene.update();
    check(&mut scene);

    // One value is an override: it names the switch.
    let value = ObjectValue::Object {
        id: id(19).to_string(),
    };
    let path = [step("values"), Step::Key("it".into())];
    scene.set(id(9), "GraphRunner", &path, value.to_value());
    let copy = scene.duplicate(id(9));
    assert_ne!(copy, id(9));
    let switch = named(&mut scene, copy).expect("an object");
    assert_ne!(switch, id(19));
    assert_eq!(scene.parent(switch), Some(copy));
    assert_eq!(named(&mut scene, switch), Some(part(copy, &[2])));
    assert_eq!(scene.overrides(copy).len(), 1);
    scene.reopen();
    assert_eq!(named(&mut scene, copy), Some(switch));
}

/// Its whole file is as it was, also twice, and it is what it was once all is back.
#[test]
fn nothing_is_lost_while_a_prefab_is_not_what_it_was() {
    let mut scene = Scene::new("nothing_lost");
    let whole = lamp(&light(10.0));
    scene.prefab(LAMP, &whole);
    let sign = entity("sign", 5, Some(bulb()), "").replace(
        r#"")),"#,
        &format!(r#""), parent_instance: Some("{}")),"#, id(9)),
    );
    let runner = entity("watcher", 6, None, &runner(bulb()));
    let lamp_link = link("lamp", 9, None, LAMP, &bright(&[2], 7.0));
    let text = scene.open(&(lamp_link + &sign + &runner));
    let less = entity("lamp", 1, None, TRANSFORM);
    for change in ["missing", &less, &lamp("")] {
        for is_open in [true, false] {
            match change {
                "missing" => scene.without_prefab(LAMP),
                file => scene.prefab(LAMP, file),
            }
            if is_open {
                assert!(scene.update());
            }
            for _ in 0..2 {
                if !is_open {
                    scene.open_text(&text);
                }
                assert_eq!(scene.text(), text, "{change}");
                scene.play_and_stop();
                assert_eq!(scene.text(), text, "{change}");
            }
            assert!(scene.try_find(id(5)).is_some());
            scene.prefab(LAMP, &whole);
            assert!(scene.update());
            assert_eq!(scene.text(), text);
            assert_eq!(scene.tree(), "lamp(bulb(sign)) watcher");
            assert_eq!(scene.intensity(bulb()), 7.0);
        }
    }

    // One that says nothing of its place.
    let bare = link("lamp", 9, None, "gone.prefab", "");
    let text = scene.open(&bare);
    assert!(!text.contains("position"), "{text}");
}

#[test]
fn a_shape_that_is_another_one_now_leaves_the_override_unused() {
    let mut scene = Scene::new("shape");
    let collider = |shape: &str| lamp(&format!(r#"(type: "Collider", shape: {shape}),"#));
    let capsule = r#"{"type": "Capsule", "half_height": 1.0, "radius": 0.5}"#;
    scene.prefab(LAMP, &collider(capsule));
    scene.open(&link("lamp", 9, None, LAMP, ""));
    let radius = [step("shape"), Step::Case("Capsule".into()), RADIUS];
    scene.set(bulb(), "Collider", &radius, 3.0_f32.to_value());
    let text = scene.text();
    scene.prefab(LAMP, &collider(r#"{"type": "Ball", "radius": 9.0}"#));
    scene.update();
    let shape = |scene: &mut Scene| {
        let entity = scene.find(bulb());
        let shape = scene
            .world
            .get::<&Collider>(entity)
            .expect("one")
            .shape
            .clone();
        shape
    };
    assert!(matches!(shape(&mut scene), ColliderShape::Ball { radius } if radius == 9.0));
    assert_eq!((scene.unused(id(9)), scene.text()), (1, text.clone()));
    scene.prefab(LAMP, &collider(capsule));
    scene.update();
    assert!(matches!(shape(&mut scene), ColliderShape::Capsule { radius, .. } if radius == 3.0));
    assert_eq!((scene.unused(id(9)), scene.text()), (0, text));

    // The other way round: the instance has a ball, and stays one.
    scene.undo();
    let ball = ColliderShape::Ball { radius: 2.0 }.to_value();
    scene.set(bulb(), "Collider", &[step("shape")], ball);
    let text = scene.text();
    assert_eq!(scene.overrides(id(9)).len(), 1);
    scene.prefab(LAMP, &collider(r#"{"type": "Ball", "radius": 9.0}"#));
    scene.update();
    assert_eq!(scene.text(), text, "a changed base makes no override");
    let radius = [step("shape"), Step::Case("Ball".into()), RADIUS];
    scene.set(bulb(), "Collider", &radius, 4.0_f32.to_value());
    assert_eq!(
        scene.overrides(id(9)).len(),
        1,
        "it is the shape that is set"
    );
    scene.reopen();
    assert!(matches!(shape(&mut scene), ColliderShape::Ball { radius } if radius == 4.0));
}

#[test]
fn a_component_of_the_instance_alone_stays_its_own() {
    let mut scene = Scene::new("added");
    scene.prefab(LAMP, &lamp(""));
    scene.open(&link("lamp", 9, None, LAMP, ""));
    let before = scene.text();
    let new = PointLight {
        intensity: 5.0,
        ..PointLight::default()
    };
    scene.set(bulb(), "PointLight", &[], new.to_value());
    let text = scene.text();
    scene.prefab(LAMP, &lamp(&light(30.0)));
    scene.update();
    assert_eq!((scene.intensity(bulb()), scene.text()), (5.0, text.clone()));
    scene.shine(bulb(), 6.0);
    assert_eq!(scene.overrides(id(9)).len(), 1);
    scene.undo();
    assert_eq!(scene.text(), text);
    scene.revert(id(9), |_| true);
    assert_eq!(
        (scene.intensity(bulb()), scene.text()),
        (30.0, before.clone())
    );
    scene.undo();
    scene.undo();
    assert_eq!((scene.intensity(bulb()), scene.text()), (30.0, before));
}

/// A number where the prefab has an object, and one that is no more.
#[test]
fn an_entry_of_another_kind_comes_back_from_the_file() {
    let mut scene = Scene::new("kinds");
    let door = runner(id(2)).replace(")}", r#"), "n": (type: "Int", value: 1)}"#);
    scene.prefab(LAMP, &lamp(&door));
    scene.open(&link("lamp", 9, None, LAMP, ""));
    let entry = |name: &str| [step("values"), Step::Key(name.into())];
    let float = ObjectValue::Float { value: 2.0 };
    scene.set(bulb(), "GraphRunner", &entry("it"), float.to_value());
    scene
        .try_set(bulb(), "GraphRunner", &entry("n"), None)
        .expect("removed");
    scene.set(bulb(), "GraphRunner", &entry("new"), float.to_value());
    let check = |scene: &mut Scene| {
        let entity = scene.find(bulb());
        let runner = scene.world.get::<&GraphRunner>(entity).expect("one");
        let values: Vec<_> = runner
            .values
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        assert_eq!(
            values,
            [("it".into(), float.clone()), ("new".into(), float.clone())]
        );
    };
    check(&mut scene);
    let count = scene.overrides(id(9)).len();
    assert_eq!(count, 4, "two for the one of another kind");
    scene.reopen();
    check(&mut scene);
    assert_eq!(scene.overrides(id(9)).len(), count);
    let whole = scene.text();
    for _ in 0..3 {
        scene.undo();
    }
    assert_eq!(scene.overrides(id(9)), []);
    for _ in 0..3 {
        scene.redo();
    }
    assert_eq!(scene.text(), whole);
}

/// Whatever is made of an instance, its overrides make the same of it again, and nothing is
/// found that is not in the list already.
#[test]
fn the_overrides_say_all_and_nothing_twice() {
    let mut scene = Scene::new("invariant");
    let mut dice = schema::sample::Dice::new(3);
    for round in 0..60 {
        let data = |dice: &mut schema::sample::Dice| {
            let mut data = EntityData::new("root").with_id(id(1));
            for (place, component) in scene.registry.iter().enumerate() {
                if component.ty.key == "Transform" || (place + round) % 3 != 0 {
                    let value = dice.of_type(component.ty, round);
                    data.components.push((component.ty.key.clone(), value));
                }
            }
            data
        };
        let (base, other, third) = (data(&mut dice), data(&mut dice), data(&mut dice));
        let write = |scene: &Scene, data: &rust_engine::engine::scene::EntityData| {
            let prefab = rust_engine::engine::scene::Prefab {
                name: "p".into(),
                description: String::new(),
                entities: vec![data.clone()],
                editor: Default::default(),
            };
            let text = prefab.to_text(&scene.registry);
            std::fs::write(scene.folder.join(LAMP), text).expect("written");
        };
        write(&scene, &base);
        scene.open(&link("x", 9, None, LAMP, ""));
        let root = scene.find(id(9));
        for component in scene.registry.iter() {
            match other.component(&component.ty.key) {
                Some(value) => assert!(component.insert(&mut scene.world, root, value)),
                None => component.remove(&mut scene.world, root),
            }
        }
        let now = scene.registry.read(&scene.world, root);
        scene.reopen();
        let root = scene.find(id(9));
        assert_eq!(
            scene.registry.read(&scene.world, root),
            now,
            "round {round}"
        );
        assert_eq!(scene.unused(id(9)), 0);

        // Another prefab brings no new override.
        let count = scene.overrides(id(9)).len();
        write(&scene, &third);
        assert!(scene.update());
        assert_eq!(scene.overrides(id(9)).len(), count, "round {round}");
        scene.reopen();
    }
}

/// A lamp whose bulb is brighter, one of those that is red, and a post with two of them.
fn variants(scene: &Scene) {
    scene.prefab(LAMP, &lamp(&light(10.0)));
    let mid = link("mid", 3, None, LAMP, &bright(&[2], 20.0)) + &entity("m", 4, Some(id(3)), "");
    scene.prefab("mid.prefab", &mid);
    let top = link("top", 5, None, "mid.prefab", &bright(&[2], 30.0));
    let top = top + &entity("t", 6, Some(part(id(5), &[2])), &runner(part(id(5), &[2])));
    scene.prefab("top.prefab", &top);
}

#[test]
fn a_variant_is_unlinked_level_by_level_and_keeps_its_ids() {
    let mut scene = Scene::new("variants");
    variants(&scene);
    scene
        .open(&(link("x", 9, None, "top.prefab", "") + &entity("watch", 7, None, &runner(bulb()))));
    let radius = [RADIUS];
    scene.set(bulb(), "PointLight", &radius, 3.0_f32.to_value());
    scene.add("added", 8, bulb());
    let tree = "x(bulb(t added) m) watch";
    assert_eq!(scene.tree(), tree);
    let ids = |scene: &Scene| {
        let mut ids: Vec<_> = scene
            .world
            .query::<&EntityGuid>()
            .iter()
            .map(|(_, id)| id.0)
            .collect();
        ids.sort();
        ids
    };
    let (all, before) = (ids(&scene), scene.text());
    let mut texts = vec![before.clone()];
    for prefab in [Some("mid.prefab"), Some(LAMP), None] {
        scene.run(UnlinkCommand::new(id(9))).expect("unlinked");
        for _ in 0..2 {
            let root = scene.find(id(9));
            let instance = scene.world.get::<&Instance>(root).ok();
            let now = instance.map(|it| it.link.prefab.clone());
            assert_eq!(now.as_deref(), prefab);
            assert_eq!(scene.tree(), tree);
            assert_eq!(ids(&scene), all);
            assert_eq!(scene.intensity(bulb()), 30.0);
            let entity = scene.find(bulb());
            let light = *scene.world.get::<&PointLight>(entity).expect("a light");
            assert_eq!(light.radius, 3.0);
            assert_eq!(named(&mut scene, id(7)), Some(bulb()));
            assert_eq!(named(&mut scene, part(id(9), &[6])), Some(bulb()));
            scene.reopen();
        }
        texts.push(scene.text());
    }
    assert!(scene.run(UnlinkCommand::new(id(9))).is_err());
    for text in texts.iter().rev().skip(1) {
        scene.undo();
        assert_eq!(&scene.text(), text);
    }
    for text in &texts[1..] {
        scene.redo();
        assert_eq!(&scene.text(), text);
    }
}

/// A post with two lamps, in which one was moved, and one shines more.
fn a_post(test: &str) -> Scene {
    let mut scene = Scene::new(test);
    scene.prefab(LAMP, &lamp(&light(10.0)));
    let post = entity("post", 1, None, TRANSFORM)
        + &link("left", 3, Some(id(1)), LAMP, &bright(&[2], 20.0))
        + &link("right", 4, Some(id(1)), LAMP, "")
        + &entity(
            "wire",
            5,
            Some(part(id(3), &[2])),
            &runner(part(id(4), &[2])),
        );
    scene.prefab(POST, &post);
    scene.open(&link("post", 9, None, POST, ""));
    assert_eq!(scene.tree(), "post(left(bulb(wire)) right(bulb))");
    scene
}

#[test]
fn an_instance_inside_takes_over_what_the_outer_one_changed() {
    let mut scene = a_post("inside");
    let (left, left_bulb) = (part(id(9), &[3]), part(id(9), &[3, 2]));
    // What a link says itself, when it is one of the scene.
    let there = Vec3::new(1.0, 2.0, 3.0);
    scene.set(left, "Transform", &[step("position")], there.to_value());
    scene
        .run(ChangeCommand::rename(left, "mine"))
        .expect("renamed");
    scene.set(left_bulb, "PointLight", &[RADIUS], 3.0_f32.to_value());
    scene.shine(left_bulb, 25.0);
    scene.delete(part(id(9), &[4, 2]));
    scene.reopen();
    let before = scene.text();
    let tree = "post(mine(bulb(wire)) right)";
    assert_eq!(scene.tree(), tree);

    scene.run(UnlinkCommand::new(id(9))).expect("unlinked");
    for _ in 0..2 {
        assert_eq!(scene.tree(), tree);
        assert_eq!(scene.overrides(left).len(), 2);
        assert_eq!(scene.overrides(part(id(9), &[4])).len(), 1);
        let entity = scene.find(left);
        let position = scene.world.get::<&Transform>(entity).expect("one").position;
        assert_eq!(position, there);
        assert_eq!(scene.intensity(left_bulb), 25.0);
        let wire = part(id(9), &[5]);
        assert_eq!(scene.parent(wire), Some(left_bulb));
        assert_eq!(named(&mut scene, wire), Some(part(id(9), &[4, 2])));
        scene.reopen();
    }
    scene.undo();
    assert_eq!(scene.text(), before);

    // A copy of it is one more of them, beside it and no part. A copy of its bulb is plain.
    let copy = scene.duplicate(left);
    assert_eq!(
        scene.tree(),
        "post(mine(bulb(wire)) right mine(bulb(wire)))"
    );
    let entity = scene.find(copy);
    let prefab = scene
        .world
        .get::<&Instance>(entity)
        .expect("one")
        .link
        .prefab
        .clone();
    assert_eq!((&*prefab, scene.overrides(copy).len()), (LAMP, 2));
    assert_eq!(scene.intensity(part(copy, &[2])), 25.0);
    scene.reopen();
    scene.undo();
    assert_eq!(scene.text(), before);
    let copy = scene.duplicate(left_bulb);
    assert_eq!(scene.tree(), "post(mine(bulb(wire) bulb(wire)) right)");
    let entity = scene.find(copy);
    assert!(scene.world.get::<&Instance>(entity).is_err());
    assert_eq!(scene.intensity(copy), 25.0);
    scene.reopen();
}

/// The order of the list of the instance stays, and so does the order of its parts.
#[test]
fn what_is_done_to_parts_is_undone_in_place() {
    let mut scene = a_post("order");
    let before = scene.text();
    let parts = [
        part(id(9), &[3, 2]),
        part(id(9), &[4, 2]),
        part(id(9), &[3]),
    ];
    let mut texts = vec![before];
    for own in parts {
        scene.set(own, "Transform", &[], Transform::new(Vec3::X).to_value());
        texts.push(scene.text());
        scene
            .run(ChangeCommand::rename(own, "new"))
            .expect("renamed");
        texts.push(scene.text());
    }
    scene.revert(id(9), |it| it.part == links::Part::Name);
    texts.push(scene.text());
    scene.add("sign", 7, parts[0]);
    texts.push(scene.text());
    for own in parts.into_iter().rev().take(2) {
        scene.delete(own);
        texts.push(scene.text());
    }
    for (step, text) in texts.iter().enumerate().rev().skip(1) {
        scene.undo();
        assert_eq!(&scene.text(), text, "undo to {step}");
        scene.reopen();
    }
    for text in &texts[1..] {
        scene.redo();
        assert_eq!(&scene.text(), text);
    }
}

#[test]
fn a_part_stays_where_it_is_and_others_come_after_it() {
    let mut scene = a_post("stays");
    let before = scene.text();
    scene.add("sign", 7, id(9));
    let (sign, left) = (scene.find(id(7)), scene.find(part(id(9), &[3])));
    let place = doc!(scene).drop_place(sign, left, DropMode::InsertAbove);
    if let Some(place) = place {
        scene.run(MoveCommand::new(id(7), place)).expect("moved");
    }
    assert_eq!(scene.tree(), "post(left(bulb(wire)) right(bulb) sign)");
    let place = doc!(scene).drop_place(left, sign, DropMode::InsertBelow);
    let left_id = part(id(9), &[3]);
    let refused = scene.run(MoveCommand::new(left_id, place.expect("another")));
    assert!(refused.is_err_and(|why| why.contains("unlink")));
    scene.undo();
    assert_eq!(scene.text(), before);
}

#[test]
fn an_edit_is_kept_while_the_prefab_is_away() {
    let mut scene = one_lamp("away");
    let before = scene.text();
    scene.shine(bulb(), 5.0);
    scene.shine(bulb(), 6.0);
    scene.without_prefab(LAMP);
    assert!(scene.update());
    assert_eq!(scene.tree(), "lamp");
    scene.undo();
    scene.redo();
    scene.prefab(LAMP, &lamp(&light(10.0)));
    assert!(scene.update());
    assert_eq!(scene.intensity(bulb()), 6.0);
    scene.undo();
    assert_eq!(scene.intensity(bulb()), 5.0);
    scene.undo();
    assert_eq!(scene.text(), before);
}

#[test]
fn of_an_instance_without_its_prefab_only_its_own_can_change() {
    let mut scene = one_lamp("without");
    scene.shine(bulb(), 5.0);
    scene.without_prefab(LAMP);
    scene.update();
    let scale = Vec3::splat(2.0).to_value();
    let refused = scene.try_set(id(9), "Transform", &[step("scale")], Some(scale));
    assert!(refused.is_err_and(|why| why.contains("missing")));
    let new = PointLight::default().to_value();
    assert!(scene.try_set(id(9), "PointLight", &[], Some(new)).is_err());
    assert!(scene.run(UnlinkCommand::new(id(9))).is_err());

    let there = Vec3::X.to_value();
    scene.set(id(9), "Transform", &[step("position")], there);
    scene.add("sign", 5, id(9));
    let copy = scene.duplicate(id(9));
    assert_eq!(scene.overrides(copy).len(), 1);
    scene.undo();
    scene.reopen();
    scene.revert(id(9), |_| true);
    scene.reopen();
    scene.prefab(LAMP, &lamp(&light(10.0)));
    scene.update();
    assert_eq!(scene.tree(), "lamp(bulb sign)");
    assert_eq!(scene.intensity(bulb()), 10.0);
    let root = scene.find(id(9));
    let transform = *scene.world.get::<&Transform>(root).expect("one");
    assert_eq!(transform.position, Vec3::X);
    scene.undo();
    assert_eq!(scene.intensity(bulb()), 5.0);
}

/// In the tab of a prefab.
#[test]
fn a_prefab_cannot_go_into_itself() {
    let mut scene = a_post("circle");
    for (path, wanted, is_refused) in [
        (LAMP, LAMP, true),
        (LAMP, POST, true),
        ("./lamp.prefab", POST, true),
        (POST, LAMP, false),
        ("s.scene", POST, false),
    ] {
        scene.path = path.into();
        let mut link = EntityData::new("new").with_id(id(77));
        link.link = Some(links::Link {
            prefab: wanted.into(),
            ..Default::default()
        });
        let before = scene.text();
        let end = doc!(scene).end_of(None);
        let done = scene.run(SpawnCommand::of_new("Add", vec![link], end));
        assert_eq!(done.is_err(), is_refused, "{wanted} in {path}");
        match done {
            Err(why) => assert!(why.contains("contains"), "{why}"),
            Ok(_) => scene.undo(),
        }
        assert_eq!(scene.text(), before);
    }
}

/// What could not be read again is not written.
#[test]
fn a_prefab_that_is_a_mistake_is_not_saved() {
    let scene = a_post("mistakes");
    let entity = |own| EntityData::new("e").with_id(id(own));
    let link = |own, path: &str| {
        let mut entity = entity(own);
        entity.link = Some(links::Link {
            prefab: path.into(),
            ..Default::default()
        });
        entity
    };
    let save = |path: &str, entities: Vec<EntityData>| {
        let prefab = Prefab {
            name: "p".into(),
            description: String::new(),
            entities,
            editor: Default::default(),
        };
        let saved = prefab.save(&scene.registry, &scene.files, path);
        (saved, scene.files.read_bytes(path).ok())
    };
    let before = scene.files.read_bytes(LAMP).ok();
    let (circle, after) = save(LAMP, vec![entity(1), link(2, POST)]);
    assert!(circle.expect_err("a circle").contains("contains"));
    assert_eq!(after, before);
    let (twins, file) = save("new.prefab", vec![entity(1), entity(1)]);
    assert!(twins.is_err() && file.is_none());
    // No one tree.
    let (roots, file) = save("new.prefab", vec![entity(1), entity(2)]);
    assert!(roots.is_err() && file.is_none());
    // One whose prefab is not there can be saved.
    let mut inside = link(2, "missing.prefab");
    inside.parent = Some(ParentData {
        name: "e".into(),
        guid: Some(id(1).to_string()),
        instance: None,
    });
    let (saved, file) = save("new.prefab", vec![entity(1), inside]);
    assert!(saved.is_ok() && file.is_some(), "{saved:?}");
}

/// Half written, or one that contains itself by now.
#[test]
fn a_prefab_that_cannot_be_used_leaves_the_instances_as_they_are() {
    let mut scene = one_lamp("broken");
    scene.shine(bulb(), 5.0);
    let text = scene.text();
    let half = prefab(LAMP, &lamp(""));
    let circle = prefab(LAMP, &link("x", 1, None, LAMP, ""));
    for file in [&half[..half.len() / 2], "", &circle] {
        std::fs::write(scene.folder.join(LAMP), file).expect("written");
        let old = scene.find(bulb());
        let updated = scene.update_and_say();
        assert!(updated.error.is_some() && !updated.is_new, "{file}");
        assert_eq!((scene.find(bulb()), scene.text()), (old, text.clone()));
    }
    // A delete is undone all the same, if the scene can have the prefab at all.
    scene.prefab(LAMP, &lamp(&light(1.0)));
    assert!(scene.update());
    assert_eq!(scene.intensity(bulb()), 5.0);
}

/// One that is broken is no reason for another one to wait.
#[test]
fn a_broken_prefab_does_not_hold_up_the_others() {
    let mut scene = Scene::new("others");
    scene.prefab(LAMP, &lamp(&light(10.0)));
    scene.prefab(POST, &link("post", 1, None, "inner.prefab", ""));
    scene.prefab("inner.prefab", &lamp(&light(10.0)));
    scene.open(&(link("lamp", 9, None, LAMP, "") + &link("post", 8, None, POST, "")));
    let inner = scene.find(part(id(8), &[2]));
    std::fs::write(scene.folder.join("inner.prefab"), "(version").expect("written");
    scene.prefab(LAMP, &lamp(&light(20.0)));
    let updated = scene.update_and_say();
    assert!(
        updated.is_new
            && updated
                .error
                .is_some_and(|why| why.contains("inner.prefab"))
    );
    assert_eq!(scene.intensity(bulb()), 20.0);
    assert_eq!(scene.find(part(id(8), &[2])), inner);
    // It is said once, and looked at again when the file is another one.
    assert!(!has_changed_prefabs(&doc!(scene)));
    scene.prefab("inner.prefab", &lamp(&light(30.0)));
    assert!(scene.update());
    assert_eq!(scene.intensity(part(id(8), &[2])), 30.0);

    // One that contains itself.
    let circle = entity("lamp", 1, None, TRANSFORM) + &link("x", 2, Some(id(1)), POST, "");
    scene.prefab("inner.prefab", &circle);
    scene.prefab(LAMP, &lamp(&light(40.0)));
    let updated = scene.update_and_say();
    let error = updated.error.expect("a circle");
    assert!(updated.is_new && error.contains("contains"), "{error}");
    assert_eq!(scene.intensity(bulb()), 40.0);
    assert_eq!(scene.intensity(part(id(8), &[2])), 30.0);
}

/// One that somebody added below a part of a broken one.
#[test]
fn an_instance_below_a_broken_one_is_updated() {
    let mut scene = Scene::new("below_broken");
    scene.prefab(LAMP, &lamp(&light(10.0)));
    scene.prefab(POST, &two_bulbs(1));
    let lamp_there = link("lamp", 8, Some(part(id(9), &[3])), LAMP, "");
    let text = scene.open(&(link("post", 9, None, POST, "") + &lamp_there));
    std::fs::write(scene.folder.join(POST), "(version").expect("written");
    scene.prefab(LAMP, &lamp(&light(20.0)));
    let updated = scene.update_and_say();
    assert!(updated.is_new && updated.error.is_some());
    assert_eq!(scene.tree(), "post(bulb second(lamp(bulb)))");
    assert_eq!(scene.intensity(part(id(8), &[2])), 20.0);

    // The other way round, the outer one waits, and is not forgotten.
    scene.prefab(POST, &two_bulbs(2));
    std::fs::write(scene.folder.join(LAMP), "(version").expect("written");
    let updated = scene.update_and_say();
    assert!(!updated.is_new && updated.error.is_some());
    assert_eq!(scene.tree(), "post(bulb second(lamp(bulb)))");
    scene.prefab(LAMP, &lamp(&light(30.0)));
    assert!(scene.update());
    assert_eq!(scene.tree(), "post(bulb(second(lamp(bulb))))");
    assert_eq!(scene.intensity(part(id(8), &[2])), 30.0);
    assert_eq!(scene.text(), text);
}

#[test]
fn a_prefab_that_went_away_is_named() {
    let mut scene = one_lamp("named");
    scene.without_prefab(LAMP);
    let updated = scene.update_and_say();
    assert_eq!((updated.is_new, updated.error), (true, None));
    assert!(updated.messages.iter().any(|it| it.contains(LAMP)));
}

/// While a file is half written nothing is made of it, also by an undo.
#[test]
fn an_undo_waits_for_a_broken_prefab() {
    let mut scene = one_lamp("undo_broken");
    let before = scene.text();
    scene.delete(bulb());
    let after = scene.text();
    std::fs::write(scene.folder.join(LAMP), "(version").expect("written");
    let undone = scene.history.undo(&mut doc!(scene));
    assert!(undone.is_err_and(|why| why.contains(LAMP)));
    assert_eq!(scene.text(), after);
    scene.prefab(LAMP, &lamp(&light(10.0)));
    scene.undo();
    assert_eq!(scene.text(), before);

    // The same for all of the instance.
    scene.delete(id(9));
    std::fs::write(scene.folder.join(LAMP), "(version").expect("written");
    assert!(scene.history.undo(&mut doc!(scene)).is_err());
    assert_eq!(scene.tree(), "");
    scene.prefab(LAMP, &lamp(&light(10.0)));
    scene.undo();
    assert_eq!(scene.text(), before);
}

/// Of a delete of several, all is done or nothing, and it can be tried again.
#[test]
fn a_delete_that_is_refused_has_changed_nothing() {
    let mut scene = Scene::new("all_or_none");
    let paths = [POST, LAMP, "other.prefab"];
    for path in paths {
        scene.prefab(path, &lamp(""));
    }
    scene.open(
        &(link("post", 9, None, POST, "")
            + &link("lamp", 8, Some(bulb()), LAMP, "")
            + &link("other", 7, None, "other.prefab", "")
            + &entity("extra", 6, None, "")),
    );
    let all = [bulb(), part(id(7), &[2]), id(6)].map(|it| scene.find(it));
    let command = DeleteCommand::new(&doc!(scene), &all, "Delete");
    let before = scene.text();
    scene.run(command).expect("deleted");
    let after = scene.text();
    for path in paths {
        for _ in 0..2 {
            std::fs::write(scene.folder.join(path), "(version").expect("written");
            let undone = scene.history.undo(&mut doc!(scene));
            assert!(undone.is_err());
            assert_eq!(scene.text(), after);
        }
        scene.prefab(path, &lamp(""));
        scene.undo();
        assert_eq!(scene.text(), before);
        std::fs::write(scene.folder.join(path), "(version").expect("written");
        let done = scene.history.redo(&mut doc!(scene));
        // The lamp goes, so its prefab is not needed.
        assert_eq!(done.is_ok(), path == LAMP);
        assert_eq!(scene.text() == after, path == LAMP);
        if path != LAMP {
            assert_eq!(scene.text(), before);
            scene.prefab(path, &lamp(""));
            scene.redo();
        }
        scene.prefab(path, &lamp(""));
        assert_eq!(scene.text(), after);
    }
}

#[test]
fn an_undo_names_only_what_came_back() {
    let mut scene = one_lamp("new_ids");
    scene.delete(bulb());
    scene.prefab(LAMP, &entity("lamp", 1, None, TRANSFORM));
    scene.update();
    let done = scene.history.undo(&mut doc!(scene)).expect("undone");
    assert!(done.expect("one").new.is_empty());
}

#[test]
fn what_is_selected_and_hidden_stays_so() {
    let mut scene = one_lamp("selected");
    scene.open(&(link("lamp", 9, None, LAMP, "") + &entity("other", 5, None, "")));
    let (first, other) = (scene.find(bulb()), scene.find(id(5)));
    let hide = OutlinerEdit::Flag(Flag::Hidden, bulb(), true);
    scene
        .run(OutlinerCommand::new(vec![hide], ""))
        .expect("hidden");
    scene.history.mark_saved();
    let is_hidden = |scene: &Scene, it| scene.world.get::<&EditorHidden>(it).is_ok();
    assert!(is_hidden(&scene, first));
    let mut selection = Selection::new();
    selection.add(first);
    selection.add(other);
    scene.prefab(LAMP, &lamp(&light(20.0)));
    let updated = update_instances(&mut doc!(scene), &mut selection);
    assert_eq!((updated.is_new, updated.error), (true, None));
    let new = scene.find(bulb());
    assert_ne!(new, first);
    assert_eq!(selection.all(), [new, other]);
    assert!(is_hidden(&scene, new));
    assert!(!scene.history.is_dirty());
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

/// Whether it was done.
fn random_edit(scene: &mut Scene, dice: &mut Dice, number: usize) -> bool {
    let mut all: Vec<(Uuid, Entity)> = Vec::new();
    for (entity, id) in scene.world.query::<&EntityGuid>().iter() {
        all.push((id.0, entity));
    }
    all.sort();
    if all.is_empty() {
        return false;
    }
    let [(one, entity), (_, other)] = [(); 2].map(|_| all[dice.roll(all.len())]);
    match dice.roll(13) {
        0 | 1 => {
            let position = Vec3::splat(number as f32 / 3.0).to_value();
            let field = [step("position"), step("scale")][dice.roll(2)].clone();
            scene
                .try_set(one, "Transform", &[field], Some(position))
                .is_ok()
        }
        2 => scene
            .run(ChangeCommand::rename(one, format!("n{number}")))
            .is_ok(),
        3 => {
            let light = PointLight {
                intensity: number as f32,
                ..PointLight::default()
            };
            scene
                .try_set(one, "PointLight", &[], Some(light.to_value()))
                .is_ok()
        }
        4 => {
            let value = (number as f32).to_value();
            scene
                .try_set(one, "PointLight", &[INTENSITY], Some(value))
                .is_ok()
        }
        5 => scene.try_set(one, "PointLight", &[], None).is_ok(),
        6 | 7 => {
            let modes = [
                DropMode::InsertAbove,
                DropMode::MakeChild,
                DropMode::InsertBelow,
            ];
            let place = doc!(scene).drop_place(entity, other, modes[dice.roll(3)]);
            place.is_some_and(|place| scene.run(MoveCommand::new(one, place)).is_ok())
        }
        8 if scene.count(entity) + 8 < all.len() => {
            let command = DeleteCommand::new(&doc!(scene), &[entity], "Delete");
            scene.run(command).is_ok()
        }
        9 => scene.run(UnlinkCommand::new(one)).is_ok(),
        10 => {
            let Ok(instance) = scene.world.get::<&Instance>(entity).map(|it| (*it).clone()) else {
                return false;
            };
            let list = instance.compare(&scene.registry, &scene.world, entity);
            if list.is_empty() {
                return false;
            }
            let target = Target::of(&list[dice.roll(list.len())]);
            scene.run(RevertCommand::new(one, vec![target])).is_ok()
        }
        11 => {
            let before = scene.picture();
            let is_made = scene.make(one, &format!("made{number}.prefab")).is_ok();
            assert_eq!(scene.picture(), before, "{number}");
            is_made
        }
        _ if all.len() < 80 => {
            scene.duplicate(one);
            true
        }
        _ => false,
    }
}

/// With links in it, at each step the file reads back as the same scene, and an undo of all
/// goes past any change of the prefabs.
#[test]
fn two_hundred_edits_undone_and_done_again_are_the_same_bytes() {
    for seed in 1..=6 {
        let mut scene = Scene::new(&format!("dice{seed}"));
        variants(&scene);
        let post = entity("post", 1, None, TRANSFORM)
            + &link("left", 3, Some(id(1)), "top.prefab", &bright(&[2], 21.0))
            + &link("right", 4, Some(id(1)), LAMP, "");
        scene.prefab(POST, &post);
        let first = link("post", 9, None, POST, "")
            + &link("top", 8, None, "top.prefab", "")
            + &entity("plain", 7, Some(part(id(9), &[4, 2])), TRANSFORM);
        let first = scene.open(&first);
        let mut dice = Dice(0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(seed));
        let mut texts = vec![first.clone()];
        for number in 0.. {
            if texts.len() > 200 {
                break;
            }
            assert!(number < 5000, "too few of them can be done");
            let done = random_edit(&mut scene, &mut dice, number);
            let text = scene.text();
            if !done {
                assert_eq!(texts.last(), Some(&text), "seed {seed}, {number}: refused");
            } else if texts.last() != Some(&text) {
                texts.push(text);
            }
        }
        for (step, text) in texts.iter().enumerate().rev().skip(1) {
            if step % 20 == 0 {
                scene.play_and_stop();
            }
            if step % 7 == 0 {
                scene.reopen();
            }
            scene.undo();
            assert_eq!(&scene.text(), text, "seed {seed}, undo to {step}");
        }
        assert!(!scene.history.is_dirty());
        let files = std::fs::read_dir(&scene.folder).expect("a folder");
        let made = |name: std::ffi::OsString| name.to_string_lossy().starts_with("made");
        let made = files.filter(|it| made(it.as_ref().expect("a file").file_name()));
        let made = made.count();
        assert!(made > 0, "seed {seed}: {made} prefabs made");
        for (step, text) in texts.iter().enumerate().skip(1) {
            if step % 9 == 0 {
                scene.reopen();
            }
            scene.redo();
            assert_eq!(&scene.text(), text, "seed {seed}, redo to {step}");
        }

        // While nothing of the prefabs is as it was.
        scene.prefab(LAMP, &entity("lamp", 1, None, TRANSFORM));
        scene.prefab(POST, &entity("post", 1, None, ""));
        scene.without_prefab("mid.prefab");
        scene.update();
        for step in (1..texts.len()).rev() {
            let undone = scene.history.undo(&mut doc!(scene));
            assert!(undone.is_ok(), "seed {seed}, undo to {step}: {undone:?}");
        }
        variants(&scene);
        scene.prefab(POST, &post);
        scene.update();
        assert_eq!(scene.text(), first, "seed {seed}");
    }
}

/// `at` of a part that nobody has makes no trouble.
#[test]
fn an_unused_override_stays_and_can_go() {
    let mut scene = Scene::new("unused");
    scene.prefab(LAMP, &lamp(&light(10.0)));
    let odd = format!("Remove(at: {}, path: []),", at(&[77]));
    let text = scene.open(&link("lamp", 9, None, LAMP, &(odd + &bright(&[2], 3.0))));
    assert_eq!((scene.overrides(id(9)).len(), scene.unused(id(9))), (2, 1));
    scene.shine(bulb(), 4.0);
    assert_eq!(scene.text(), text.replace("value: 3.0", "value: 4.0"));
    scene.revert(id(9), |it| it.at == [id(77)]);
    assert_eq!((scene.overrides(id(9)).len(), scene.unused(id(9))), (1, 0));
    scene.undo();
    scene.undo();
    assert_eq!(scene.text(), text);
    // Nobody looks for it, so a change of the prefab says it.
    scene.prefab(LAMP, &lamp(""));
    let said = scene.update_and_say().messages.join("\n");
    assert!(said.contains("2 of the changes of 'lamp'"), "{said}");
    let root = scene.find(id(9));
    let stray = scene.world.spawn((Name::new("stray"), EntityGuid(id(50))));
    set_parent(&mut scene.world, stray, root);
    assert_eq!(
        scene.overrides(id(9)).len(),
        2,
        "a child of the scene is no override"
    );
}

/// It is of a light that the prefab has no longer. A new light is as it is made, and an undo
/// after another edit brings the old change back.
#[test]
fn an_unused_override_does_not_change_what_is_added() {
    let mut scene = Scene::new("revived");
    scene.prefab(LAMP, &entity("lamp", 1, None, TRANSFORM));
    let before = scene.open(&link("lamp", 9, None, LAMP, &bright(&[], 3.0)));
    let light = |intensity: f32| {
        let light = PointLight {
            intensity,
            ..PointLight::default()
        };
        Some(light.to_value())
    };
    scene
        .try_set(id(9), "PointLight", &[], light(7.0))
        .expect("added");
    assert_eq!(scene.overrides(id(9)).len(), 1);
    scene.reopen();
    assert_eq!(scene.intensity(id(9)), 7.0);
    scene
        .try_set(
            id(9),
            "Transform",
            &[step("scale")],
            Some(Vec3::ONE.to_value()),
        )
        .expect("set");
    scene.shine(id(9), 8.0);
    scene.undo();
    scene.undo();
    assert_eq!(scene.text(), before);
    scene.redo();
    assert_eq!(scene.intensity(id(9)), 7.0);
}

/// A graph's value of a kind that this build does not know has no path of its own, so the
/// whole component is the override.
#[test]
fn a_value_of_an_unknown_kind_can_be_replaced_and_removed() {
    let mut scene = Scene::new("raw");
    let odd = r#"(type: "GraphRunner", graph: "g", values: {"it": (type: "Hue", degrees: 3), "n": (type: "Int", value: 1)}),"#;
    scene.prefab(
        LAMP,
        &entity("lamp", 1, None, &(TRANSFORM.to_string() + odd)),
    );
    let before = scene.open(&link("lamp", 9, None, LAMP, ""));
    let path = [step("values"), Step::Key("it".into())];
    for value in [Some(ObjectValue::Float { value: 2.0 }.to_value()), None] {
        let change = Change {
            id: id(9),
            part: Part::Component("GraphRunner".into()),
            path: path.to_vec(),
            value,
        };
        let command = ChangeCommand::new(vec![change], "Change").at_once();
        scene.run(command).expect("changed");
        let after = scene.text();
        assert!(!after.contains("Hue"), "{after}");
        scene.reopen();
        scene.play_and_stop();
        assert_eq!(scene.text(), after);
        scene.undo();
        assert_eq!(scene.text(), before);
        scene.redo();
        assert_eq!(scene.text(), after);
        scene.undo();
    }
}

/// Two bulbs, beside each other or one below the other.
fn two_bulbs(second_below: u128) -> String {
    lamp("") + &entity("second", 3, Some(id(second_below)), "")
}

#[test]
fn what_was_added_below_a_part_that_moved_comes_back_with_it() {
    let mut scene = Scene::new("moved_part");
    scene.prefab(LAMP, &two_bulbs(1));
    scene.open(&link("lamp", 9, None, LAMP, ""));
    scene.add("sign", 5, part(id(9), &[3]));
    scene.delete(bulb());
    assert_eq!(scene.tree(), "lamp(second(sign))");
    scene.undo();
    scene.prefab(LAMP, &two_bulbs(2));
    scene.update();
    let before = scene.text();
    assert_eq!(scene.tree(), "lamp(bulb(second(sign)))");
    // The sign was not below the bulb when that was deleted, and does not go with it.
    scene.redo();
    assert_eq!(scene.tree(), "lamp(sign)");
    scene.undo();
    assert_eq!(scene.tree(), "lamp(bulb(second(sign)))");
    assert_eq!(scene.text(), before);

    // The same when it is a Revert that is undone.
    scene.prefab(LAMP, &two_bulbs(1));
    scene.update();
    scene.delete(bulb());
    scene.revert(id(9), |it| it.part == links::Part::Entity);
    scene.prefab(LAMP, &two_bulbs(2));
    scene.update();
    scene.undo();
    assert_eq!(scene.tree(), "lamp(sign)");
    scene.undo();
    assert_eq!(scene.tree(), "lamp(bulb(second(sign)))");
    scene.redo();
    scene.redo();
    assert_eq!(scene.tree(), "lamp(bulb(second(sign)))");
    for tree in [
        "lamp(sign)",
        "lamp(bulb(second(sign)))",
        "lamp(bulb(second))",
    ] {
        scene.undo();
        assert_eq!(scene.tree(), tree);
    }
}

#[test]
fn a_revert_that_is_undone_takes_nothing_else_away() {
    let mut scene = one_lamp("mixed_revert");
    scene.add("sign", 5, id(9));
    let big = Vec3::splat(2.0).to_value();
    scene.set(id(9), "Transform", &[step("scale")], big);
    scene.delete(bulb());
    let before = scene.text();
    scene.revert(id(9), |_| true);
    assert_eq!(scene.tree(), "lamp(bulb sign)");
    scene.undo();
    assert_eq!(scene.tree(), "lamp(sign)");
    assert_eq!(scene.text(), before);
}

/// Parts of one instance that stands below a part of the other one, and something else.
#[test]
fn a_delete_of_several_goes_both_ways_whatever_the_prefab_is() {
    for order in [[0, 1, 2], [1, 0, 2], [2, 1, 0]] {
        let mut scene = Scene::new(&format!("several{order:?}"));
        scene.prefab(LAMP, &lamp(&light(10.0)));
        scene.prefab(POST, &two_bulbs(1));
        let second = part(id(9), &[3]);
        scene.open(
            &(link("post", 9, None, POST, "")
                + &link("lamp", 8, Some(second), LAMP, "")
                + &entity("extra", 7, None, "")),
        );
        let all = [bulb(), part(id(8), &[2]), id(7)];
        let all = order.map(|it| scene.find(all[it]));
        let command = DeleteCommand::new(&doc!(scene), &all, "Delete");
        let before = scene.text();
        scene.run(command).expect("deleted");
        let after = scene.text();
        assert_eq!(scene.tree(), "post(second(lamp))");
        scene.undo();
        assert_eq!(scene.text(), before);
        scene.prefab(POST, &two_bulbs(2));
        scene.update();
        assert_eq!(scene.tree(), "post(bulb(second(lamp(bulb)))) extra");
        for _ in 0..2 {
            scene.redo();
            assert_eq!(scene.tree(), "post(lamp)");
            assert_eq!(scene.text(), after);
            scene.undo();
            assert_eq!(scene.text(), before);
        }
    }
}

#[test]
fn a_part_that_comes_back_has_again_what_was_added_to_it() {
    let mut scene = Scene::new("back_home");
    scene.prefab(LAMP, &two_bulbs(1));
    scene.open(&link("lamp", 9, None, LAMP, ""));
    scene.add("sign", 5, part(id(9), &[3]));
    scene.delete(bulb());
    scene.prefab(LAMP, &two_bulbs(2));
    scene.update();
    assert_eq!(scene.tree(), "lamp(sign)");
    scene.undo();
    assert_eq!(scene.parent(id(5)), Some(part(id(9), &[3])));
    scene.reopen();
    assert_eq!(scene.parent(id(5)), Some(part(id(9), &[3])));
}

/// What was edited after an Unlink is there again after a redo, whatever the prefab is by
/// then.
#[test]
fn an_unlink_done_again_gives_what_it_gave() {
    for is_gone in [false, true] {
        let mut scene = one_lamp("unlink_again");
        scene.run(UnlinkCommand::new(id(9))).expect("unlinked");
        let plain = scene.text();
        scene.shine(bulb(), 5.0);
        let after = scene.text();
        scene.undo();
        scene.undo();
        match is_gone {
            true => scene.without_prefab(LAMP),
            false => scene.prefab(LAMP, &entity("lamp", 1, None, TRANSFORM)),
        }
        scene.update();
        scene.redo();
        assert_eq!(scene.text(), plain);
        scene.redo();
        assert_eq!(scene.text(), after);
    }
}

/// Only a file that somebody wrote by hand has that.
#[test]
fn an_object_with_the_id_of_a_part_is_left_alone() {
    let mut scene = Scene::new("same_id");
    scene.prefab(LAMP, &lamp(""));
    let gone = format!("Remove(at: {}, path: []),", at(&[2]));
    let own = link("lamp", 9, None, LAMP, &gone);
    let other = |id: Uuid| format!(r#"(name: "other", guid: Some("{id}"), components: []),"#);
    let text = scene.open(&(own + &other(bulb())));
    let targets: Vec<Target> = scene.overrides(id(9)).iter().map(Target::of).collect();
    let reverted = scene.run(RevertCommand::new(id(9), targets));
    assert!(reverted.is_err_and(|why| why.contains("same id")));
    assert_eq!((scene.tree(), scene.text()), ("lamp other".into(), text));

    // A prefab that gets such a part changes nothing.
    scene.prefab(LAMP, &entity("lamp", 1, None, TRANSFORM));
    let text = scene.open(&(link("lamp", 9, None, LAMP, "") + &other(bulb())));
    scene.prefab(LAMP, &lamp(""));
    let updated = scene.update_and_say();
    assert!(updated.error.is_some_and(|why| why.contains("same id")));
    assert_eq!((scene.tree(), scene.text()), ("lamp other".into(), text));

    // And holds up no other one.
    scene.prefab(POST, &lamp(&light(10.0)));
    scene.prefab(LAMP, &entity("lamp", 1, None, TRANSFORM));
    let own = link("lamp", 9, None, LAMP, "") + &link("post", 8, None, POST, "");
    scene.open(&(own + &other(bulb())));
    scene.prefab(LAMP, &lamp(""));
    scene.prefab(POST, &lamp(&light(20.0)));
    let updated = scene.update_and_say();
    assert!(updated.is_new && updated.error.is_some_and(|why| why.contains("same id")));
    assert_eq!(scene.intensity(part(id(8), &[2])), 20.0);
}

#[test]
fn a_copy_made_while_the_prefab_is_away_refers_to_its_own_parts() {
    let mut scene = one_lamp("copy_away");
    scene.shine(bulb(), 5.0);
    let switch = entity("switch", 5, Some(bulb()), &runner(bulb()));
    let text = scene.text();
    let end = text.rfind(']').expect("a list");
    let text = text[..end].to_string() + &switch + &text[end..];
    scene.open_text(&text);
    for is_known in [true, false] {
        scene.without_prefab(LAMP);
        match is_known {
            true => assert!(scene.update()),
            // Opened without it, only what is changed says which parts there are.
            false => scene.reopen(),
        }
        let copy = scene.duplicate(id(9));
        scene.prefab(LAMP, &lamp(&light(1.0)));
        scene.update();
        assert_eq!(
            scene.tree(),
            "lamp(bulb(switch)) lamp(bulb(switch))",
            "{is_known}"
        );
        let own = part(copy, &[2]);
        let entity = scene.find(own);
        let switch = scene.world.get::<&Children>(entity).expect("one").0[0];
        let switch = id_of(&scene.world, switch).expect("an id");
        assert_eq!(named(&mut scene, switch), Some(own));
        scene.undo();
    }
}

/// The prefab is there, and the one inside it is not.
#[test]
fn a_copy_refers_to_its_own_parts_while_the_prefab_inside_is_away() {
    let mut scene = one_lamp("copy_inner_away");
    scene.prefab(POST, &link("post", 1, None, LAMP, ""));
    let switch = entity("switch", 5, Some(bulb()), &runner(bulb()));
    scene.open(&(link("post", 9, None, POST, &bright(&[2], 5.0)) + &switch));
    scene.without_prefab(LAMP);
    scene.update();
    let copy = scene.duplicate(id(9));
    scene.prefab(LAMP, &lamp(&light(1.0)));
    scene.update();
    assert_eq!(scene.tree(), "post(bulb(switch)) post(bulb(switch))");
    let own = part(copy, &[2]);
    let entity = scene.find(own);
    let switch = scene.world.get::<&Children>(entity).expect("one").0[0];
    let switch = id_of(&scene.world, switch).expect("an id");
    assert_eq!(named(&mut scene, switch), Some(own));
}

/// The same for a copy of the instance inside.
#[test]
fn a_copy_of_an_instance_inside_refers_to_its_own_parts() {
    let mut scene = one_lamp("copy_inner");
    let inner = link("left", 3, Some(id(1)), LAMP, &bright(&[2], 20.0));
    scene.prefab(POST, &(entity("post", 1, None, TRANSFORM) + &inner));
    let (left, old) = (part(id(9), &[3]), part(id(9), &[3, 2]));
    let switch = entity("switch", 5, Some(left), &runner(old));
    scene.open(&(link("post", 9, None, POST, "") + &switch));
    scene.without_prefab(LAMP);
    scene.update();
    let copy = scene.duplicate(left);
    scene.prefab(LAMP, &lamp(&light(10.0)));
    scene.update();
    let copy_there = scene.find(copy);
    let children = scene.world.get::<&Children>(copy_there).expect("some");
    let switch = children.0.last().and_then(|it| id_of(&scene.world, *it));
    drop(children);
    let switch = switch.expect("an id");
    assert_eq!(named(&mut scene, switch), Some(part(copy, &[2])));
}

#[test]
fn a_whole_transform_after_another_change_sets_all_of_it() {
    let mut scene = one_lamp("whole_after");
    let before = scene.text();
    let change = |path: &[Step], value: Value| Change {
        id: id(9),
        part: Part::Component("Transform".into()),
        path: path.to_vec(),
        value: Some(value),
    };
    let new = Transform::new(Vec3::ZERO).with_scale(Vec3::splat(2.0));
    let changes = vec![
        change(&[step("position")], Vec3::X.to_value()),
        change(&[], new.to_value()),
    ];
    scene
        .run(ChangeCommand::new(changes, "Change"))
        .expect("changed");
    let root = scene.find(id(9));
    let now = *scene.world.get::<&Transform>(root).expect("a place");
    assert_eq!((now.position, now.scale), (new.position, new.scale));
    scene.undo();
    assert_eq!(scene.text(), before);
}

/// Whoever draws it has to see that it is somewhere else.
#[test]
fn a_part_without_its_transform_is_where_its_parent_is() {
    use rust_engine::engine::ecs::hierarchy::TransformCache;
    let mut scene = one_lamp("no_place");
    let new = Transform::new(Vec3::X).to_value();
    scene.set(bulb(), "Transform", &[], new);
    let entity = scene.find(bulb());
    let mut cache = TransformCache::new();
    cache.propagate(&mut scene.world);
    let there = cache.get_world(entity);
    scene.undo();
    cache.propagate(&mut scene.world);
    assert_ne!(cache.get_world(entity), there);
}

#[test]
fn a_whole_transform_of_an_instance_is_a_place_and_a_scale() {
    let mut scene = one_lamp("whole");
    let before = scene.text();
    let new = Transform::new(Vec3::X).with_scale(Vec3::splat(3.0));
    scene.set(id(9), "Transform", &[], new.to_value());
    assert_eq!(scene.overrides(id(9)).len(), 1);
    let after = scene.text();
    scene.undo();
    assert_eq!(scene.text(), before);
    scene.redo();
    assert_eq!(scene.text(), after);
    scene.undo();

    scene.without_prefab(LAMP);
    scene.update();
    let refused = scene.try_set(id(9), "Transform", &[], Some(new.to_value()));
    assert!(refused.is_err());
    assert_eq!(scene.text(), before);
    let moved = Transform::new(Vec3::X).to_value();
    scene.set(id(9), "Transform", &[], moved);
    scene.undo();
    assert_eq!(scene.text(), before);
}

#[test]
fn what_is_added_keeps_its_order_when_the_prefab_gets_a_child() {
    let mut scene = one_lamp("order_added");
    scene.add("s", 5, id(9));
    scene.add("t", 6, id(9));
    scene.add("u", 7, id(9));
    let before = scene.text();
    scene.delete(id(6));
    scene.prefab(LAMP, &two_bulbs(1));
    scene.update();
    scene.undo();
    assert_eq!(scene.tree(), "lamp(bulb second s t u)");
    assert_eq!(scene.text(), before);
}

#[derive(Debug, Default, schema::Schema)]
#[schema(fits = is_even)]
struct Even {
    number: i32,
}

fn is_even(even: &Even) -> bool {
    even.number % 2 == 0
}

#[test]
fn a_component_is_done_again_over_one_that_cannot_be_read() {
    let mut scene = one_lamp("over_refused");
    scene.registry.add::<Even>();
    let two = Even { number: 2 }.to_value();
    scene.set(bulb(), "Even", &[], two);
    let after = scene.text();
    scene.prefab(LAMP, &lamp(r#"(type: "Even", number: 3),"#));
    scene.update();
    for _ in 0..2 {
        scene.undo();
        scene.redo();
        assert_eq!(scene.text(), after);
        let bulb = scene.find(bulb());
        assert_eq!(scene.world.get::<&Even>(bulb).expect("one").number, 2);
    }
}

/// A value that the type refuses is kept as its file has it, and can go all the same.
#[test]
fn a_part_can_lose_a_component_that_cannot_be_read() {
    let mut scene = Scene::new("refused");
    scene.registry.add::<Even>();
    scene.prefab(LAMP, &lamp(r#"(type: "Even", number: 3),"#));
    let before = scene.open(&link("lamp", 9, None, LAMP, ""));
    let entities = [scene.find(bulb())];
    let targets = rust_engine::engine::editor::Targets {
        scene: rust_engine::engine::ecs::SceneView::new(&scene.world),
        registry: &scene.registry,
        entities: &entities,
    };
    let remove = targets.remove("Even").expect("one object");
    scene.run(remove).expect("removed");
    let after = scene.text();
    assert_eq!(scene.overrides(id(9)).len(), 1);
    for _ in 0..2 {
        scene.undo();
        assert_eq!(scene.text(), before);
        scene.redo();
        assert_eq!(scene.text(), after);
    }
}

#[test]
fn a_drag_that_comes_back_leaves_the_list_as_it_was() {
    let mut scene = Scene::new("drag_back");
    scene.prefab(LAMP, &lamp(&light(10.0)));
    let two = bright(&[2], 3.0)
        + &format!(
            r#"Set(at: {}, path: [Component("PointLight"), Field("radius")], value: 7.0),"#,
            at(&[2])
        );
    let text = scene.open(&link("lamp", 9, None, LAMP, &two));
    let step = |intensity: f32| {
        let change = Change {
            id: bulb(),
            part: Part::Component("PointLight".into()),
            path: vec![INTENSITY],
            value: Some(Value::F32(intensity)),
        };
        ChangeCommand::new(vec![change], "Change")
    };
    for intensity in [10.0, 3.0] {
        let done = scene.history.edit(step(intensity), &mut doc!(scene));
        done.expect("edited");
    }
    assert_eq!(scene.text(), text);
}

/// The base of a variant is away: what is done to the variant's instance meanwhile stays.
#[test]
fn an_edit_is_kept_while_the_base_of_a_variant_is_away() {
    let mut scene = one_lamp("variant_away");
    scene.prefab(POST, &link("post", 1, None, LAMP, &bright(&[2], 3.0)));
    scene.open(&link("post", 9, None, POST, ""));
    assert_eq!(scene.tree(), "post(bulb)");
    scene.without_prefab(LAMP);
    scene.update();
    let shine = PointLight {
        intensity: 8.0,
        ..PointLight::default()
    };
    scene.set(id(9), "PointLight", &[], shine.to_value());
    let after = scene.text();
    scene.reopen();
    scene.prefab(LAMP, &lamp(&light(1.0)));
    scene.update();
    assert_eq!(scene.text(), after);
    assert_eq!(
        (scene.intensity(id(9)), scene.intensity(bulb())),
        (8.0, 3.0)
    );
}

/// All that a variant with an instance inside has, level by level.
#[test]
fn an_unlink_changes_nothing_that_is_there() {
    let mut scene = a_post("unlink_all");
    scene.prefab(
        "top.prefab",
        &link("top", 1, None, POST, &bright(&[4, 2], 30.0)),
    );
    scene.open(
        &(link("top", 9, None, "top.prefab", &bright(&[3, 2], 40.0))
            + &entity(
                "sign",
                20,
                Some(part(id(9), &[4, 2])),
                &runner(part(id(9), &[3, 2])),
            )),
    );
    let all = |scene: &Scene| {
        let mut all: Vec<_> = scene
            .world
            .query::<&EntityGuid>()
            .iter()
            .map(|(entity, id)| {
                let parent = scene.world.get::<&Parent>(entity).ok();
                let parent = parent.and_then(|it| id_of(&scene.world, it.0));
                let name = scene.world.get::<&Name>(entity).expect("named").0.clone();
                (
                    id.0,
                    name,
                    parent,
                    scene.registry.read(&scene.world, entity),
                )
            })
            .collect();
        all.sort_by_key(|it| it.0);
        format!("{all:?}")
    };
    let before = all(&scene);
    let mut open = vec![id(9)];
    let mut count = 0;
    while let Some(root) = open.pop() {
        scene.run(UnlinkCommand::new(root)).expect("unlinked");
        assert_eq!(all(&scene), before);
        scene.reopen();
        assert_eq!(all(&scene), before);
        count += 1;
        let world = &scene.world;
        open = world
            .query::<&Instance>()
            .iter()
            .filter_map(|(it, _)| id_of(world, it))
            .collect();
    }
    assert_eq!(count, 4, "the top, the post and two lamps");
}

/// What the outliner knows of an entity in the instance `around`.
fn role(scene: &mut Scene, id: Uuid, around: Option<Uuid>) -> Role {
    let around = around.map(|id| scene.find(id));
    let entity = scene.find(id);
    Role::of(&scene.world, entity, around)
}

#[test]
fn a_row_says_what_is_different_about_an_instance() {
    let mut scene = Scene::new("roles");
    scene.prefab(LAMP, &lamp(&light(10.0)));
    let post = entity("post", 1, None, TRANSFORM) + &link("lamp", 3, Some(id(1)), LAMP, "");
    scene.prefab(POST, &post);
    scene.open(&(link("post", 9, None, POST, "") + &entity("box", 8, None, TRANSFORM)));
    let (root, inner, bulb) = (id(9), part(id(9), &[3]), part(id(9), &[3, 2]));
    scene.add("sign", 5, bulb);
    let tips = |scene: &mut Scene| {
        [root, inner, bulb, id(5)].map(|it| {
            let around = (it != root).then_some(root);
            role(scene, it, around).tip().unwrap_or_default()
        })
    };
    assert_eq!(role(&mut scene, id(8), None), Role::default());
    assert_eq!(role(&mut scene, root, None).prefab.as_deref(), Some(POST));
    let lamp_in_it = role(&mut scene, inner, Some(root));
    assert_eq!(lamp_in_it.prefab.as_deref(), Some(LAMP));
    assert!(lamp_in_it.is_part);
    let part_of_it = role(&mut scene, bulb, Some(root));
    assert!(part_of_it.is_part && part_of_it.prefab.is_none());
    let added = "Added in this scene, not in post.prefab";
    assert_eq!(tips(&mut scene), ["", "", "", added]);

    // Where it is and what it is called is its own, and no change.
    let up = Vec3::Y.to_value();
    scene.set(root, "Transform", &[step("position")], up.clone());
    assert_eq!(tips(&mut scene), ["", "", "", added]);
    scene.shine(bulb, 20.0);
    let one = ["1 change from post.prefab", "1 change from lamp.prefab"];
    assert_eq!(tips(&mut scene), [one[0], one[1], "", added]);
    scene.set(root, "Transform", &[step("scale")], up);
    let two = "2 changes from post.prefab";
    assert_eq!(tips(&mut scene), [two, one[1], "", added]);
    scene.undo();
    scene.undo();
    assert_eq!(tips(&mut scene), ["", "", "", added]);

    // Without the file of the inner one, and then of the outer one.
    scene.shine(bulb, 20.0);
    scene.without_prefab(LAMP);
    scene.update();
    let lost = "lamp.prefab is missing";
    assert_eq!(role(&mut scene, root, None).tip().as_deref(), Some(one[0]));
    assert_eq!(
        role(&mut scene, inner, Some(root)).tip().as_deref(),
        Some(lost)
    );
    scene.without_prefab(POST);
    scene.update();
    let lost = "post.prefab is missing. The Inspector can take another one.";
    assert_eq!(role(&mut scene, root, None).tip().as_deref(), Some(lost));
    let text = prefabs::scene(&link("post", 9, None, POST, ""));
    std::fs::write(scene.folder.join(POST), "(half").expect("written");
    scene.open_text(&text);
    let broken = "post.prefab cannot be used. The console says why.";
    assert_eq!(role(&mut scene, root, None).tip().as_deref(), Some(broken));
}

#[test]
fn a_variant_whose_prefab_is_missing_says_so() {
    let mut scene = Scene::new("variant_role");
    scene.prefab(POST, &link("post", 1, None, LAMP, ""));
    scene.open(&link("post", 9, None, POST, ""));
    let role = role(&mut scene, id(9), None);
    assert_eq!(role.tip().as_deref(), Some("lamp.prefab is missing"));
    // So that the variant itself can still be opened.
    assert_eq!(role.trouble.expect("some").path(), LAMP);
}

#[test]
fn clicks_in_the_picture_go_into_an_instance_level_by_level() {
    let mut scene = Scene::new("clicks");
    let two = lamp(&light(10.0)) + &entity("foot", 4, Some(id(1)), "");
    scene.prefab(LAMP, &two);
    let post = entity("post", 1, None, TRANSFORM) + &link("lamp", 3, Some(id(1)), LAMP, "");
    scene.prefab(POST, &post);
    let all = entity("group", 7, None, TRANSFORM)
        + &link("post", 9, Some(id(7)), POST, "")
        + &link("post", 10, None, POST, "")
        + &entity("box", 8, None, TRANSFORM);
    scene.open(&all);
    let (root, inner) = (id(9), part(id(9), &[3]));
    let (bulb, foot) = (part(id(9), &[3, 2]), part(id(9), &[3, 4]));
    // It counts like the parts, though it is none.
    scene.add("sign", 5, bulb);
    let mut selection = Selection::new();
    let mut click = |scene: &mut Scene, hit: Uuid, toggle: bool| {
        let hit = scene.find(hit);
        let entity = clicked(&scene.world, hit, &selection, toggle);
        match toggle {
            true => selection.toggle(entity),
            false => selection.select(entity),
        }
        let all = selection.all().iter();
        all.map(|it| id_of(&scene.world, *it).expect("an id"))
            .collect::<Vec<_>>()
    };
    let scene = &mut scene;
    assert_eq!(click(scene, id(8), false), [id(8)], "a plain one at once");
    for level in [root, inner, bulb, bulb] {
        assert_eq!(click(scene, bulb, false), [level]);
    }
    assert_eq!(click(scene, foot, false), [foot], "on the same level");
    assert_eq!(click(scene, id(5), false), [id(5)]);
    let other = part(id(10), &[3, 2]);
    for level in [id(10), part(id(10), &[3])] {
        assert_eq!(click(scene, other, false), [level]);
    }

    // With Ctrl, the whole one comes, and goes again.
    assert_eq!(click(scene, id(8), false), [id(8)]);
    assert_eq!(click(scene, bulb, true), [id(8), root]);
    assert_eq!(click(scene, foot, true), [id(8)]);
}

#[test]
fn an_instance_of_another_prefab_keeps_what_fits_it() {
    let mut scene = one_lamp("relink");
    let other = entity("post", 1, None, TRANSFORM)
        + &entity("light", 2, Some(id(1)), &light(50.0))
        + &entity("foot", 3, Some(id(1)), "");
    scene.prefab(POST, &other);
    scene.prefab("bare.prefab", &entity("bare", 1, None, TRANSFORM));
    scene.add("sign", 5, bulb());
    let radius = |scene: &mut Scene| {
        let light = scene.find(bulb());
        let light = scene.world.get::<&PointLight>(light).expect("a light");
        light.radius
    };
    scene.set(bulb(), "PointLight", &[RADIUS], 4.0_f32.to_value());
    let before = scene.text();
    let done = scene.run(RelinkCommand::new(id(9), POST)).expect("done");
    assert_eq!(done.new, [id(9)]);
    assert_eq!(scene.tree(), "lamp(light(sign) foot)");
    assert_eq!((scene.intensity(bulb()), radius(&mut scene)), (50.0, 4.0));
    assert_eq!(scene.overrides(id(9)).len(), 1);
    let after = scene.text();
    let named = before.replace("\"bulb\"", "\"light\"");
    assert_eq!(after, named.replace(LAMP, POST));
    scene.reopen();

    // One without the part: the change waits, and what was added there stays.
    let done = scene.run(RelinkCommand::new(id(9), "bare.prefab"));
    done.expect("done");
    assert_eq!(scene.tree(), "lamp(sign)");
    assert_eq!(scene.unused(id(9)), 1);
    scene.undo();
    assert_eq!(scene.text(), after);
    scene.undo();
    assert_eq!(scene.text(), before);
    assert_eq!(scene.tree(), "lamp(bulb(sign))");
    scene.redo();
    assert_eq!(scene.text(), after);

    // What is inside a prefab is linked in that, and a scene has no place for another link.
    let nested = entity("top", 21, None, TRANSFORM);
    let nested = nested + &link("inside", 23, Some(id(21)), POST, "");
    scene.prefab("nested.prefab", &nested);
    scene
        .run(RelinkCommand::new(id(9), "nested.prefab"))
        .expect("done");
    let text = scene.text();
    let inside = scene.run(RelinkCommand::new(part(id(9), &[23]), LAMP));
    assert!(inside.is_err());
    assert_eq!(scene.text(), text);
    scene.undo();

    // It finds a lost one again, and refuses one that is half written.
    scene.without_prefab(POST);
    scene.update();
    scene.run(RelinkCommand::new(id(9), LAMP)).expect("found");
    assert_eq!(scene.text(), before);
    std::fs::write(scene.folder.join(POST), "(half").expect("written");
    assert!(scene.run(RelinkCommand::new(id(9), POST)).is_err());
    assert!(scene.run(RelinkCommand::new(id(5), LAMP)).is_err());
    assert_eq!(scene.text(), before);
}

/// A change that the prefab inside has no place for goes on in the link to it, if that is
/// still there.
#[test]
fn an_unlink_names_the_changes_that_nothing_keeps() {
    for is_deleted in [false, true] {
        let mut scene = a_post(&format!("lost_{is_deleted}"));
        scene.shine(part(id(9), &[3, 2]), 33.0);
        scene.prefab(LAMP, &lamp(""));
        scene.update();
        if is_deleted {
            scene.delete(part(id(9), &[3]));
        }
        assert_eq!(scene.unused(id(9)), 1);
        let root = scene.find(id(9));
        let lost = lost_when_unlinked(&scene.registry, SceneView::new(&scene.world), root);
        assert_eq!(lost.len(), usize::from(is_deleted), "{lost:?}");
        scene.run(UnlinkCommand::new(id(9))).expect("unlinked");
        assert_eq!(scene.text().contains("33.0"), !is_deleted);
    }
}

/// Those of the project, in the tab of a prefab: nothing is lost and nothing is new.
#[test]
fn a_prefab_that_is_opened_and_saved_is_the_same_file() {
    let content = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../content/prefabs");
    let mut scene = Scene::new("same_file");
    let folder = scene.folder.join("prefabs");
    std::fs::create_dir_all(&folder).expect("a folder");
    let mut paths = Vec::new();
    for file in std::fs::read_dir(content).expect("prefabs") {
        let file = file.expect("a file");
        std::fs::copy(file.path(), folder.join(file.file_name())).expect("copied");
        paths.push(format!("prefabs/{}", file.file_name().to_string_lossy()));
    }
    assert!(paths.len() >= 3, "{paths:?}");
    for path in paths {
        let before = scene.files.read_bytes(&path).expect("there");
        let before = String::from_utf8_lossy(&before).replace("\r\n", "\n");
        scene.open_prefab(&path).expect("opens");
        assert_eq!(scene.save_prefab().expect("saved"), before, "{path}");
    }
}

/// Each level of a file has a field that nobody knows.
#[test]
fn what_nobody_knows_stays_beside_an_instance_and_in_a_prefab() {
    let mut scene = Scene::new("unknown_fields");
    scene.prefab(LAMP, &lamp(&light(10.0)));
    let change = bright(&[2], 40.0);
    let change = change.strip_suffix("),").expect("one change");
    let change = format!("{change}, because: Dark(1 /* so */)),");
    let text = format!(
        r#"{} (name: "lamp", guid: Some("{}"), prefab: "{LAMP}", tint: (1, 2),
            parent: (parent_name: "top", parent_guid: Some("{}"), bone: "hand"),
            overrides: [{change}]),"#,
        entity("top", 1, None, ""),
        id(9),
        id(1),
    );
    let first = scene.open(&text);
    let kept = [
        "because: Dark(1 /* so */)",
        "tint: (1, 2)",
        "bone: \"hand\"",
    ];
    let has_all = |text: &str| kept.iter().all(|it| text.matches(it).count() == 1);
    assert!(has_all(&first), "{first}");
    scene.reopen();
    scene.play_and_stop();
    assert_eq!(scene.text(), first);

    // Another value of the change that has one, and an edit beside it.
    let bulb = part(id(9), &[2]);
    scene.shine(bulb, 50.0);
    let text = scene.text();
    assert!(has_all(&text) && text != first, "{text}");
    scene.undo();
    scene.delete(id(9));
    assert!(!scene.text().contains("tint"));
    scene.undo();
    assert_eq!(scene.text(), first);
    scene.prefab(LAMP, &lamp(&light(20.0)));
    assert!(scene.update());
    assert_eq!(scene.text(), first);

    let file = scene.files.read_bytes(LAMP).expect("there");
    let file = String::from_utf8(file).expect("a text");
    let file = file.replacen("entities:", "season: Winter,\n entities:", 1);
    let file = file.replacen("components:", "layer: 7, components:", 1);
    std::fs::write(scene.folder.join(LAMP), file).expect("written");
    scene.open_prefab(LAMP).expect("opens");
    let saved = scene.save_prefab().expect("saved");
    assert!(
        saved.contains("season: Winter,") && saved.contains("layer: 7,"),
        "{saved}"
    );
    scene.open_prefab(LAMP).expect("opens");
    assert_eq!(scene.save_prefab().expect("saved"), saved);
}

/// What nobody knows of the place of an object below another stays with the place.
#[test]
fn what_nobody_knows_of_a_parent_stays_with_the_new_instance() {
    let mut scene = Scene::new("unknown_parent");
    let hat = entity("hat", 2, Some(id(1)), TRANSFORM);
    let hat = hat.replacen("parent_name:", "bone: Left(\"hand\"), parent_name:", 1);
    let before = scene.open(&(entity("top", 1, None, TRANSFORM) + &hat));
    assert!(before.contains("bone: Left(\"hand\")"), "{before}");
    scene.make(id(2), "hat.prefab").expect("made");
    let after = scene.text();
    assert!(after.contains("prefab: \"hat.prefab\""), "{after}");
    assert!(after.contains("bone: Left(\"hand\")"), "{after}");
    let file = scene.files.read_bytes("hat.prefab").expect("there");
    assert!(!String::from_utf8_lossy(&file).contains("bone"));
    scene.undo();
    assert_eq!(scene.text(), before);
    scene.redo();
    assert_eq!(scene.text(), after);
    scene.reopen();
    assert_eq!(scene.text(), after);
}

#[test]
fn a_prefab_in_its_own_tab_has_one_root() {
    let mut scene = Scene::new("one_root");
    scene.prefab(LAMP, &lamp(&light(10.0)));
    scene.open_prefab(LAMP).expect("opens");
    let before = scene.text();
    assert_eq!(scene.tree(), "lamp(bulb)");
    let root = scene.find(id(1));
    let bulb = scene.find(id(2));

    // What is added without a place is below the root, and so is a copy of the root that
    // somebody pastes.
    let new = vec![EntityData::new("new").with_id(id(7))];
    let end = doc!(scene).end_of(None);
    scene
        .run(SpawnCommand::of_new("Add", new, end))
        .expect("added");
    assert_eq!(scene.tree(), "lamp(bulb new)");
    let copy = serialize_subtree(&scene.registry, &scene.world, root);
    let copy = std::slice::from_ref(&copy);
    let doc = doc!(scene);
    let beside = SpawnCommand::new(&doc, "Duplicate", copy, vec![doc.after(root)]);
    let below = SpawnCommand::new(&doc, "Paste", copy, vec![doc.end_of(None)]);
    let beside = scene.run(beside).expect_err("two roots");
    assert!(beside.contains("root entity"), "{beside}");
    scene.run(below).expect("pasted");
    assert_eq!(scene.tree(), "lamp(bulb new lamp(bulb new))");
    scene.undo();
    scene.undo();
    assert_eq!(scene.text(), before);

    // Neither a second root nor none.
    let place = doc!(scene).drop_place(bulb, root, DropMode::InsertBelow);
    let moved = MoveCommand::new(id(2), place.expect("another place"));
    let moved = scene.run(moved);
    assert!(moved.expect_err("two roots").contains("root entity"));
    let delete = DeleteCommand::new(&doc!(scene), &[root], "Delete");
    let deleted = scene.run(delete);
    assert!(deleted.expect_err("no root").contains("root entity"));
    assert_eq!(scene.text(), before);
    scene.delete(id(2));
    assert_eq!(scene.tree(), "lamp");
    scene.undo();
    assert_eq!(scene.text(), before);
}

/// The light to see it by is nothing that the user has.
#[test]
fn the_light_around_a_prefab_is_in_no_list() {
    use rust_engine::engine::ecs::components::DirectionalLight;
    use rust_engine::engine::ecs::{lights, sky, Sky};
    let mut scene = Scene::new("stand_in");
    scene.prefab(LAMP, &lamp(&light(10.0)));
    scene.open_prefab(LAMP).expect("opens");
    let mut all = Selection::new();
    all.select_all(&scene.world);
    assert_eq!(all.all().len(), 2);
    assert!(lights::sun(&scene.world).is_some());
    assert_eq!(sky::sky(&scene.world).expect("one").hour, 9.5);
    assert!(!sky::has_own_sky(&scene.world));
    let file = scene.save_prefab().expect("saved");
    assert!(!file.contains("Sky") && !file.contains("DirectionalLight"));

    // A sun of its own keeps its direction, which a sky would change.
    let bulb = scene.find(id(2));
    let own = DirectionalLight::default();
    scene.world.insert_one(bulb, own).expect("there");
    assert!(sky::sky(&scene.world).is_none());
    scene.delete(id(2));
    assert!(sky::sky(&scene.world).is_some());
    scene.undo();

    // One of its own counts before the one around it.
    let own = Sky {
        hour: 20.0,
        ..Default::default()
    };
    let sun = DirectionalLight {
        intensity: 77.0,
        ..Default::default()
    };
    let bulb = scene.find(id(2));
    scene.world.insert(bulb, (own, sun)).expect("there");
    assert_eq!(sky::sky(&scene.world).expect("two").hour, 20.0);
    assert!(sky::has_own_sky(&scene.world));
    assert_eq!(lights::sun(&scene.world).expect("two").intensity, 77.0);
}

#[test]
fn a_prefab_with_two_roots_is_not_opened_and_a_lost_part_is_kept() {
    let mut scene = Scene::new("two_roots");
    let two = entity("a", 1, None, TRANSFORM) + &entity("b", 2, None, TRANSFORM);
    scene.prefab(LAMP, &two);
    let error = scene.open_prefab(LAMP).expect_err("two roots");
    assert!(error.contains("'b'"), "{error}");
    let lost = entity("a", 1, None, TRANSFORM) + &entity("b", 2, Some(id(5)), TRANSFORM);
    scene.prefab(LAMP, &lost);
    scene.open_prefab(LAMP).expect("opens");
    assert_eq!(scene.tree(), "a(b)");
    let file = scene.save_prefab().expect("saved");
    assert!(file.contains(&id(5).to_string()), "{file}");

    // A copy of all of it is one tree, too, so that an undo takes all of it.
    let root = scene.find(id(1));
    let copy = serialize_subtree(&scene.registry, &scene.world, root);
    let doc = doc!(scene);
    let paste = SpawnCommand::new(&doc, "Paste", &[copy], vec![doc.end_of(None)]);
    scene.run(paste).expect("pasted");
    assert_eq!(scene.tree(), "a(b a(b))");
    scene.save_prefab().expect("one root");
    scene.undo();
    assert_eq!(scene.save_prefab().expect("saved"), file);
    scene.redo();
    assert_eq!(scene.tree(), "a(b a(b))");
}

/// The file of a prefab that is open can change behind its tab.
#[test]
fn a_prefab_is_not_saved_over_a_file_that_nobody_can_read() {
    let mut scene = Scene::new("save_over");
    scene.prefab(LAMP, &lamp(&light(10.0)));
    let file = std::fs::read_to_string(scene.folder.join(LAMP)).expect("there");
    let told = file.replacen("description: \"\"", "description: \"Shines\"", 1);
    std::fs::write(scene.folder.join(LAMP), &told).expect("written");
    scene.open_prefab(LAMP).expect("opens");
    let same = scene.save_prefab().expect("saved");
    assert_eq!(same.contains("Shines"), told.contains("Shines"));

    let two = entity("a", 1, None, TRANSFORM) + &entity("b", 2, None, TRANSFORM);
    let two_roots = prefab(LAMP, &two);
    for broken in [
        "(half".to_string(),
        told.replacen("version: 2", "version: 99", 1),
        two_roots,
    ] {
        assert_ne!(broken, told);
        std::fs::write(scene.folder.join(LAMP), &broken).expect("written");
        let error = scene.save_prefab().expect_err("not over this");
        assert!(error.contains("cannot be read"), "{error}");
        let after = std::fs::read_to_string(scene.folder.join(LAMP)).expect("there");
        assert_eq!(after, broken);
    }
    // One that is gone is there again.
    scene.without_prefab(LAMP);
    let again = scene.save_prefab().expect("saved");
    assert!(again.contains("name: \"lamp\""), "{again}");
}

/// A link in the file system gives one prefab two names.
#[cfg(unix)]
#[test]
fn a_prefab_is_not_saved_with_itself_inside_by_another_name() {
    let mut scene = Scene::new("two_names");
    scene.prefab(LAMP, &lamp(&light(10.0)));
    let other = scene.folder.join("other.prefab");
    std::os::unix::fs::symlink(scene.folder.join(LAMP), other).expect("a link");
    scene.open_prefab(LAMP).expect("opens");
    let before = scene.save_prefab().expect("saved");
    let mut link = EntityData::new("new").with_id(id(77));
    link.link = Some(links::Link {
        prefab: "other.prefab".into(),
        ..Default::default()
    });
    let end = doc!(scene).end_of(None);
    let add = SpawnCommand::of_new("Add", vec![link], end);
    scene
        .run(add)
        .expect("nothing says yet that it is the same");
    let error = scene.save_prefab().expect_err("a circle");
    assert!(error.contains("contains"), "{error}");
    let after = std::fs::read_to_string(scene.folder.join(LAMP)).expect("there");
    assert_eq!(after, before);
}

/// A scene can name a prefab with the separators of Windows.
#[test]
fn a_prefab_is_saved_where_it_was_read() {
    let mut scene = Scene::new("separators");
    std::fs::create_dir_all(scene.folder.join("deep")).expect("a folder");
    scene.prefab("deep/lamp.prefab", &lamp(&light(10.0)));
    scene.open_prefab("deep\\lamp.prefab").expect("opens");
    let bulb = scene.find(id(2));
    scene.world.get::<&mut Name>(bulb).expect("a name").0 = "other".into();
    scene.save_prefab().expect("saved");
    let file = std::fs::read_to_string(scene.folder.join("deep/lamp.prefab")).expect("there");
    assert!(file.contains("other"), "{file}");
}

/// With values that name something inside, outside, and from outside.
#[test]
fn a_prefab_is_made_of_an_object_and_an_instance_is_in_its_place() {
    let mut scene = Scene::new("make");
    scene.prefab(
        POST,
        &(entity("post", 1, None, TRANSFORM) + &entity("top", 2, Some(id(1)), &runner(id(1)))),
    );
    let place = TRANSFORM.replacen("(0.0, 0.0, 0.0)", "(5.0, 6.0, 7.0)", 1);
    let all = entity("before", 20, None, "")
        + &entity("barrel", 10, None, &(place + &runner(id(11))))
        + &entity("lid", 11, Some(id(10)), &runner(id(30)))
        + &link("post", 12, Some(id(10)), POST, "")
        + &entity("ring", 13, Some(part(id(12), &[2])), &light(4.0))
        + &entity("after", 30, None, &runner(part(id(12), &[2])))
        + &entity("last", 31, None, &runner(id(11)));
    let before = scene.open(&all);
    let picture = scene.picture();
    scene.make(id(10), "barrel.prefab").expect("made");

    let after = scene.text();
    let links = r#"prefab: "barrel.prefab""#;
    assert_eq!(
        (
            after.matches(links).count(),
            after.matches("name: ").count()
        ),
        (1, 5),
        "{after}"
    );
    assert_eq!(scene.picture(), picture);
    let file = scene.files.read_bytes("barrel.prefab").expect("written");
    let file = String::from_utf8_lossy(&file).into_owned();
    assert!(!file.contains(&id(30).to_string()), "{file}");
    assert!(!file.contains("5.0, 6.0"), "{file}");
    let [lid, top] = [&[11][..], &[12, 2]].map(|at| part(id(10), at));
    let check = |scene: &mut Scene| {
        let names = [(id(10), lid), (lid, id(30)), (top, part(id(10), &[12]))];
        for (one, other) in names.into_iter().chain([(id(30), top), (id(31), lid)]) {
            assert_eq!(named(scene, one), Some(other));
        }
        let overrides = scene.overrides(id(10));
        assert_eq!(overrides.len(), 1, "{overrides:?}");
    };
    check(&mut scene);
    scene.reopen();
    check(&mut scene);

    scene.undo();
    assert_eq!(scene.text(), before);
    scene.redo();
    assert_eq!(scene.text(), after);
    check(&mut scene);
    // Another one of it names what it has inside, and nobody outside.
    let new = link("barrel", 40, None, "barrel.prefab", "");
    scene.open(&(new + &entity("after", 30, None, "")));
    assert_eq!(named(&mut scene, id(40)), Some(part(id(40), &[11])));
    assert_eq!(named(&mut scene, part(id(40), &[11])), None);
}

/// Made of an instance it is a variant: what is changed about that is in it.
#[test]
fn a_prefab_of_an_instance_is_a_variant() {
    let mut scene = Scene::new("make_variant");
    scene.prefab(LAMP, &lamp(&light(10.0)));
    let before = scene.open(
        &(link("lamp", 9, None, LAMP, &bright(&[2], 20.0))
            + &entity("shade", 12, Some(bulb()), &runner(bulb()))
            + &entity("switch", 13, None, &runner(bulb()))),
    );
    let picture = scene.picture();
    scene.make(id(9), "bright.prefab").expect("made");
    assert_eq!(scene.picture(), picture);
    assert_eq!(scene.overrides(id(9)).len(), 0);
    let shade = part(id(9), &[12]);
    assert_eq!(named(&mut scene, shade), Some(bulb()));
    assert_eq!(named(&mut scene, id(13)), Some(bulb()));
    let file = scene.files.read_bytes("bright.prefab").expect("written");
    assert!(String::from_utf8_lossy(&file).contains(LAMP));
    // What the first one gets, the variant has.
    scene.prefab(
        LAMP,
        &(lamp(&light(10.0)) + &entity("foot", 3, Some(id(1)), "")),
    );
    scene.update();
    assert_eq!(scene.tree(), "lamp(bulb(shade) foot) switch");
    assert_eq!(scene.intensity(bulb()), 20.0);
    scene.prefab(LAMP, &lamp(&light(10.0)));
    scene.update();
    scene.undo();
    assert_eq!(scene.text(), before);

    // A part belongs to its prefab, and one whose prefab is away has nothing to give.
    assert!(scene.make(bulb(), "no.prefab").is_err());
    scene.without_prefab(LAMP);
    scene.update();
    assert!(scene.make(id(9), "no.prefab").is_err());
    assert!(scene.files.read_bytes("no.prefab").is_err());
}

/// A prefab in a prefab whose file is away for a while.
#[test]
fn what_is_locked_in_a_lost_prefab_is_so_when_that_is_back() {
    let mut scene = Scene::new("lost_inside");
    let street = "street.prefab";
    scene.prefab(LAMP, &lamp(""));
    let lamp_in_it = link("lamp", 2, Some(id(1)), LAMP, "");
    scene.prefab(
        street,
        &(entity("street", 1, None, TRANSFORM) + &lamp_in_it),
    );
    let text = scene.open(&link("street", 9, None, street, ""));
    let bulb = |scene: &Scene| {
        let mut all = scene.world.query::<(&Name, &EntityGuid)>();
        let found = all.iter().find(|(_, (name, _))| name.0 == "bulb");
        found.map(|(entity, (_, id))| (entity, id.0))
    };
    let (_, id) = bulb(&scene).expect("there");
    let lock = OutlinerEdit::Flag(Flag::Locked, id, true);
    scene
        .run(OutlinerCommand::new(vec![lock], ""))
        .expect("locked");

    let path = scene.folder.join("s.scene").to_string_lossy().into_owned();
    let save_and_open = |scene: &mut Scene| {
        let (order, editor) = (scene.roots.order(), scene.roots.editor());
        save_scene(&scene.registry, &scene.world, &path, "s", order, editor).expect("saved");
        let text = std::fs::read_to_string(&path).expect("there");
        let read = &mut |path: &str| scene.files.read_bytes(path);
        let read = read_scene_with(&scene.registry, &text, "s.scene", read).expect("reads");
        let loaded = spawn_scene(&scene.registry, &mut scene.world, read);
        scene.roots = Roots::with(loaded.roots, loaded.editor);
        doc!(scene).sync();
    };
    scene.without_prefab(LAMP);
    save_and_open(&mut scene);
    assert_eq!(bulb(&scene), None);
    save_and_open(&mut scene);
    scene.prefab(LAMP, &lamp(""));
    save_and_open(&mut scene);
    let (entity, _) = bulb(&scene).expect("back");
    assert!(scene.world.get::<&EditorLocked>(entity).is_ok());
    assert_eq!(scene.text(), text);
}

/// The boxes of the lamp and its bulb, which are where their places are.
struct Boxes<'a> {
    world: &'a World,
    locked: Vec<Entity>,
}

impl PickSource for Boxes<'_> {
    fn is_shown(&self, _: Entity) -> bool {
        true
    }

    fn is_locked(&self, entity: Entity) -> bool {
        self.locked.contains(&entity)
    }

    fn world_matrix(&self, entity: Entity) -> Mat4 {
        let place = self.world.get::<&Transform>(entity);
        place.expect("a place").local_matrix()
    }

    fn bounds(&self, _: &str) -> Vec<Aabb> {
        vec![Aabb::new(Vec3::splat(-0.5), Vec3::splat(0.5))]
    }

    fn geometry(&self, _: &str) -> Option<PickGeometry> {
        None
    }
}

/// What is locked is still in the picture, so the box is to be around it, too.
#[test]
fn a_box_around_half_an_instance_selects_nothing_also_with_the_rest_locked() {
    let mut scene = Scene::new("box");
    scene.prefab(LAMP, &lamp(""));
    scene.open(&link("lamp", 9, None, LAMP, ""));
    let (root, part) = (scene.find(id(9)), scene.find(bulb()));
    for (entity, y) in [(root, -4.0), (part, 4.0)] {
        let mesh = MeshRenderer {
            mesh_path: "a box".into(),
            ..MeshRenderer::default()
        };
        let at = Transform::new(Vec3::Y * y);
        scene.world.insert(entity, (mesh, at)).expect("there");
    }
    let mut camera = EditorCamera::new(1000.0, 1000.0);
    camera.look_at(Vec3::new(-20.0, 0.0, 0.0), Vec3::ZERO);
    let taken = |locked: &[Entity], to: f32| {
        let boxes = Boxes {
            world: &scene.world,
            locked: locked.to_vec(),
        };
        in_box(
            &scene.world,
            &camera.view(),
            [Vec2::ZERO, Vec2::new(to, 1.0)],
            &boxes,
        )
    };
    for locked in [&[][..], &[part]] {
        assert_eq!(taken(locked, 0.5), []);
        assert_eq!(taken(locked, 1.0), [root]);
    }
    assert_eq!(taken(&[root], 1.0), []);
}

/// What the user has hidden stays so, though it has another id.
#[test]
fn a_part_that_is_hidden_stays_so_in_a_new_prefab() {
    let mut scene = Scene::new("make_hidden");
    let all = entity("post", 1, None, "") + &entity("top", 2, Some(id(1)), "");
    scene.open(&(all + &entity("other", 3, Some(id(1)), "")));
    let hide = OutlinerEdit::Flag(Flag::Hidden, id(2), true);
    scene
        .run(OutlinerCommand::new(vec![hide], ""))
        .expect("hidden");
    let of = |scene: &mut Scene, id: Uuid| {
        let entity = scene.find(id);
        scene.world.get::<&EditorHidden>(entity).is_err()
    };
    scene.make(id(1), "post.prefab").expect("made");
    let [top, other] = [2, 3].map(|own| part(id(1), &[own]));
    for _ in 0..2 {
        assert_eq!([of(&mut scene, top), of(&mut scene, other)], [false, true]);
        scene.undo();
        assert_eq!(
            [of(&mut scene, id(2)), of(&mut scene, id(3))],
            [false, true]
        );
        scene.redo();
    }
}

/// An override whose part is away keeps what it names, for when the part is back.
#[test]
fn what_an_unused_override_names_is_right_after_create_prefab() {
    let mut scene = Scene::new("make_unused");
    let whole = lamp(&runner(id(1)));
    let without = entity("lamp", 1, None, TRANSFORM);
    let names = |other: Uuid| {
        format!(
            r#"Set(at: {}, path: [Component("GraphRunner"), Field("values"), Key("it"), Case("Object")], value: (type: "Object", id: "{other}")),"#,
            at(&[2])
        )
    };
    let all = link("lamp", 9, None, LAMP, &names(id(20)))
        + &entity("outside", 20, None, "")
        + &entity("box", 30, None, "")
        + &link("inner", 31, Some(id(30)), LAMP, &names(id(20)))
        + &entity("lid", 32, Some(id(30)), "")
        + &link("other", 40, None, LAMP, &names(id(32)));
    scene.prefab(LAMP, &whole);
    let before = scene.open(&all);
    let inner = part(id(30), &[31, 2]);
    let lid = part(id(30), &[32]);
    let wanted = [(bulb(), id(20)), (inner, id(20)), (part(id(40), &[2]), lid)];

    // The bulb is away, in the prefab or in one instance alone.
    for is_deleted in [false, true] {
        match is_deleted {
            true => scene.delete(part(id(40), &[2])),
            false => {
                scene.prefab(LAMP, &without);
                scene.update();
            }
        }
        scene.make(id(9), "variant.prefab").expect("made");
        scene.make(id(30), "box.prefab").expect("made");
        let after = scene.text();
        scene.undo();
        scene.undo();
        scene.redo();
        scene.redo();
        assert_eq!(scene.text(), after);
        let file = String::from_utf8(scene.files.read_bytes("box.prefab").expect("there"));
        assert!(!file.expect("a text").contains(&id(20).to_string()));

        match is_deleted {
            true => scene.revert(id(40), |it| it.part == links::Part::Entity),
            false => {
                scene.prefab(LAMP, &whole);
                scene.update();
            }
        }
        for (one, other) in wanted {
            assert_eq!(named(&mut scene, one), Some(other), "{is_deleted}");
        }
        if is_deleted {
            scene.undo();
        }
        scene.undo();
        scene.undo();
        if is_deleted {
            scene.undo();
        }
        assert_eq!(scene.text(), before);
    }
}

/// The dialog says at once what no prefab can be made of, and has a name that is free.
#[test]
fn a_new_prefab_has_a_name_that_is_free() {
    let mut scene = one_lamp("new_name");
    scene.prefab(POST, &link("post", 1, None, LAMP, ""));
    std::fs::create_dir(scene.folder.join("prefabs")).expect("a folder");
    let all = entity("Old Post", 7, None, TRANSFORM)
        + &link("lamp", 9, Some(id(7)), LAMP, "")
        + &link("gone", 10, None, "gone.prefab", "");
    scene.open(&all);
    let new = |scene: &mut Scene, id: Uuid| {
        let entity = scene.find(id);
        let doc = doc!(scene);
        NewPrefab::new(&doc, entity).map(|it| it.with_free_name(|path| doc.files.exists(path)))
    };
    let mut post = new(&mut scene, id(7)).expect("one of an object");
    assert_eq!(post.title(), "Create Prefab");
    let path = post.path().expect("a name");
    scene.make(id(7), &path).expect("made");
    let again = new(&mut scene, id(7)).expect("one of an instance");
    assert_eq!(again.title(), "Create Prefab Variant");
    // Beside the one that it is of.
    let variant = path.replace(".prefab", "_variant.prefab");
    assert_eq!(again.path(), Some(variant));
    let below = new(&mut scene, part(id(7), &[9])).err();
    assert!(below.is_some());
    for (typed, wanted) in [
        ("", None),
        ("  ", None),
        ("../up", None),
        ("street/post", Some("prefabs/street/post.prefab")),
        ("post", Some("prefabs/post.prefab")),
    ] {
        post.filename = typed.into();
        assert_eq!(post.path().as_deref(), wanted, "{typed}");
    }
    let why = |new: Result<NewPrefab, String>| new.err().expect("none");
    assert!(why(new(&mut scene, id(10))).contains("missing"));
    assert!(why(new(&mut scene, part(id(7), &[9, 2]))).contains("part of a prefab"));
}

#[test]
fn a_new_variant_is_as_its_prefab_and_says_who_uses_it() {
    let mut scene = one_lamp("new_variant");
    let variant =
        variant_of(&scene.registry, &scene.files, LAMP, &mut Vec::new()).expect("a variant");
    variant
        .save(&scene.registry, &scene.files, "deep/bright.prefab")
        .expect("saved");
    scene.open(&link("a", 9, None, "deep/bright.prefab", ""));
    assert_eq!(scene.tree(), "a(bulb)");
    std::fs::write(scene.folder.join("s.scene"), scene.text()).expect("written");

    let all = || ["s.scene", LAMP, "deep/bright.prefab", "gone.scene"].map(String::from);
    let users = |path: &str| users_of(&scene.files, all().into(), path);
    assert_eq!(users(LAMP), ["deep/bright.prefab"]);
    assert_eq!(users("deep/bright.prefab"), ["s.scene"]);
    // A folder with all that is in it.
    assert_eq!(users("deep"), ["s.scene"]);
    assert_eq!(users("dee"), [""; 0]);
    // As a hand writes it.
    let text = scene.text();
    let link = r#"prefab: "deep/bright.prefab""#;
    for other in [
        r#"prefab:"deep/bright.prefab""#,
        r#"prefab : "deep/./bright.prefab""#,
        r#"prefab: "deep\\bright.prefab""#,
    ] {
        assert!(text.contains(link));
        let text = text.replace(link, other);
        std::fs::write(scene.folder.join("s.scene"), text).expect("written");
        assert_eq!(users("deep/bright.prefab"), ["s.scene"], "{other}");
    }
    let error = variant_of(
        &scene.registry,
        &scene.files,
        "gone.prefab",
        &mut Vec::new(),
    )
    .err();
    assert!(error.expect("none").contains("gone.prefab"));
}

/// What is dropped on a row goes below it, or beside it.
#[test]
fn something_new_goes_where_it_is_dropped() {
    let mut scene = Scene::new("new_place");
    let all = entity("a", 1, None, "") + &entity("b", 2, Some(id(1)), "");
    scene.open(&(all + &entity("c", 3, None, "")));
    let modes = [
        (1, DropMode::MakeChild, "a(b new) c"),
        (2, DropMode::InsertAbove, "a(new b) c"),
        (2, DropMode::InsertBelow, "a(b new) c"),
        (3, DropMode::InsertAbove, "a(b) new c"),
        (3, DropMode::InsertBelow, "a(b) c new"),
    ];
    for (target, mode, after) in modes {
        let target = scene.find(id(target));
        let place = doc!(scene)
            .new_place(DropTarget::Row(target, mode))
            .expect("a place");
        let new = vec![EntityData::new("new").with_id(id(9))];
        scene
            .run(SpawnCommand::of_new("Add", new, place))
            .expect("added");
        assert_eq!(scene.tree(), after);
        scene.undo();
    }

    // Not between what the prefab has, which stays together.
    scene.prefab(LAMP, &two_bulbs(1));
    scene.open(
        &(link("lamp", 9, None, LAMP, "")
            + &entity("mine", 5, Some(id(9)), "")
            + &entity("c", 3, None, "")),
    );
    assert_eq!(scene.tree(), "lamp(bulb second mine) c");
    let [first, second] = [2, 3].map(|own| part(id(9), &[own]));
    for (target, mode, is_refused) in [
        (first, DropMode::InsertAbove, true),
        (first, DropMode::InsertBelow, true),
        (first, DropMode::MakeChild, false),
        (second, DropMode::InsertBelow, false),
        (id(5), DropMode::InsertAbove, false),
        (id(9), DropMode::InsertBelow, false),
    ] {
        let target = scene.find(target);
        let refused = is_between_parts(&scene.world, target, mode);
        assert_eq!(refused, is_refused, "{mode:?}");
    }
}

/// Two lamps, of which the first one is brighter, and has another name for its bulb.
fn brighter(test: &str) -> Scene {
    let mut scene = Scene::new(test);
    scene.prefab(LAMP, &lamp(&light(10.0)));
    scene.open(&(link("lamp", 9, None, LAMP, "") + &link("other", 8, None, LAMP, "")));
    scene.shine(bulb(), 20.0);
    scene
        .run(ChangeCommand::rename(bulb(), "bright"))
        .expect("renamed");
    scene
}

#[test]
fn an_applied_change_is_in_all_instances_and_no_override_any_more() {
    let mut scene = brighter("apply");
    let other = part(id(8), &[2]);
    let mut tab = scene.beside(LAMP);
    let is_light = |it: &Override| it.part == links::Part::Component("PointLight".into());
    let (applied, refused) = scene.apply(id(9), &mut tab, is_light);
    assert_eq!((applied.len(), refused.len()), (1, 0));
    assert_eq!(
        (tab.intensity(id(2)), tab.name(id(2))),
        (20.0, "bulb".into())
    );

    // It is a step in the history of the prefab, and can be done a second time.
    tab.undo();
    assert_eq!(tab.intensity(id(2)), 10.0);
    assert!(!applied[0].is_in(&doc!(tab)));
    let (applied, _) = scene.apply(id(9), &mut tab, |_| true);
    assert_eq!(applied.len(), 2);

    scene.save_beside(&mut tab, &applied);
    let done = scene.text();
    assert!(!done.contains("Set("), "{done}");
    for bulb in [bulb(), other] {
        assert_eq!(scene.intensity(bulb), 20.0);
        assert_eq!(scene.name(bulb), "bright");
    }
    assert!(scene.history.is_dirty());
    scene.undo();
    assert_eq!(scene.overrides(id(9)).len(), 2);
    scene.undo();
    assert_eq!(scene.intensity(bulb()), 20.0);
    scene.redo();
    scene.redo();
    assert_eq!(scene.text(), done);
    scene.reopen();
    assert_eq!(scene.intensity(bulb()), 20.0);
}

/// Whatever becomes of the prefab, the instance keeps the value that it has.
#[test]
fn an_applied_change_that_did_not_last_stays_an_override() {
    // The prefab does not have it any more when it is saved, or not that one.
    for other in [None, Some(30.0)] {
        let mut scene = brighter("apply_undone");
        let mut tab = scene.beside(LAMP);
        let (applied, _) = scene.apply(id(9), &mut tab, |_| true);
        let before = scene.text();
        match other {
            None => tab.undo(),
            Some(other) => tab.shine(id(2), other),
        }
        tab.run(ChangeCommand::rename(id(1), "post"))
            .expect("renamed");
        scene.save_beside(&mut tab, &applied);
        assert_eq!(scene.intensity(bulb()), 20.0);
        let left = if other.is_none() { 2 } else { 1 };
        assert_eq!(scene.overrides(id(9)).len(), left);
        assert_eq!(scene.text() == before, other.is_none());
    }

    // The instance has another one by then.
    let mut scene = brighter("apply_changed");
    let mut tab = scene.beside(LAMP);
    let (applied, _) = scene.apply(id(9), &mut tab, |_| true);
    scene.shine(bulb(), 5.0);
    scene.save_beside(&mut tab, &applied);
    assert_eq!(scene.intensity(bulb()), 5.0);
    assert_eq!(scene.intensity(part(id(8), &[2])), 20.0);
    assert_eq!(scene.overrides(id(9)).len(), 1);

    // The scene is saved, and the prefab never is.
    let mut scene = brighter("apply_closed");
    let before = scene.text();
    let mut tab = scene.beside(LAMP);
    scene.apply(id(9), &mut tab, |_| true);
    drop(tab);
    scene.reopen();
    assert_eq!(scene.text(), before);
    assert_eq!(scene.intensity(bulb()), 20.0);
}

/// What only this scene has cannot be in a prefab.
#[test]
fn what_no_prefab_can_have_is_not_applied_and_stays() {
    let mut scene = Scene::new("apply_names");
    let more = entity("a", 3, Some(id(1)), "") + &entity("b", 4, Some(id(1)), "");
    scene.prefab(LAMP, &(lamp("") + &more));
    let odd = bright(&[77], 1.0);
    scene.open(
        &(link("lamp", 9, None, LAMP, &odd)
            + &entity("shade", 12, Some(bulb()), "")
            + &entity("switch", 13, None, "")),
    );
    let [a, b] = [3, 4].map(|own| part(id(9), &[own]));
    let runner = |other: Uuid| {
        let values = [(
            "it".into(),
            ObjectValue::Object {
                id: other.to_string(),
            },
        )];
        GraphRunner {
            values: values.into(),
            ..GraphRunner::default()
        }
    };
    for (one, other) in [(bulb(), id(13)), (a, id(12)), (id(9), bulb())] {
        let runner = Some(runner(other).to_value());
        scene.try_set(one, "GraphRunner", &[], runner).expect("set");
    }
    scene.delete(b);
    let mut tab = scene.beside(LAMP);
    let (applied, refused) = scene.apply(id(9), &mut tab, |_| true);
    assert_eq!(applied.len(), 1, "{refused:?}");
    assert_eq!(refused.len(), 4, "{refused:?}");
    let refused = refused.join("\n");
    for why in [
        "'switch', which is not in lamp.prefab",
        "'shade'",
        "a part is removed",
    ] {
        assert!(refused.contains(why), "{refused}");
    }
    // In the prefab it is the bulb of that.
    assert_eq!(named(&mut tab, id(1)), Some(id(2)));
    scene.save_beside(&mut tab, &applied);
    assert_eq!(scene.overrides(id(9)).len(), 4);
    scene.reopen();
    let names = [(bulb(), id(13)), (a, id(12)), (id(9), bulb())];
    for (one, other) in names {
        assert_eq!(named(&mut scene, one), Some(other));
    }
    let other = scene.beside(LAMP).try_find(id(4));
    assert!(other.is_some(), "it is not deleted there");
}

/// A change of a part goes into the prefab that the instance links to, not into the one that
/// the part is of: there it is an override in its turn.
#[test]
fn a_change_deep_inside_is_applied_to_the_outer_prefab() {
    let mut scene = Scene::new("apply_deep");
    variants(&scene);
    let post = entity("post", 1, None, TRANSFORM)
        + &link("left", 3, Some(id(1)), "top.prefab", "")
        + &link("right", 4, Some(id(1)), LAMP, "");
    scene.prefab(POST, &post);
    let files = [LAMP, "top.prefab"].map(|it| scene.files.read_bytes(it).expect("there"));
    scene.open(&(link("post", 9, None, POST, "") + &link("top", 8, None, "top.prefab", "")));
    let inside = [3, 4].map(|own| part(id(9), &[own, 2]));
    for (bulb, value) in inside
        .into_iter()
        .chain([part(id(8), &[2])])
        .zip([1.5, 2.5, 3.5])
    {
        scene.shine(bulb, value);
    }
    let mut tab = scene.beside(POST);
    let (applied, refused) = scene.apply(id(9), &mut tab, |_| true);
    assert_eq!((applied.len(), refused), (2, vec![]));
    scene.save_beside(&mut tab, &applied);
    assert_eq!(scene.overrides(id(9)).len(), 0);
    assert_eq!(inside.map(|it| scene.intensity(it)), [1.5, 2.5]);
    assert_eq!(
        files,
        [LAMP, "top.prefab"].map(|it| scene.files.read_bytes(it).expect("there"))
    );

    // The root of a variant is an instance itself.
    let mut tab = scene.beside("top.prefab");
    let (applied, refused) = scene.apply(id(8), &mut tab, |_| true);
    assert_eq!((applied.len(), refused), (1, vec![]));
    scene.save_beside(&mut tab, &applied);
    assert_eq!(scene.overrides(id(8)).len(), 0);
    assert_eq!(scene.intensity(part(id(8), &[2])), 3.5);
    assert_eq!(files[0], scene.files.read_bytes(LAMP).expect("there"));
}

/// A light that the instance has added, and a field of it that is an override of its own.
#[test]
fn a_change_inside_another_one_keeps_its_value() {
    let added = r#"Add(at: [], path: [Component("PointLight")], value: (type: "PointLight", intensity: 5.0, radius: 7.0)),"#;
    let is_whole = |it: &Override| matches!(it.change, links::Change::Add(_));
    // Which are applied, and how many are left then.
    for (applies_whole, applies_field, left) in [(true, true, 0), (true, false, 1)] {
        for overrides in [
            format!("{added}{}", bright(&[], 9.0)),
            format!("{}{added}", bright(&[], 9.0)),
        ] {
            let mut scene = Scene::new("apply_inside");
            scene.prefab(LAMP, &lamp(""));
            scene.open(&link("lamp", 9, None, LAMP, &overrides));
            let mut tab = scene.beside(LAMP);
            let (applied, refused) = scene.apply(id(9), &mut tab, |it| match is_whole(it) {
                true => applies_whole,
                false => applies_field,
            });
            assert_eq!(refused, Vec::<String>::new());
            scene.save_beside(&mut tab, &applied);
            assert_eq!(scene.overrides(id(9)).len(), left);
            for _ in 0..2 {
                let root = scene.find(id(9));
                let light = *scene.world.get::<&PointLight>(root).expect("a light");
                assert_eq!((light.intensity, light.radius), (9.0, 7.0));
                scene.reopen();
            }
        }
    }

    // The field alone has nothing to be in.
    let mut scene = Scene::new("apply_field");
    scene.prefab(LAMP, &lamp(""));
    scene.open(&link(
        "lamp",
        9,
        None,
        LAMP,
        &(added.to_string() + &bright(&[], 9.0)),
    ));
    let mut tab = scene.beside(LAMP);
    let (applied, refused) = scene.apply(id(9), &mut tab, |it| !is_whole(it));
    assert_eq!(applied, []);
    assert!(
        refused[0].contains("lamp.prefab has no place for it"),
        "{refused:?}"
    );
}

/// An entry of another kind is two overrides: one that goes, and one that comes.
#[test]
fn an_entry_of_another_kind_is_applied_as_one() {
    let mut scene = Scene::new("apply_kinds");
    scene.prefab(LAMP, &lamp(&runner(id(2))));
    scene.open(&link("lamp", 9, None, LAMP, ""));
    let entry = [step("values"), Step::Key("it".into())];
    let float = ObjectValue::Float { value: 2.0 };
    scene.set(bulb(), "GraphRunner", &entry, float.to_value());
    assert_eq!(scene.overrides(id(9)).len(), 2);
    let mut tab = scene.beside(LAMP);
    let before = tab.text();
    let is_new = |it: &Override| it.change != links::Change::Remove;
    let (applied, _) = scene.apply(id(9), &mut tab, is_new);
    assert_eq!(applied.len(), 2);
    tab.undo();
    assert_eq!(tab.text(), before);
    tab.redo();
    scene.save_beside(&mut tab, &applied);
    assert_eq!(scene.overrides(id(9)), []);
    let entity = scene.find(bulb());
    let runner = scene.world.get::<&GraphRunner>(entity).expect("one");
    assert_eq!(runner.values["it"], float);
}

/// What has no place in the prefab is not brought to another one there.
#[test]
fn an_unused_change_is_not_applied() {
    let path = r#"[Component("GraphRunner"), Field("values"), Key("it"), Case("Float")]"#;
    let kind = format!(r#"path: {path}"#);
    let set = format!(
        r#"Set(at: {}, {kind}, value: (type: "Float", value: 2.0)),"#,
        at(&[2])
    );
    let gone = format!("Remove(at: {}, {kind}),", at(&[2]));
    // The root is at no step, and this is its id in the file.
    let root = format!(
        r#"Set(at: {}, path: [Name], value: "Former child"),"#,
        at(&[1])
    );
    let inside = format!(
        r#"Set(at: ["{}"], path: [Name], value: "x"),"#,
        part(id(3), &[2])
    );
    for (text, odd) in [
        (set, bulb()),
        (gone, bulb()),
        (root, id(9)),
        (inside, id(9)),
    ] {
        let mut scene = Scene::new("apply_unused");
        scene.prefab("inner.prefab", &lamp(""));
        let inner = link("inner", 3, Some(id(1)), "inner.prefab", "");
        scene.prefab(LAMP, &(lamp(&runner(id(2))) + &inner));
        scene.open(&link("lamp", 9, None, LAMP, &text));
        assert_eq!(scene.unused(id(9)), 1, "{text}");
        let mut tab = scene.beside(LAMP);
        let before = tab.text();
        let (applied, refused) = scene.apply(id(9), &mut tab, |_| true);
        assert_eq!((applied.len(), refused.len()), (0, 1), "{odd}: {refused:?}");
        assert_eq!(tab.text(), before);
        assert!(!tab.history.is_dirty());
    }
}

/// It waits for the prefab that it was applied to, and not for another one.
#[test]
fn a_change_does_not_end_when_the_instance_is_of_another_prefab() {
    let mut scene = brighter("apply_relink");
    scene.prefab("b.prefab", &lamp(&light(20.0)));
    let mut tab = scene.beside(LAMP);
    let (applied, _) = scene.apply(id(9), &mut tab, |_| true);
    scene
        .run(RelinkCommand::new(id(9), "b.prefab"))
        .expect("linked");
    let count = scene.overrides(id(9)).len();
    let entity = scene.find(id(9));
    let is_of = |scene: &Scene| {
        let instance = scene.world.get::<&Instance>(entity).expect("one");
        let mut list = instance.link.overrides.iter();
        list.any(|it| applied.iter().any(|own| own.is_of(id(9), &instance, it)))
    };
    assert!(!is_of(&scene));
    scene.save_beside(&mut tab, &applied);
    assert_eq!(scene.overrides(id(9)).len(), count);

    // Once it is one of the first again, that has them.
    scene.undo();
    let ended = ends(&doc!(scene), &applied);
    assert_eq!(ended.iter().map(RevertCommand::count).sum::<usize>(), 2);
}

/// The prefab inside is missing, so its part keeps what is different, and the rest goes.
#[test]
fn what_cannot_be_applied_does_not_hold_up_the_rest() {
    let mut scene = Scene::new("apply_missing");
    scene.prefab(LAMP, &lamp(&light(10.0)));
    let post = entity("post", 1, None, &(TRANSFORM.to_string() + &light(1.0)))
        + &link("left", 3, Some(id(1)), LAMP, "");
    scene.prefab(POST, &post);
    scene.open(&link("post", 9, None, POST, ""));
    scene.shine(id(9), 2.0);
    let left = part(id(9), &[3]);
    let scale = Vec3::splat(3.0).to_value();
    scene.set(left, "Transform", &[step("scale")], scale);
    scene.without_prefab(LAMP);
    scene.update();
    let mut tab = scene.beside(POST);
    let (applied, refused) = scene.apply(id(9), &mut tab, |_| true);
    assert_eq!((applied.len(), refused.len()), (1, 1), "{refused:?}");
    assert!(refused[0].contains("its prefab is missing"), "{refused:?}");
    assert_eq!(tab.intensity(id(1)), 2.0);
    tab.undo();
    assert_eq!(tab.intensity(id(1)), 1.0);
}

/// An instance has a place also if the root of its prefab has none.
#[test]
fn a_scale_is_applied_to_a_prefab_without_a_transform() {
    let mut scene = Scene::new("apply_place");
    scene.prefab(LAMP, &entity("lamp", 1, None, ""));
    let placed = link("lamp", 9, None, LAMP, "");
    scene.open(&placed.replace("overrides", "position: Some((1.0, 0.0, 0.0)), overrides"));
    let scale = Vec3::splat(3.0);
    scene.set(id(9), "Transform", &[step("scale")], scale.to_value());
    let mut tab = scene.beside(LAMP);
    let before = tab.text();
    let (applied, refused) = scene.apply(id(9), &mut tab, |_| true);
    assert_eq!((applied.len(), refused.len()), (1, 0), "{refused:?}");
    tab.undo();
    assert_eq!(tab.text(), before);
    tab.redo();
    scene.save_beside(&mut tab, &applied);
    assert_eq!(scene.overrides(id(9)), []);
    let entity = scene.find(id(9));
    assert_eq!(
        scene.world.get::<&Transform>(entity).expect("one").scale,
        scale
    );
}

/// What a value names has another id in the file, also in a prefab inside.
#[test]
fn an_applied_value_names_the_same_part() {
    let mut scene = Scene::new("apply_ids");
    scene.prefab(LAMP, &lamp(""));
    let post = entity("post", 1, None, &(TRANSFORM.to_string() + &runner(id(1))))
        + &link("left", 3, Some(id(1)), LAMP, "")
        + &link("right", 4, Some(id(1)), LAMP, "");
    scene.prefab(POST, &post);
    scene.open(&(link("post", 9, None, POST, "") + &link("other", 8, None, POST, "")));
    let entry = [step("values"), Step::Key("it".into())];
    let to = |own: Uuid| {
        let id = own.to_string();
        ObjectValue::Object { id }.to_value()
    };
    let inside = [4, 2];
    scene.set(id(9), "GraphRunner", &entry, to(part(id(9), &inside)));
    let mut tab = scene.beside(POST);
    let (applied, refused) = scene.apply(id(9), &mut tab, |_| true);
    assert_eq!((applied.len(), refused.len()), (1, 0), "{refused:?}");
    assert_eq!(named(&mut tab, id(1)), Some(part(id(4), &[2])));
    scene.save_beside(&mut tab, &applied);
    assert_eq!(scene.overrides(id(9)), []);
    for own in [9, 8] {
        let expected = part(id(own), &inside);
        assert_eq!(named(&mut scene, id(own)), Some(expected));
    }
}

/// Apply All leaves the scene as it looks, and only what was refused is different.
#[test]
fn random_changes_are_applied_and_nothing_looks_different() {
    let mut count = 0;
    for seed in 1..=40 {
        let mut scene = Scene::new(&format!("apply_dice{seed}"));
        variants(&scene);
        let post = entity("post", 1, None, TRANSFORM)
            + &link("left", 3, Some(id(1)), "top.prefab", &bright(&[2], 21.0))
            + &link("right", 4, Some(id(1)), LAMP, "");
        scene.prefab(POST, &post);
        scene.open(&(link("post", 9, None, POST, "") + &entity("plain", 7, None, TRANSFORM)));
        let mut dice = Dice(0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(seed));
        for number in 0..60 {
            random_edit(&mut scene, &mut dice, number);
            // Another one gets the changes, too.
            let links = |text: &str| text.matches("prefab: \"post.prefab\"").count();
            if links(&scene.text()) != 1 || scene.try_find(id(9)).is_none() {
                scene.undo();
                continue;
            }
            if number % 10 != 9 {
                continue;
            }
            // With what each value names.
            let picture = scene.picture_with(|_| {});
            let mut tab = scene.beside(POST);
            let (applied, refused) = scene.apply(id(9), &mut tab, |_| true);
            count += applied.len();
            scene.save_beside(&mut tab, &applied);
            let now = scene.picture_with(|_| {});
            assert_eq!(now, picture, "seed {seed}, {number}");
            assert_eq!(scene.overrides(id(9)).len(), refused.len(), "{refused:?}");
            scene.reopen();
            let now = scene.picture_with(|_| {});
            assert_eq!(now, picture, "seed {seed}, {number}, again");
        }
    }
    assert!(count > 100, "{count} changes");
}

/// What happens beside the edits of the user leaves what they can do again.
#[test]
fn what_ends_an_applied_change_takes_no_redo_away() {
    let mut scene = brighter("apply_redo");
    scene
        .run(ChangeCommand::rename(id(8), "x"))
        .expect("renamed");
    scene
        .run(ChangeCommand::rename(id(8), "y"))
        .expect("renamed");
    scene.history.mark_saved();
    let mut tab = scene.beside(LAMP);
    let (applied, _) = scene.apply(id(9), &mut tab, |_| true);
    scene.undo();
    scene.undo();
    scene.save_beside(&mut tab, &applied);
    let ended = scene.text();
    for _ in 0..2 {
        scene.redo();
        scene.redo();
        assert_eq!(scene.name(id(8)), "y");
        assert!(scene.history.is_dirty(), "no file has this one");
        assert_eq!(scene.overrides(id(9)).len(), 0);
        scene.undo();
        scene.undo();
        assert_eq!(scene.text(), ended);
    }
}
