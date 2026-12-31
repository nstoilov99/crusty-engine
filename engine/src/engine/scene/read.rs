//! From the bytes of a scene file to entities that all have an id and a known
//! parent. No world is touched, so a file that is refused changes nothing.

use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use super::instance::Instance;
use super::links::{resolve_links_in, ReadFile};
use super::scene_format::{parse_id, EntityData, Prefab, SceneFile};
use crate::engine::assets::asset_source::{clean, AssetFiles};
use crate::engine::ecs::ComponentRegistry;

/// Where an entity of a file hangs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParentInFile {
    /// It names none.
    Root,
    /// Its place in the file.
    Entity(usize),
    /// It names one that is not there.
    Missing,
    /// It names something that a prefab lost, or that is not in its file. The place of what has
    /// it now: the instance, or the root of the prefab.
    Lost(usize),
}

/// A scene file that can be spawned.
#[derive(Debug)]
pub struct ReadScene {
    /// Every entity has an id, and no two have the same. No one is a link.
    pub file: SceneFile,
    /// Of each entity.
    pub parents: Vec<ParentInFile>,
    /// What the user should know of the file.
    pub messages: Vec<String>,
    /// Of those, the prefabs that could not be read.
    pub missing: Vec<String>,
    /// In the editor, what the world is to know of the instances: by the id of the root.
    pub instances: Vec<(Uuid, Instance)>,
}

/// Reads the scene at `path`, text or binary, relative to the content folder: the ids
/// of entities that have none in the file come from it. Empty for a text that is
/// of no file. The prefabs come from the files of the game.
pub fn read_scene(
    registry: &ComponentRegistry,
    file: impl AsRef<[u8]>,
    path: &str,
) -> Result<ReadScene, String> {
    let files = AssetFiles::game();
    read_scene_with(registry, file, path, &mut |path| files.read_bytes(path))
}

/// As [`read_scene`], with the prefabs from `read`.
pub fn read_scene_with(
    registry: &ComponentRegistry,
    file: impl AsRef<[u8]>,
    path: &str,
    read: &mut ReadFile,
) -> Result<ReadScene, String> {
    let mut messages = Vec::new();
    let mut file = SceneFile::parse(registry, file, &mut messages)?;
    give_ids(&mut file.entities, path, &mut messages);
    // Without its path: no prefab can contain a scene.
    with_links(registry, file, "", read, messages)
}

/// As [`read_scene_with`], but the prefab at `path`, as a scene of its own with one root.
/// What says that it is below something that is not there is below the root.
pub fn read_prefab_with(
    registry: &ComponentRegistry,
    file: impl AsRef<[u8]>,
    path: &str,
    read: &mut ReadFile,
) -> Result<ReadScene, String> {
    let mut messages = Vec::new();
    let prefab = Prefab::parse(registry, file, &mut messages)?;
    let (name, mut entities, editor) = (prefab.name, prefab.entities, prefab.editor);
    give_ids(&mut entities, path, &mut messages);
    let file = SceneFile {
        name,
        entities,
        editor,
    };
    let mut scene = with_links(registry, file, path, read, messages)?;
    all_below_the_first(&scene.file.entities, &mut scene.parents)?;
    Ok(scene)
}

/// An error if they cannot be a prefab because of what is below what.
#[cfg(feature = "asset-disk")]
pub(super) fn check_tree(entities: &[EntityData]) -> Result<(), String> {
    let mut parents = find_parents(entities, &mut Vec::new());
    refuse_circles(entities, &parents)?;
    all_below_the_first(entities, &mut parents)
}

/// An error unless the first of `entities` is the one root, which gets what says that it is
/// below something that is not there.
pub(super) fn all_below_the_first(
    entities: &[EntityData],
    parents: &mut [ParentInFile],
) -> Result<(), String> {
    let others = match parents.split_first_mut() {
        None => return Err("there is no entity in it".into()),
        Some((ParentInFile::Root, others)) => others,
        Some(_) => return Err("its first entity is not the root".into()),
    };
    for (parent, entity) in others.iter_mut().zip(&entities[1..]) {
        match parent {
            ParentInFile::Root => {
                return Err(format!("'{}' is not below the root", entity.name));
            }
            ParentInFile::Missing => *parent = ParentInFile::Lost(0),
            ParentInFile::Entity(_) | ParentInFile::Lost(_) => {}
        }
    }
    Ok(())
}

fn with_links(
    registry: &ComponentRegistry,
    mut file: SceneFile,
    path: &str,
    read: &mut ReadFile,
    mut messages: Vec<String>,
) -> Result<ReadScene, String> {
    let (mut missing, mut instances) = (Vec::new(), Vec::new());
    if file.entities.iter().any(|entity| entity.link.is_some()) {
        let resolved = resolve_links_in(registry, path, file.entities, read, &mut messages)?;
        (file.entities, missing) = (resolved.entities, resolved.missing);
        instances = resolved.instances;
        messages.extend(missing.iter().cloned());
    }
    let parents = find_parents(&file.entities, &mut messages);
    refuse_circles(&file.entities, &parents)?;
    Ok(ReadScene {
        file,
        parents,
        messages,
        missing,
        instances,
    })
}

/// The id of an entity that has none in its file. From the file's path and the
/// place in it, so that every program that reads the file finds the same.
/// `again` is for when another entity has that id.
fn computed_id(path: &str, place: usize, again: usize) -> Uuid {
    let path = clean(path);
    Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!("{path}#{place}#{again}").as_bytes(),
    )
}

pub(super) fn give_ids(entities: &mut [EntityData], path: &str, messages: &mut Vec<String>) {
    let mut taken: HashSet<Uuid> = entities.iter().filter_map(EntityData::id).collect();
    let mut first: HashMap<Uuid, String> = HashMap::new();
    for (place, entity) in entities.iter_mut().enumerate() {
        if let Some(id) = entity.id() {
            let Some(other) = first.get(&id) else {
                first.insert(id, entity.name.clone());
                continue;
            };
            messages.push(format!(
                "'{other}' and '{}' have the same id: what belongs to it stays with '{other}', and '{}' gets another",
                entity.name, entity.name
            ));
        }
        let ids = (0..).map(|again| computed_id(path, place, again));
        for id in ids {
            if taken.insert(id) {
                entity.guid = Some(id.to_string());
                break;
            }
        }
    }
}

pub(super) fn find_parents(
    entities: &[EntityData],
    messages: &mut Vec<String>,
) -> Vec<ParentInFile> {
    let mut by_id = HashMap::new();
    let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
    for (place, entity) in entities.iter().enumerate() {
        by_id.insert(entity.id(), place);
        by_name.entry(&entity.name).or_default().push(place);
    }
    let mut find = |entity: &EntityData| {
        let Some(parent) = &entity.parent else {
            return ParentInFile::Root;
        };
        let name = parent.name.as_str();
        let found = match &parent.guid {
            Some(id) => parse_id(id).and_then(|id| by_id.get(&Some(id)).copied()),
            // From before entities had ids.
            None => match by_name.get(name).map(Vec::as_slice) {
                Some([one]) => Some(*one),
                _ => None,
            },
        };
        if let Some(place) = found {
            return ParentInFile::Entity(place);
        }
        messages.push(format!(
            "the parent of '{}', '{name}', is not in the scene",
            entity.name
        ));
        let instance = parent.instance.as_deref().and_then(parse_id);
        let instance = instance.and_then(|id| by_id.get(&Some(id)));
        instance.map_or(ParentInFile::Missing, |place| ParentInFile::Lost(*place))
    };
    entities.iter().map(&mut find).collect()
}

pub(super) fn refuse_circles(
    entities: &[EntityData],
    parents: &[ParentInFile],
) -> Result<(), String> {
    // The walk that has been at an entity: one that meets itself is in a circle.
    let mut seen_by = vec![usize::MAX; parents.len()];
    for start in 0..parents.len() {
        let mut at = start;
        while seen_by[at] == usize::MAX {
            seen_by[at] = start;
            let (ParentInFile::Entity(parent) | ParentInFile::Lost(parent)) = parents[at] else {
                break;
            };
            at = parent;
            if seen_by[at] == start {
                return Err(format!("'{}' is a parent of itself", entities[at].name));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::scene_format::FileVersion;
    use super::*;

    fn scene(version: &str, entities: &str) -> String {
        format!(r#"(version: {version}, name: "s", entities: [{entities}])"#)
    }

    fn read_scene(text: &str, path: &str) -> Result<ReadScene, String> {
        super::read_scene(&ComponentRegistry::engine(), text, path)
    }

    fn ids(read: &ReadScene) -> Vec<&str> {
        let ids = read.file.entities.iter().map(|e| e.guid.as_deref());
        ids.map(|id| id.expect("every entity has one")).collect()
    }

    const A: &str = "11111111-1111-4111-8111-111111111111";
    const B: &str = "22222222-2222-4222-8222-222222222222";

    #[test]
    fn a_newer_file_is_refused_before_it_is_read() {
        let unknown = r#"(name: "a", parts: [(type: "FromTheFuture", x: Some(1))])"#;
        let next = FileVersion::CURRENT.0 + 1;
        for version in [next.to_string(), "10".into(), "\"10.0\"".into()] {
            let error = read_scene(&scene(&version, unknown), "a").expect_err("refused");
            assert!(error.contains("newer"), "{error}");
        }
        for version in ["1", "\"1.0\""] {
            assert!(read_scene(&scene(version, ""), "a").is_ok(), "{version}");
            let named = format!("SceneFile{}", scene(version, ""));
            assert!(read_scene(&named, "a").is_ok(), "{version}");
            let error = read_scene(&scene(version, unknown), "a").expect_err("unknown");
            assert!(!error.contains("newer"), "{error}");
        }
        for version in ["\"new\"", "\"1.9\"", "\"1.x\"", "-1", "1.0"] {
            assert!(read_scene(&scene(version, ""), "a").is_err(), "{version}");
        }
    }

    #[test]
    fn an_entity_without_an_id_gets_the_same_one_everywhere() {
        let text = scene(
            "1",
            r#"(name: "a", components: []), (name: "b", components: [])"#,
        );
        let read = read_scene(&text, "scenes/s.scene").expect("read");
        let (one, two) = (ids(&read)[0], ids(&read)[1]);
        assert_ne!(one, two);
        // It must not change: scenes refer to such ids.
        assert_eq!(one, "b1b89217-281e-50be-af7b-a83f5b183ba3");
        let same = read_scene(&text, "scenes\\..\\scenes\\s.scene").expect("read");
        assert_eq!(ids(&same), [one, two]);
        let other = read_scene(&text, "scenes/other.scene").expect("read");
        assert_ne!(ids(&other)[0], one);

        // One that an entity has already is not given again.
        let taken = format!(
            r#"(name: "new", components: []), (name: "a", guid: Some("{one}"), components: [])"#
        );
        let read = read_scene(&scene("1", &taken), "scenes/s.scene").expect("read");
        assert_eq!(ids(&read)[1], one);
        assert_ne!(ids(&read)[0], one);
        assert!(read.messages.is_empty());
    }

    #[test]
    fn of_two_with_one_id_the_first_keeps_it() {
        let child = format!(
            r#"(name: "child", guid: Some("{B}"), components: [(type: "Parent", parent_name: "second", parent_guid: Some("{A}"))])"#
        );
        let twins = format!(
            r#"(name: "first", guid: Some("{A}"), components: []), (name: "second", guid: Some("{A}"), components: [])"#
        );
        let read = read_scene(&scene("1", &format!("{twins}, {child}")), "s").expect("read");
        assert_eq!((ids(&read)[0], ids(&read)[2]), (A, B));
        assert_ne!(ids(&read)[1], A);
        assert_eq!(read.parents[2], ParentInFile::Entity(0));
        assert_eq!(read.messages.len(), 1);
    }

    #[test]
    fn a_name_finds_a_parent_only_where_there_is_no_doubt() {
        let named = |name: &str, parent: &str| {
            format!(r#"(name: "{name}", components: [(type: "Parent", {parent})])"#)
        };
        let entities = [
            r#"(name: "one", components: [])"#.to_string(),
            r#"(name: "two", components: [])"#.to_string(),
            r#"(name: "two", components: [])"#.to_string(),
            named("a", r#"parent_name: "one""#),
            named("b", r#"parent_name: "two""#),
            named(
                "c",
                &format!(r#"parent_name: "one", parent_guid: Some("{B}")"#),
            ),
            named("d", r#"parent_name: "one", parent_guid: Some("broken")"#),
        ];
        let read = read_scene(&scene("1", &entities.join(",")), "s").expect("read");
        use ParentInFile::*;
        let expected = [Root, Root, Root, Entity(0), Missing, Missing, Missing];
        assert_eq!(read.parents, expected);
        assert_eq!(read.messages.len(), 3);
    }

    #[test]
    fn a_circle_of_parents_is_refused() {
        let child = |name: &str, of: &str| {
            format!(r#"(name: "{name}", components: [(type: "Parent", parent_name: "{of}")])"#)
        };
        for circle in [
            vec![child("a", "a")],
            vec![child("out", "a"), child("a", "b"), child("b", "a")],
        ] {
            let error = read_scene(&scene("1", &circle.join(",")), "s").expect_err("a circle");
            assert!(error.contains("parent of itself"), "{error}");
        }
        let chain = [child("c", "b"), child("b", "a"), child("a", "gone")].join(",");
        assert!(read_scene(&scene("1", &chain), "s").is_ok());
    }
}
