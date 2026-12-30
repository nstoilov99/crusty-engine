//! What a scene has for the editor only: the folders of the outliner, what is hidden and what is
//! locked. The game does not look at it, and a package does not have it.
//!
//! All of it is by id, so it outlives entities that come back as other ones: with an undo, with
//! Stop, or with another version of their prefab.

use hecs::World;
use schema::{Is, Node, Writer};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

use super::instance::Instance;
use super::scene_format::{parse_id, text_field};
use crate::engine::ecs::guid::ids_in;

/// The field of the file that has it.
pub(super) const FIELD: &str = "editor";

/// A folder has entities from the top of the tree in it, and other folders.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Folder {
    pub name: String,
    /// The folder that this one is in.
    pub parent: Option<Uuid>,
}

/// A mark on an entity or a folder. It holds for all that is under it, too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    /// Not drawn in the editor.
    Hidden,
    /// Not selected by a click in the picture.
    Locked,
}

/// One thing about one id, as [`EditorData::set`] makes it.
#[derive(Debug, Clone, PartialEq)]
pub enum Sort {
    Flag(Flag, Uuid, bool),
    /// `None`: there is no such folder.
    Folder(Uuid, Option<Folder>),
    /// The folder that an entity is in.
    Inside(Uuid, Option<Uuid>),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct EditorData {
    folders: BTreeMap<Uuid, Folder>,
    /// The folder of an entity.
    inside: BTreeMap<Uuid, Uuid>,
    hidden: BTreeSet<Uuid>,
    locked: BTreeSet<Uuid>,
}

impl EditorData {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn folders(&self) -> &BTreeMap<Uuid, Folder> {
        &self.folders
    }

    /// The folder of `entity`, if there is one with that id.
    pub fn folder_of(&self, entity: Uuid) -> Option<Uuid> {
        let folder = self.inside.get(&entity).copied();
        folder.filter(|it| self.folders.contains_key(it))
    }

    /// `folder`, the one that it is in, and so on.
    pub fn way_up(&self, folder: Option<Uuid>) -> impl Iterator<Item = Uuid> + '_ {
        let next = |it: &Uuid| self.folders.get(it).and_then(|folder| folder.parent);
        std::iter::successors(folder.filter(|it| self.folders.contains_key(it)), next)
    }

    /// Whether it is marked itself.
    pub fn has(&self, flag: Flag, id: Uuid) -> bool {
        self.flagged(flag).contains(&id)
    }

    /// Whether a folder is marked, or one that it is in.
    pub fn is_folder(&self, flag: Flag, folder: Option<Uuid>) -> bool {
        self.way_up(folder).any(|it| self.has(flag, it))
    }

    pub fn flagged(&self, flag: Flag) -> &BTreeSet<Uuid> {
        match flag {
            Flag::Hidden => &self.hidden,
            Flag::Locked => &self.locked,
        }
    }

    /// Whether `folder` can be in `parent`.
    pub fn can_be_in(&self, folder: Uuid, parent: Option<Uuid>) -> bool {
        !self.way_up(parent).any(|it| it == folder)
    }

    /// Returns what puts it back.
    pub fn set(&mut self, new: Sort) -> Sort {
        match new {
            Sort::Flag(flag, id, on) => {
                let marked = match flag {
                    Flag::Hidden => &mut self.hidden,
                    Flag::Locked => &mut self.locked,
                };
                let changed = match on {
                    true => marked.insert(id),
                    false => marked.remove(&id),
                };
                Sort::Flag(flag, id, on != changed)
            }
            Sort::Folder(id, folder) => {
                let old = match folder {
                    Some(folder) => self.folders.insert(id, folder),
                    None => self.folders.remove(&id),
                };
                Sort::Folder(id, old)
            }
            Sort::Inside(id, folder) => {
                let old = match folder {
                    Some(folder) => self.inside.insert(id, folder),
                    None => self.inside.remove(&id),
                };
                Sort::Inside(id, old)
            }
        }
    }

    pub fn show_all(&mut self) {
        self.hidden.clear();
    }

    /// Of ids that are other ones from now on.
    pub fn change_ids(&mut self, new: impl Fn(Uuid) -> Option<Uuid>) {
        let to = |id: Uuid| new(id).unwrap_or(id);
        for marked in [&mut self.hidden, &mut self.locked] {
            *marked = std::mem::take(marked).into_iter().map(to).collect();
        }
        let inside = std::mem::take(&mut self.inside).into_iter();
        self.inside = inside.map(|(id, folder)| (to(id), folder)).collect();
    }

    /// Without what is about entities that are gone. While a prefab is missing, nobody knows
    /// which of them are.
    pub(super) fn of_file(&self, world: &World) -> Self {
        let mut data = self.clone();
        let mut instances = world.query::<&Instance>();
        if data.is_empty() || instances.iter().any(|(_, it)| it.base.is_none()) {
            return data;
        }
        let ids = ids_in(world);
        let is_there = |id: &Uuid| ids.contains(id) || self.folders.contains_key(id);
        data.hidden.retain(is_there);
        data.locked.retain(is_there);
        data.inside.retain(|id, _| ids.contains(id));
        data
    }
}

/// What a folder has in the file.
const FOLDER: [&str; 4] = ["id", "name", "parent", "entities"];

fn as_id(node: &Node) -> Option<Uuid> {
    parse_id(node.as_text()?)
}

fn items<'n, 'a>(node: &'n Node<'a>) -> &'n [Node<'a>] {
    match &node.is {
        Is::Items { name: None, items } => items,
        _ => &[],
    }
}

fn ids(node: &Node) -> impl Iterator<Item = Uuid> {
    let ids: Vec<_> = items(node).iter().filter_map(as_id).collect();
    ids.into_iter()
}

/// In lines of their own, so that a change of one is one line in Git.
fn write_ids<'a>(writer: &mut Writer, key: &str, ids: impl Iterator<Item = &'a Uuid>) {
    let mut ids = ids.peekable();
    if ids.peek().is_none() {
        return;
    }
    writer.field(key);
    writer.open('[');
    for id in ids {
        writer.item();
        writer.text(&id.to_string());
        writer.end_line();
    }
    writer.close(']');
    writer.end_line();
}

impl EditorData {
    /// Of the whole `file`. What cannot be read is left out and told: no scene is lost for its
    /// folders.
    pub(super) fn read(file: &Node, messages: &mut Vec<String>) -> Self {
        let mut data = Self::default();
        let Some(node) = file.field(FIELD) else {
            return data;
        };
        let Is::Fields { fields, .. } = &node.is else {
            messages.push(format!(
                "'{FIELD}' cannot be read: it is gone when this is saved"
            ));
            return data;
        };
        for (key, value) in fields {
            match &**key {
                "folders" => {
                    for node in items(value) {
                        data.read_folder(node, messages);
                    }
                }
                "hidden" => data.hidden = ids(value).collect(),
                "locked" => data.locked = ids(value).collect(),
                _ => messages.push(format!(
                    "'{FIELD}' has '{key}', which this engine does not know: it is gone when this \
                     is saved"
                )),
            }
        }
        // One that is in itself, or in one that is not there, is at the top.
        for id in data.folders.keys().copied().collect::<Vec<_>>() {
            let mut above = data.folders[&id].parent;
            let mut left = data.folders.len();
            while let Some(folder) = above.and_then(|it| data.folders.get(&it)) {
                if above == Some(id) || left == 0 {
                    break;
                }
                left -= 1;
                above = folder.parent;
            }
            if above.is_some() {
                data.folders.entry(id).or_default().parent = None;
            }
        }
        data
    }

    fn read_folder(&mut self, node: &Node, messages: &mut Vec<String>) {
        let id = node.field(FOLDER[0]).and_then(as_id);
        let name = node.field(FOLDER[1]).and_then(Node::as_text);
        let (Some(folder), Some(name)) = (id, name) else {
            messages.push("a folder without its id or its name is left out".into());
            return;
        };
        if self.folders.contains_key(&folder) {
            messages.push(format!(
                "the folder '{name}' has the id of another one and is left out"
            ));
            return;
        }
        let parent = node.field(FOLDER[2]).and_then(as_id);
        let name = name.to_string();
        self.folders.insert(folder, Folder { name, parent });
        for entity in node.field(FOLDER[3]).into_iter().flat_map(ids) {
            self.inside.entry(entity).or_insert(folder);
        }
    }

    pub(super) fn write(&self, writer: &mut Writer) {
        if self.is_empty() {
            return;
        }
        writer.field(FIELD);
        writer.open('(');
        if !self.folders.is_empty() {
            writer.field("folders");
            writer.open('[');
            for (id, folder) in &self.folders {
                writer.item();
                writer.open('(');
                text_field(writer, FOLDER[0], &id.to_string());
                text_field(writer, FOLDER[1], &folder.name);
                if let Some(parent) = folder.parent.filter(|it| self.folders.contains_key(it)) {
                    text_field(writer, FOLDER[2], &parent.to_string());
                }
                let entities = self.inside.iter().filter(|(_, it)| *it == id);
                write_ids(writer, FOLDER[3], entities.map(|(entity, _)| entity));
                writer.close(')');
                writer.end_line();
            }
            writer.close(']');
            writer.end_line();
        }
        write_ids(writer, "hidden", self.hidden.iter());
        write_ids(writer, "locked", self.locked.iter());
        writer.close(')');
        writer.end_line();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id_of(number: u128) -> Uuid {
        Uuid::from_u128(number)
    }

    fn folder(name: &str, parent: Option<u128>) -> Folder {
        Folder {
            name: name.into(),
            parent: parent.map(id_of),
        }
    }

    fn written(data: &EditorData) -> String {
        let mut writer = Writer::new();
        writer.open('(');
        data.write(&mut writer);
        writer.close(')');
        writer.finish()
    }

    fn read(text: &str) -> (EditorData, Vec<String>) {
        let mut messages = Vec::new();
        let node = Node::parse(text).expect("RON");
        (EditorData::read(&node, &mut messages), messages)
    }

    #[test]
    fn it_is_read_as_it_was_written_and_put_back_by_what_set_returns() {
        let mut data = EditorData::default();
        assert_eq!(written(&data), "()");
        let steps = [
            Sort::Folder(id_of(1), Some(folder("Lights \"new\"", None))),
            Sort::Folder(id_of(2), Some(folder("Street", Some(1)))),
            Sort::Inside(id_of(7), Some(id_of(2))),
            Sort::Inside(id_of(6), Some(id_of(2))),
            Sort::Flag(Flag::Hidden, id_of(1), true),
            Sort::Flag(Flag::Locked, id_of(6), true),
            // Nothing new.
            Sort::Flag(Flag::Locked, id_of(6), true),
            Sort::Folder(id_of(2), Some(folder("Road", Some(1)))),
        ];
        let mut back = Vec::new();
        for step in steps {
            let before = data.clone();
            let undo = data.set(step);
            let mut again = data.clone();
            again.set(undo.clone());
            assert_eq!(again, before);
            back.push(undo);
        }
        assert_eq!(data.folder_of(id_of(7)), Some(id_of(2)));
        assert!(data.is_folder(Flag::Hidden, Some(id_of(2))));
        assert!(!data.is_folder(Flag::Locked, Some(id_of(2))));
        assert!(!data.can_be_in(id_of(1), Some(id_of(2))) && data.can_be_in(id_of(2), None));

        let text = written(&data);
        assert_eq!(read(&text), (data.clone(), Vec::new()));
        assert_eq!(written(&read(&text).0), text);
        for undo in back.into_iter().rev() {
            data.set(undo);
        }
        assert!(data.is_empty());
    }

    #[test]
    fn a_bad_one_costs_no_scene() {
        let [a, b, c] = [1, 2, 3].map(id_of);
        let text = format!(
            "(editor: (folders: [
                (id: \"{a}\", name: \"A\", parent: \"{b}\", entities: [\"{c}\", \"x\", 5]),
                (id: \"{b}\", name: \"B\", parent: \"{a}\", entities: [\"{c}\"]),
                (id: \"{b}\", name: \"twice\"),
                (name: \"no id\"),
            ], hidden: 5, later: ()))"
        );
        let (data, messages) = read(&text);
        assert_eq!(messages.len(), 3, "{messages:?}");
        assert_eq!(data.folders().len(), 2);
        // The circle is open at one place.
        let tops = data.folders().values().filter(|it| it.parent.is_none());
        assert_eq!(tops.count(), 1);
        assert_eq!(data.folder_of(c), Some(a), "the first one that has it");
        assert_eq!(read("(editor: 5)").1.len(), 1);
        assert_eq!(read("()"), (EditorData::default(), Vec::new()));
    }
}
