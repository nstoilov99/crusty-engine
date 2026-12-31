//! Scene serialization and deserialization

use super::editor_data::EditorData;
use super::instance::Walk;
use super::links::id_in;
use super::read::{read_scene, ParentInFile, ReadScene};
use super::scene_format::{parse_id, EntityData, ParentData, SceneFile};
use crate::engine::ecs::components::*;
use crate::engine::ecs::guid::shared_ids;
use crate::engine::ecs::hierarchy::{roots_in_order, set_parent, MissingParent, Parent};
use crate::engine::ecs::{ComponentRegistry, UnknownFields};
use hecs::{Entity, World};
use log;
use std::collections::{HashMap, HashSet};
use std::fs;
use uuid::Uuid;

impl EntityData {
    /// What a scene file would hold for `entity`, without its children.
    pub(super) fn of(
        registry: &ComponentRegistry,
        world: &World,
        entity: Entity,
        with_components: bool,
    ) -> Self {
        let name_of = |entity| match world.get::<&Name>(entity) {
            Ok(name) => name.0.clone(),
            Err(_) => format!("Entity_{entity:?}"),
        };
        let id_of = |entity| {
            let id = world.get::<&EntityGuid>(entity).ok();
            id.map(|id| id.0.to_string())
        };
        let parent = world.get::<&Parent>(entity).map(|parent| ParentData {
            name: name_of(parent.0),
            guid: id_of(parent.0),
            instance: None,
        });
        let missing = || {
            let missing = world.get::<&MissingParent>(entity).ok()?;
            Some(ParentData {
                name: missing.name.clone(),
                // Without an id the name could find another entity in the next load.
                guid: (missing.guid.clone()).or_else(|| Some(Uuid::nil().to_string())),
                instance: missing.instance.clone(),
            })
        };
        EntityData {
            name: name_of(entity),
            guid: id_of(entity),
            // An instance that has it for a lost part is not what its file names.
            parent: missing().or(parent.ok()),
            components: match with_components {
                true => registry.read(world, entity),
                false => Vec::new(),
            },
            unknown: UnknownFields::of(world, entity),
            link: None,
        }
    }
}

pub(super) fn scene_file_of(
    registry: &ComponentRegistry,
    world: &World,
    scene_name: &str,
    root_order: &[Entity],
) -> SceneFile {
    let mut walk = Walk {
        registry,
        world,
        found: Vec::new(),
    };
    for root in roots_in_order(world, root_order) {
        walk.subtree(root);
    }
    SceneFile {
        name: scene_name.to_string(),
        entities: walk.found,
        editor: EditorData::default(),
    }
}

/// What [`save_scene`] writes.
pub fn scene_text(
    registry: &ComponentRegistry,
    world: &World,
    scene_name: &str,
    root_order: &[Entity],
    editor: &EditorData,
) -> String {
    let mut scene_file = scene_file_of(registry, world, scene_name, root_order);
    scene_file.editor = editor.of_file(world);
    scene_file.to_text(registry)
}

/// Serialize ECS world to scene file, preserving hierarchy order
/// root_order: the order of root entities. One that it does not have comes last.
pub fn save_scene(
    registry: &ComponentRegistry,
    world: &World,
    path: &str,
    scene_name: &str,
    root_order: &[Entity],
    editor: &EditorData,
) -> Result<(), Box<dyn std::error::Error>> {
    let text = scene_text(registry, world, scene_name, root_order, editor);

    // Create parent directory if it doesn't exist
    if let Some(parent) = std::path::Path::new(path).parent() {
        fs::create_dir_all(parent)?;
    }
    crate::engine::utils::atomic_file::atomic_write(path.as_ref(), text)?;
    println!("Scene saved: {path}");
    Ok(())
}

/// Serialize ECS world to a RON string (in-memory, no file I/O).
/// Without what it has for the editor only.
pub fn serialize_scene_to_string(
    registry: &ComponentRegistry,
    world: &World,
    scene_name: &str,
    root_order: &[Entity],
) -> String {
    scene_file_of(registry, world, scene_name, root_order).to_text(registry)
}

/// A scene that was loaded.
#[derive(Debug)]
pub struct LoadedScene {
    pub name: String,
    /// In the order of the file.
    pub roots: Vec<Entity>,
    /// What the user should know of the file.
    pub messages: Vec<String>,
    pub editor: EditorData,
}

/// Load a scene from a RON string. `path`, and where its prefabs come from, as in
/// [`read_scene`].
pub fn load_scene_from_string(
    registry: &ComponentRegistry,
    world: &mut World,
    ron_string: &str,
    path: &str,
) -> Result<LoadedScene, Box<dyn std::error::Error>> {
    let scene = read_scene(registry, ron_string, path)?;
    Ok(spawn_scene(registry, world, scene))
}

/// Puts a scene into the world, in place of what is there.
pub fn spawn_scene(
    registry: &ComponentRegistry,
    world: &mut World,
    scene: ReadScene,
) -> LoadedScene {
    world.clear();
    let entities = &scene.file.entities;
    let spawned: Vec<Entity> = entities
        .iter()
        .map(|data| spawn_entity(registry, world, data))
        .collect();
    let mut roots = Vec::new();
    for ((&entity, data), parent) in spawned.iter().zip(entities).zip(&scene.parents) {
        match parent {
            ParentInFile::Entity(place) => {
                set_parent(world, entity, spawned[*place]);
                continue;
            }
            ParentInFile::Lost(place) => {
                set_parent(world, entity, spawned[*place]);
                keep_missing_parent(world, entity, data);
                continue;
            }
            ParentInFile::Missing => keep_missing_parent(world, entity, data),
            ParentInFile::Root => {}
        }
        roots.push(entity);
    }
    let places = entities.iter().map(EntityData::id).zip(&spawned);
    let places: HashMap<_, _> = places.collect();
    for (id, instance) in scene.instances {
        if let Some(root) = places.get(&Some(id)) {
            let _ = world.insert_one(**root, instance);
        }
    }
    LoadedScene {
        name: scene.file.name,
        roots,
        messages: scene.messages,
        editor: scene.file.editor,
    }
}

fn keep_missing_parent(world: &mut World, entity: Entity, data: &EntityData) {
    if let Some(parent) = data.parent.clone() {
        let missing = MissingParent {
            name: parent.name,
            guid: parent.guid,
            instance: parent.instance,
        };
        let _ = world.insert_one(entity, missing);
    }
}

/// Deserialize scene file into ECS world. One that cannot be read leaves the
/// world as it is.
/// `relative` is a content-relative path (e.g. `"scenes/main.scene"`).
pub fn load_scene(
    registry: &ComponentRegistry,
    world: &mut World,
    relative: &str,
) -> Result<LoadedScene, Box<dyn std::error::Error>> {
    use crate::engine::assets::asset_source;

    println!("Loading scene from: {}", relative);
    if relative.ends_with(".scene.ron") {
        log::warn!(
            "Legacy '.scene.ron' path: {} — rename via tools/migrate_asset_extensions",
            relative
        );
    }

    let file = {
        let _saves = asset_source::finish_saves()?;
        asset_source::read_bytes(relative)?
    };
    let loaded = spawn_scene(registry, world, read_scene(registry, file, relative)?);
    for message in &loaded.messages {
        println!("{relative}: {message}");
    }
    println!(
        "Scene loaded: {} ({} roots)",
        loaded.name,
        loaded.roots.len()
    );
    Ok(loaded)
}

/// Without its parent. One that has no id gets a new one.
pub(super) fn spawn_entity(
    registry: &ComponentRegistry,
    world: &mut World,
    data: &EntityData,
) -> Entity {
    let mut builder = registry.build(data.components.iter().map(|(key, value)| (key, value)));
    let id = data.id().map(EntityGuid);
    builder.add(Name::new(data.name.clone()));
    builder.add(id.unwrap_or_default());
    let entity = world.spawn(builder.build());
    if !data.unknown.is_empty() {
        data.unknown.clone().insert(world, entity);
    }
    entity
}

/// Serialize an entity subtree (root first, children in hierarchy order), with a link for
/// each instance of a prefab. Used by the editor entity clipboard and undoable delete.
pub fn serialize_subtree(
    registry: &ComponentRegistry,
    world: &World,
    root: Entity,
) -> Vec<EntityData> {
    let mut walk = Walk {
        registry,
        world,
        found: Vec::new(),
    };
    walk.subtree(root);
    walk.found
}

/// The same subtrees as new entities: with other ids, and what refers to one of
/// them refers to its copy. The first of a subtree has no parent, and one whose own is not
/// among them is below the first.
/// `taken` are the ids of the scene that they go into: a run with a seed draws
/// those of the last run again.
pub fn copy_of(
    registry: &ComponentRegistry,
    subtrees: &[Vec<EntityData>],
    mut taken: HashSet<Uuid>,
) -> Vec<Vec<EntityData>> {
    let ids = || subtrees.iter().flatten().filter_map(EntityData::id);
    // Of two entities with one id nobody knows which one is meant.
    let shared = shared_ids(ids());
    let mut new_id = || EntityGuid::fresh(&mut taken).0;
    let mut copies: HashMap<Uuid, Uuid> = ids()
        .filter(|id| !shared.contains(id))
        .map(|id| (id, new_id()))
        .collect();
    for entity in subtrees.iter().flatten() {
        let link = entity.link.as_ref().zip(entity.id());
        let copy = link.and_then(|(link, id)| Some((link, *copies.get(&id)?)));
        if let Some((link, copy)) = copy {
            // Those of the parts follow from that of the instance.
            let parts = link.ids.iter();
            copies.extend(parts.map(|(id, at)| (*id, id_in(copy, at))));
        }
    }

    let mut subtrees = subtrees.to_vec();
    let firsts = subtrees.iter().map(|it| it.first()?.id());
    let firsts: Vec<_> = firsts.collect();
    let all = subtrees.iter_mut().zip(firsts);
    let all = all.flat_map(|(subtree, first)| subtree.iter_mut().map(move |it| (it, first)));
    for (entity, first) in all {
        let below = first.filter(|first| entity.id() != Some(*first));
        let id = entity.id().and_then(|id| copies.get(&id).copied());
        let id = id.unwrap_or_else(&mut new_id);
        entity.guid = Some(id.to_string());
        for (part, at) in entity.link.iter_mut().flat_map(|link| &mut link.ids) {
            *part = id_in(id, at);
        }
        entity.parent = entity.parent.take().and_then(|parent| {
            let is_copied = |id: &Option<String>| {
                let id = id.as_deref().and_then(parse_id);
                id.is_some_and(|id| copies.contains_key(&id))
            };
            if is_copied(&parent.guid) {
                return Some(parent);
            }
            // What it hung on is lost: a part of the original, or something that nobody knows.
            let has_it = match is_copied(&parent.instance) {
                true => parent.instance,
                false => below.map(|id| id.to_string()),
            };
            has_it.map(|id| ParentData {
                guid: Some(id),
                ..ParentData::default()
            })
        });
        entity.change_ids(registry, &|id| copies.get(&id).copied());
    }
    subtrees
}

/// Spawns a subtree with the ids it has, and returns its root. Where that goes in
/// the tree is up to the caller.
pub fn spawn_subtree(
    registry: &ComponentRegistry,
    world: &mut World,
    entities: &[EntityData],
) -> Option<Entity> {
    spawn_subtrees(registry, world, entities).0
}

/// Spawns the entities of several subtrees, and returns the first one, and all by their ids.
pub fn spawn_subtrees(
    registry: &ComponentRegistry,
    world: &mut World,
    entities: &[EntityData],
) -> (Option<Entity>, HashMap<Uuid, Entity>) {
    let mut spawned: HashMap<Uuid, Entity> = HashMap::new();
    let mut root = None;
    for data in entities {
        let entity = spawn_entity(registry, world, data);
        root = root.or(Some(entity));
        let find = |id: &Option<String>| spawned.get(&parse_id(id.as_deref()?)?).copied();
        if let Some(named) = &data.parent {
            if let Some(parent) = find(&named.guid) {
                set_parent(world, entity, parent);
            } else if let Some(instance) = find(&named.instance) {
                set_parent(world, entity, instance);
                keep_missing_parent(world, entity, data);
            }
        }
        spawned.extend(data.id().map(|id| (id, entity)));
    }
    (root, spawned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::hierarchy::Children;
    use crate::engine::physics::{Collider, ColliderShape, RigidBody, RigidBodyType};
    use crate::engine::scripting::{GraphRunner, ObjectValue};

    fn engine() -> ComponentRegistry {
        ComponentRegistry::engine()
    }

    fn spawn_named(world: &mut World, name: &str) -> Entity {
        world.spawn((
            Transform::default(),
            Name::new(name.to_string()),
            EntityGuid::new(),
        ))
    }

    #[test]
    fn a_failed_save_keeps_the_old_scene() {
        let dir = std::env::temp_dir().join("rust_engine_scene_failed_save");
        let _ = fs::remove_dir_all(&dir);
        // A folder in the way of the temp file.
        let in_the_way = format!("main.scene.{}.tmp", std::process::id());
        fs::create_dir_all(dir.join(in_the_way)).unwrap();
        let path = dir.join("main.scene");
        fs::write(&path, "old").unwrap();

        assert!(save_scene(
            &engine(),
            &World::new(),
            &path.to_string_lossy(),
            "New",
            &[],
            &EditorData::default()
        )
        .is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
        let _ = fs::remove_dir_all(&dir);
    }

    /// A copy of `root`, itself first.
    fn paste(world: &mut World, root: Entity) -> Vec<Entity> {
        let copies = copy_of(
            &engine(),
            &[serialize_subtree(&engine(), world, root)],
            HashSet::new(),
        );
        let root = spawn_subtree(&engine(), world, &copies[0]).expect("a root");
        let children = world.get::<&Children>(root).unwrap();
        std::iter::once(root).chain(children.0.clone()).collect()
    }

    /// Whatever a file writes them like, two ids are the same by their value.
    #[test]
    fn an_id_in_capitals_leads_to_the_copy_too() {
        let mut world = World::new();
        let door = spawn_named(&mut world, "door");
        let id = guid_of(&world, door);
        let value = ObjectValue::Object {
            id: id.to_uppercase(),
        };
        let mut runner = GraphRunner::new("graphs/t.graph");
        runner.values.insert("door".into(), value);
        world.insert_one(door, runner).expect("there");
        let copies = copy_of(
            &engine(),
            &[serialize_subtree(&engine(), &world, door)],
            HashSet::new(),
        );
        let copy = spawn_subtree(&engine(), &mut world, &copies[0]).expect("a root");
        let runner = world.get::<&GraphRunner>(copy).expect("copied");
        let to = ObjectValue::Object {
            id: guid_of(&world, copy),
        };
        assert_ne!(guid_of(&world, copy), id);
        assert_eq!(runner.values["door"], to);
    }

    fn guid_of(world: &World, entity: Entity) -> String {
        world.get::<&EntityGuid>(entity).unwrap().0.to_string()
    }

    fn parent_guid_of(data: &[EntityData], name: &str) -> Option<String> {
        let entity = data.iter().find(|e| e.name == name)?;
        entity.parent.as_ref()?.guid.clone()
    }

    /// Task 41.6 P4: the committed demo scene, read from disk. The loader
    /// only spawns components (meshes resolve later), so no GPU is needed.
    #[test]
    fn the_locomotion_demo_scene_loads_with_player_rig_and_camera() {
        use crate::engine::animation::graph::AnimGraphRunner;
        use game_shared::components::{CharacterMovement, OrbitCamera, PlayerInput};

        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("content/scenes/locomotion_demo.scene");
        let text = fs::read_to_string(&path).expect("the demo scene exists");
        let mut world = World::new();
        let roots = load_scene_from_string(&engine(), &mut world, &text, "")
            .expect("the demo scene loads")
            .roots;

        let find = |name: &str| {
            world
                .query::<&Name>()
                .iter()
                .find(|(_, n)| n.0 == name)
                .map(|(e, _)| e)
                .unwrap_or_else(|| panic!("entity '{name}'"))
        };
        let (player, rig, camera) = (find("Player"), find("Character Rig"), find("Camera"));
        assert!(roots.contains(&player) && roots.contains(&camera));
        assert!(!roots.contains(&rig), "the rig is a child");

        // Player root: dynamic capsule, upright, never asleep, controller + input.
        let rb = world.get::<&RigidBody>(player).unwrap();
        assert_eq!(rb.body_type, RigidBodyType::Dynamic);
        assert_eq!(rb.lock_rotation, [true; 3]);
        assert!(!rb.can_sleep);
        let col = world.get::<&Collider>(player).unwrap();
        assert!(matches!(col.shape, ColliderShape::Capsule { .. }));
        assert_eq!(col.friction, 0.0);
        let cm = world.get::<&CharacterMovement>(player).unwrap();
        assert_eq!(
            cm.jump_height, 1.6,
            "jump is authored as an apex height (P8)"
        );
        assert_eq!(cm.standing_friction, 1.0);
        drop(cm);
        assert!(world.get::<&PlayerInput>(player).is_ok());

        // Rig child: graph runner, offset under the root, no body of its own.
        assert_eq!(world.get::<&Parent>(rig).unwrap().0, player);
        assert_eq!(
            world.get::<&AnimGraphRunner>(rig).unwrap().graph,
            "graphs/locomotion_demo.animgraph"
        );
        assert_eq!(world.get::<&Transform>(rig).unwrap().position.z, -0.9);
        assert!(world.get::<&RigidBody>(rig).is_err());

        // Camera: active, orbiting the player by GUID.
        assert!(world.get::<&Camera>(camera).unwrap().active);
        let player_guid = world.get::<&EntityGuid>(player).unwrap().0;
        assert_eq!(
            world.get::<&OrbitCamera>(camera).unwrap().target,
            Some(player_guid)
        );

        // Terrain: every static body is a cuboid with a visible mesh.
        let mut terrain = 0;
        for (_, (rb, col, mesh)) in world
            .query::<(&RigidBody, &Collider, &MeshRenderer)>()
            .iter()
        {
            if rb.body_type != RigidBodyType::Static {
                continue;
            }
            assert!(matches!(col.shape, ColliderShape::Cuboid { .. }));
            assert!(mesh.visible && !mesh.mesh_path.is_empty());
            terrain += 1;
        }
        assert!(
            terrain >= 1 + 2 + 8 + 9,
            "floor, ramps, stairs, blocks: {terrain}"
        );
    }

    /// A copied button works with the door that was copied with it, and with
    /// the lamp both share.
    #[test]
    fn paste_keeps_graph_objects_together() {
        let mut world = World::new();
        let room = spawn_named(&mut world, "Room");
        let door = spawn_named(&mut world, "Door");
        let button = spawn_named(&mut world, "Button");
        let lamp = spawn_named(&mut world, "Lamp");
        set_parent(&mut world, door, room);
        set_parent(&mut world, button, room);
        let mut runner = GraphRunner::new("graphs/button.graph");
        for (slug, object) in [("door", door), ("lamp", lamp)] {
            let id = guid_of(&world, object);
            let value = ObjectValue::Object { id };
            runner.values.insert(slug.into(), value);
        }
        world.insert_one(button, runner).unwrap();

        let spawned = paste(&mut world, room);
        let find = |name: &str| {
            let named = |e: &&Entity| world.get::<&Name>(**e).unwrap().0 == name;
            *spawned.iter().find(named).unwrap()
        };
        let runner = world.get::<&GraphRunner>(find("Button")).unwrap();
        let object = |world: &World, e| {
            let id = guid_of(world, e);
            Some(ObjectValue::Object { id })
        };
        let copied = object(&world, find("Door"));
        assert_eq!(runner.values.get("door").cloned(), copied);
        assert_eq!(runner.values.get("lamp").cloned(), object(&world, lamp));
        drop(runner);

        // Two doors with one id: which of the copies is meant is not known.
        let twin = spawn_named(&mut world, "Twin");
        set_parent(&mut world, twin, room);
        let id = world.get::<&EntityGuid>(door).unwrap().0;
        world.insert_one(twin, EntityGuid(id)).unwrap();
        let spawned = paste(&mut world, room);
        let copy = |e: &&Entity| world.satisfies::<&GraphRunner>(**e) == Ok(true);
        let button = *spawned.iter().find(copy).unwrap();
        let runner = world.get::<&GraphRunner>(button).unwrap();
        assert_eq!(runner.values.get("door").cloned(), object(&world, door));
    }

    #[test]
    fn paste_remaps_intra_subtree_parent_guids() {
        let mut world = World::new();
        let parent = spawn_named(&mut world, "Parent");
        let child = spawn_named(&mut world, "Child");
        set_parent(&mut world, child, parent);
        let old_parent_guid = guid_of(&world, parent);

        let data = serialize_subtree(&engine(), &world, parent);
        assert_eq!(data.len(), 2);
        assert_eq!(
            parent_guid_of(&data, "Child").as_deref(),
            Some(old_parent_guid.as_str())
        );

        let spawned = paste(&mut world, parent);
        assert_eq!(spawned.len(), 2);

        // Fresh GUIDs, and the pasted child is parented to the pasted copy.
        let new_parent_guid = guid_of(&world, spawned[0]);
        assert_ne!(new_parent_guid, old_parent_guid);
        assert_ne!(guid_of(&world, spawned[1]), guid_of(&world, child));
        assert_eq!(world.get::<&Parent>(spawned[1]).unwrap().0, spawned[0]);

        // Re-serializing the pasted subtree records the NEW parent GUID.
        let pasted = serialize_subtree(&engine(), &world, spawned[0]);
        assert_eq!(
            parent_guid_of(&pasted, "Child").as_deref(),
            Some(new_parent_guid.as_str())
        );
    }
}
