//! From the text of a scene file to entities that all have an id and a known
//! parent. No world is touched, so a file that is refused changes nothing.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;

use super::scene_format::{ComponentData, EntityData, SceneFile};
use crate::engine::assets::asset_source::normalize_content_path;

/// The version of a scene or prefab file, a whole number. Older files have
/// "1.0", which is 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileVersion(pub u32);

impl FileVersion {
    /// What this build writes, and the newest that it reads.
    pub const CURRENT: Self = Self(1);

    /// An error if `text` is from a newer build. Nothing else of it is read: a
    /// newer file may have what this build has no name for.
    pub fn check(text: &str) -> Result<(), String> {
        // A file may name its struct, and then with the right name only.
        #[derive(Deserialize)]
        #[serde(rename = "SceneFile")]
        struct OfScene {
            #[serde(default)]
            version: FileVersion,
        }
        #[derive(Deserialize)]
        #[serde(rename = "Prefab")]
        struct OfPrefab {
            #[serde(default)]
            version: FileVersion,
        }
        let version = ron::from_str(text)
            .map(|OfScene { version }| version)
            .or_else(|error| match ron::from_str(text) {
                Ok(OfPrefab { version }) => Ok(version),
                Err(_) => Err(error.to_string()),
            })?;
        let (Self(found), Self(known)) = (version, Self::CURRENT);
        if found > known {
            return Err(format!(
                "it was saved by a newer engine: it has version {found}, and this one reads up to {known}"
            ));
        }
        Ok(())
    }
}

impl Default for FileVersion {
    fn default() -> Self {
        Self::CURRENT
    }
}

impl Serialize for FileVersion {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for FileVersion {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl serde::de::Visitor<'_> for Visitor {
            type Value = FileVersion;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a version, like 1")
            }

            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<FileVersion, E> {
                // One that does not fit is newer, whatever it is.
                Ok(FileVersion(u32::try_from(v).unwrap_or(u32::MAX)))
            }

            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<FileVersion, E> {
                // "1.0" is what the first files have.
                let whole = v.strip_suffix(".0").unwrap_or(v);
                let unread = |_| E::invalid_value(serde::de::Unexpected::Str(v), &self);
                whole.parse().map(FileVersion).map_err(unread)
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

/// Where an entity of a file hangs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParentInFile {
    /// It names none.
    Root,
    /// Its place in the file.
    Entity(usize),
    /// It names one that is not there.
    Missing,
}

/// A scene file that can be spawned.
#[derive(Debug)]
pub struct ReadScene {
    /// Every entity has an id, and no two have the same.
    pub file: SceneFile,
    /// Of each entity.
    pub parents: Vec<ParentInFile>,
    /// What the user should know of the file.
    pub messages: Vec<String>,
}

/// Reads the text of the scene at `path`, relative to the content folder: the ids
/// of entities that have none in the text come from it. Empty for a text that is
/// of no file.
pub fn read_scene(text: &str, path: &str) -> Result<ReadScene, String> {
    FileVersion::check(text)?;
    let mut file: SceneFile = ron::from_str(text).map_err(|e| e.to_string())?;
    let mut messages = Vec::new();
    give_ids(&mut file.entities, path, &mut messages);
    let parents = find_parents(&file.entities, &mut messages);
    refuse_circles(&file.entities, &parents)?;
    Ok(ReadScene {
        file,
        parents,
        messages,
    })
}

/// The id of an entity that has none in its file. From the file's path and the
/// place in it, so that every program that reads the file finds the same.
/// `again` is for when another entity has that id.
fn computed_id(path: &str, place: usize, again: usize) -> Uuid {
    let path = normalize_content_path(path);
    Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!("{path}#{place}#{again}").as_bytes(),
    )
}

fn give_ids(entities: &mut [EntityData], path: &str, messages: &mut Vec<String>) {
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

fn find_parents(entities: &[EntityData], messages: &mut Vec<String>) -> Vec<ParentInFile> {
    let mut by_id = HashMap::new();
    let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
    for (place, entity) in entities.iter().enumerate() {
        by_id.insert(entity.id(), place);
        by_name.entry(&entity.name).or_default().push(place);
    }
    let mut find = |entity: &EntityData| {
        let Some((name, id)) = parent_of(entity) else {
            return ParentInFile::Root;
        };
        let found = match id {
            Some(id) => parse_id(id).and_then(|id| by_id.get(&Some(id)).copied()),
            // From before entities had ids.
            None => match by_name.get(name).map(Vec::as_slice) {
                Some([one]) => Some(*one),
                _ => None,
            },
        };
        found.map_or_else(
            || {
                messages.push(format!(
                    "the parent of '{}', '{name}', is not in the scene",
                    entity.name
                ));
                ParentInFile::Missing
            },
            ParentInFile::Entity,
        )
    };
    entities.iter().map(&mut find).collect()
}

/// The nil id is nobody's: a lost parent without an id is written with it.
pub(super) fn parse_id(id: &str) -> Option<Uuid> {
    Uuid::parse_str(id).ok().filter(|id| !id.is_nil())
}

/// The name and the id by which the entity names its parent.
pub(super) fn parent_of(entity: &EntityData) -> Option<(&str, Option<&str>)> {
    entity.components.iter().find_map(|component| {
        let ComponentData::Parent {
            parent_name,
            parent_guid,
        } = component
        else {
            return None;
        };
        Some((parent_name.as_str(), parent_guid.as_deref()))
    })
}

fn refuse_circles(entities: &[EntityData], parents: &[ParentInFile]) -> Result<(), String> {
    // The walk that has been at an entity: one that meets itself is in a circle.
    let mut seen_by = vec![usize::MAX; parents.len()];
    for start in 0..parents.len() {
        let mut at = start;
        while seen_by[at] == usize::MAX {
            seen_by[at] = start;
            let ParentInFile::Entity(parent) = parents[at] else {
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
    use super::*;

    fn scene(version: &str, entities: &str) -> String {
        format!(r#"(version: {version}, name: "s", entities: [{entities}])"#)
    }

    fn ids(read: &ReadScene) -> Vec<&str> {
        let ids = read.file.entities.iter().map(|e| e.guid.as_deref());
        ids.map(|id| id.expect("every entity has one")).collect()
    }

    const A: &str = "11111111-1111-4111-8111-111111111111";
    const B: &str = "22222222-2222-4222-8222-222222222222";

    #[test]
    fn a_newer_file_is_refused_before_it_is_read() {
        let unknown = r#"(name: "a", components: [(type: "FromTheFuture", x: Some(1))])"#;
        let next = FileVersion::CURRENT.0 + 1;
        for version in [next.to_string(), "10".into(), "\"10.0\"".into()] {
            let error = read_scene(&scene(&version, unknown), "a").expect_err("refused");
            assert!(error.contains("newer"), "{error}");
        }
        for version in ["1", "\"1.0\""] {
            assert!(read_scene(&scene(version, ""), "a").is_ok(), "{version}");
            for name in ["SceneFile", "Prefab"] {
                let named = format!("{name}{}", scene(version, ""));
                assert_eq!(FileVersion::check(&named), Ok(()));
            }
            let error = read_scene(&scene(version, unknown), "a").expect_err("unknown");
            assert!(!error.contains("newer"), "{error}");
        }
        for version in ["\"new\"", "\"1.9\"", "\"1.x\""] {
            assert!(read_scene(&scene(version, ""), "a").is_err(), "{version}");
        }
        assert_eq!(ron::to_string(&FileVersion::CURRENT).expect("text"), "1");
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
