//! What a scene has for the editor only: the folders of the outliner, what is hidden and what is
//! locked. The game does not look at it, and a package does not have it.
//!
//! All of it is by id, so it outlives entities that come back as other ones: with an undo, with
//! Stop, or with another version of their prefab.

use hecs::World;
use schema::{Fields, Is, Node, Writer};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

use super::instance::Instance;
use super::scene_format::{parse_id, read_unknown, text_field, write_unknown, Read};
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
pub enum OutlinerEdit {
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
    /// What this build does not know, as source text: beside the folders, in each of them, and
    /// at the top of the file.
    unknown: Fields,
    in_folders: BTreeMap<Uuid, Fields>,
    in_file: Fields,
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
        let way = std::iter::successors(folder.filter(|it| self.folders.contains_key(it)), next);
        // No longer, even if something made a circle of them.
        way.take(self.folders.len())
    }

    /// Whether it is marked itself.
    pub fn has(&self, flag: Flag, id: Uuid) -> bool {
        self.flagged(flag).contains(&id)
    }

    /// Whether a folder is marked, or one that it is in.
    pub fn folder_has(&self, flag: Flag, folder: Option<Uuid>) -> bool {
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
        parent != Some(folder) && !self.way_up(parent).any(|it| it == folder)
    }

    /// Returns what puts it back.
    pub fn set(&mut self, new: OutlinerEdit) -> OutlinerEdit {
        match new {
            OutlinerEdit::Flag(flag, id, on) => {
                let marked = match flag {
                    Flag::Hidden => &mut self.hidden,
                    Flag::Locked => &mut self.locked,
                };
                let changed = match on {
                    true => marked.insert(id),
                    false => marked.remove(&id),
                };
                OutlinerEdit::Flag(flag, id, on != changed)
            }
            OutlinerEdit::Folder(id, folder) => {
                let old = match folder {
                    Some(folder) => self.folders.insert(id, folder),
                    None => self.folders.remove(&id),
                };
                OutlinerEdit::Folder(id, old)
            }
            OutlinerEdit::Inside(id, folder) => {
                let old = match folder {
                    Some(folder) => self.inside.insert(id, folder),
                    None => self.inside.remove(&id),
                };
                OutlinerEdit::Inside(id, old)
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

    /// Of a folder that has the id of an entity. What is marked by that id is the entity.
    pub fn change_folder_id(&mut self, old: Uuid, new: Uuid) {
        if let Some(folder) = self.folders.remove(&old) {
            self.folders.insert(new, folder);
        }
        if let Some(unknown) = self.in_folders.remove(&old) {
            self.in_folders.insert(new, unknown);
        }
        let parents = self.folders.values_mut().map(|it| &mut it.parent);
        let parents = parents.flatten();
        for folder in parents.chain(self.inside.values_mut()) {
            if *folder == old {
                *folder = new;
            }
        }
    }

    /// Without what is about entities that are gone. While a prefab is missing, nobody knows
    /// which of them are.
    pub(super) fn of_file(&self, world: &World) -> Self {
        let mut data = self.clone();
        let mut instances = world.query::<&Instance>();
        if data.is_empty() || instances.iter().any(|(_, it)| it.is_incomplete()) {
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
mod folder {
    pub const ID: &str = "id";
    pub const NAME: &str = "name";
    pub const PARENT: &str = "parent";
    pub const ENTITIES: &str = "entities";
    pub const ALL: [&str; 4] = [ID, NAME, PARENT, ENTITIES];
}

fn as_id(node: &Node) -> Option<Uuid> {
    parse_id(node.as_text()?)
}

fn items<'n, 'a>(key: &str, node: &'n Node<'a>, messages: &mut Vec<String>) -> &'n [Node<'a>] {
    match &node.is {
        Is::Items { name: None, items } => items,
        _ => {
            messages.push(format!(
                "'{key}' of '{FIELD}' is no list: it is gone when this is saved"
            ));
            &[]
        }
    }
}

fn ids(key: &str, node: &Node, messages: &mut Vec<String>) -> Vec<Uuid> {
    let all = items(key, node, messages);
    let ids: Vec<_> = all.iter().filter_map(as_id).collect();
    if ids.len() < all.len() {
        let count = all.len() - ids.len();
        messages.push(format!(
            "{count} in '{key}' of '{FIELD}' cannot be read as an id and is left out"
        ));
    }
    ids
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
    /// Of the whole `file`, which has `in_file` that this build does not know. What cannot be
    /// read is left out and told: no scene is lost for its folders.
    pub(super) fn read(file: &Node, in_file: Fields, messages: &mut Vec<String>) -> Read<Self> {
        let mut data = Self {
            in_file,
            ..Self::default()
        };
        let Some(node) = file.field(FIELD) else {
            return Ok(data);
        };
        let Is::Fields { fields, .. } = &node.is else {
            messages.push(format!(
                "'{FIELD}' cannot be read: it is gone when this is saved"
            ));
            return Ok(data);
        };
        let known = ["folders", "hidden", "locked"];
        data.unknown = read_unknown(node, &known, &format!("'{FIELD}'"), messages)?;
        for (key, value) in fields {
            match &**key {
                "folders" => {
                    for node in items(key, value, messages) {
                        data.read_folder(node, messages)?;
                    }
                }
                "hidden" => data.hidden.extend(ids(key, value, messages)),
                "locked" => data.locked.extend(ids(key, value, messages)),
                _ => {}
            }
        }
        // One that is in itself, or in one that is not there, is at the top.
        for id in data.folders.keys().copied().collect::<Vec<_>>() {
            let parent = data.folders[&id].parent;
            let is_there = parent.is_none_or(|it| data.folders.contains_key(&it));
            if is_there && data.can_be_in(id, parent) {
                continue;
            }
            if let Some(folder) = data.folders.get_mut(&id) {
                folder.parent = None;
                messages.push(format!(
                    "the folder '{}' is in itself or in one that is not there: it is at the top now",
                    folder.name
                ));
            }
        }
        Ok(data)
    }

    fn read_folder(&mut self, node: &Node, messages: &mut Vec<String>) -> Read<()> {
        let id = node.field(folder::ID).and_then(as_id);
        let name = node.field(folder::NAME).and_then(Node::as_text);
        let (Some(folder), Some(name)) = (id, name) else {
            messages.push("a folder without its id or its name is left out".into());
            return Ok(());
        };
        if self.folders.contains_key(&folder) {
            messages.push(format!(
                "the folder '{name}' has the id of another one and is left out"
            ));
            return Ok(());
        }
        let whose = format!("the folder '{name}'");
        let unknown = read_unknown(node, &folder::ALL, &whose, messages)?;
        if !unknown.is_empty() {
            self.in_folders.insert(folder, unknown);
        }
        let parent = node.field(folder::PARENT);
        if parent.is_some_and(|it| as_id(it).is_none()) {
            messages.push(format!(
                "the id of what the folder '{name}' is in cannot be read: it is at the top now"
            ));
        }
        let parent = parent.and_then(as_id);
        let name = name.to_string();
        self.folders.insert(folder, Folder { name, parent });
        if let Some(entities) = node.field(folder::ENTITIES) {
            for entity in ids(folder::ENTITIES, entities, messages) {
                self.inside.entry(entity).or_insert(folder);
            }
        }
        Ok(())
    }

    pub(super) fn write(&self, writer: &mut Writer) {
        write_unknown(writer, &self.in_file);
        let of_file = Self {
            in_file: self.in_file.clone(),
            in_folders: self.in_folders.clone(),
            ..Self::default()
        };
        if *self == of_file {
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
                text_field(writer, folder::ID, &id.to_string());
                text_field(writer, folder::NAME, &folder.name);
                if let Some(parent) = folder.parent.filter(|it| self.folders.contains_key(it)) {
                    text_field(writer, folder::PARENT, &parent.to_string());
                }
                let entities = self.inside.iter().filter(|(_, it)| *it == id);
                write_ids(writer, folder::ENTITIES, entities.map(|(entity, _)| entity));
                if let Some(unknown) = self.in_folders.get(id) {
                    write_unknown(writer, unknown);
                }
                writer.close(')');
                writer.end_line();
            }
            writer.close(']');
            writer.end_line();
        }
        write_ids(writer, "hidden", self.hidden.iter());
        write_ids(writer, "locked", self.locked.iter());
        write_unknown(writer, &self.unknown);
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
        (
            EditorData::read(&node, Fields::new(), &mut messages).expect("names"),
            messages,
        )
    }

    #[test]
    fn it_is_read_as_it_was_written_and_put_back_by_what_set_returns() {
        let mut data = EditorData::default();
        assert_eq!(written(&data), "()");
        let steps = [
            OutlinerEdit::Folder(id_of(1), Some(folder("Lights \"new\"", None))),
            OutlinerEdit::Folder(id_of(2), Some(folder("Street", Some(1)))),
            OutlinerEdit::Inside(id_of(7), Some(id_of(2))),
            OutlinerEdit::Inside(id_of(6), Some(id_of(2))),
            OutlinerEdit::Flag(Flag::Hidden, id_of(1), true),
            OutlinerEdit::Flag(Flag::Locked, id_of(6), true),
            // Nothing new.
            OutlinerEdit::Flag(Flag::Locked, id_of(6), true),
            OutlinerEdit::Folder(id_of(2), Some(folder("Road", Some(1)))),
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
        assert!(data.folder_has(Flag::Hidden, Some(id_of(2))));
        assert!(!data.folder_has(Flag::Locked, Some(id_of(2))));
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
    fn a_circle_of_folders_ends() {
        let mut data = EditorData::default();
        let [a, b] = [1, 2].map(id_of);
        assert!(!data.can_be_in(a, Some(a)), "not even before it is there");
        data.set(OutlinerEdit::Folder(a, Some(folder("a", Some(2)))));
        data.set(OutlinerEdit::Folder(b, Some(folder("b", Some(1)))));
        assert!(!data.folder_has(Flag::Hidden, Some(a)));
        assert!(!data.can_be_in(b, Some(a)));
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
        assert_eq!(messages.len(), 6, "{messages:?}");
        assert_eq!(data.folders().len(), 2);
        // The circle is open at one place.
        let tops = data.folders().values().filter(|it| it.parent.is_none());
        assert_eq!(tops.count(), 1);
        assert_eq!(data.folder_of(c), Some(a), "the first one that has it");
        assert_eq!(read("(editor: 5)").1.len(), 1);
        let (data, messages) = read(&format!("(editor: (locked: [\"{a}\", \"x\"], folders: 1))"));
        assert_eq!(messages.len(), 2, "{messages:?}");
        assert!(data.has(Flag::Locked, a), "what can be read is there");
        // Only what is directly in the missing one goes to the top.
        let text = format!(
            "(editor: (folders: [
                (id: \"{a}\", name: \"A\", parent: \"{b}\"),
                (id: \"{b}\", name: \"B\", parent: \"{c}\"),
            ]))"
        );
        let (data, messages) = read(&text);
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert_eq!([a, b].map(|it| data.folders()[&it].parent), [Some(b), None]);
        let text = format!("(editor: (folders: [(id: \"{a}\", name: \"A\", parent: \"x\")]))");
        let (data, messages) = read(&text);
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert_eq!(data.folders()[&a].parent, None);
        assert_eq!(read("()"), (EditorData::default(), Vec::new()));
    }
}
