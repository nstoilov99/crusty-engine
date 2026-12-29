//! The undo history of a scene.
//!
//! Each edit is a [`Command`] that works on the [`SceneDocument`] and can be taken
//! back. It holds ids and no entities: an undone delete, and Stop, bring the
//! same objects back as other entities.

use hecs::Entity;
use schema::{Schema, Value};
use std::collections::VecDeque;
use uuid::Uuid;

use super::document::{id_of, label, Place, SceneDocument};
use crate::engine::ecs::hierarchy::mark_transform_dirty;
use crate::engine::ecs::{Name, Transform};
use crate::engine::scene::scene_format::EntityData;
use crate::engine::scene::scene_serializer::{copy_of, serialize_subtree, spawn_subtree};

const GONE: &str = "the object is not in the scene any more";

/// An edit that can be undone. `apply` and `revert` look first whether they can
/// do all of it: one that fails has changed nothing. They give the ids of what
/// has come into the scene, which is then selected.
pub trait Command: Send + Sync {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String>;
    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String>;
    /// For the menu and the console.
    fn description(&self) -> &str;
}

/// What became of an edit, an undo or a redo.
#[derive(Debug)]
pub struct Done {
    pub description: String,
    /// What came into the scene.
    pub new: Vec<Uuid>,
}

/// The number of a state of the scene. No two states have the same.
type State = u64;

struct Entry {
    command: Box<dyn Command>,
    before: State,
    after: State,
}

impl Entry {
    fn done(&self, new: Vec<Uuid>) -> Done {
        let description = self.command.description().to_string();
        Done { description, new }
    }
}

/// Command history for undo/redo
pub struct CommandHistory {
    undo_stack: VecDeque<Entry>,
    redo_stack: Vec<Entry>,
    max_history: usize,
    state: State,
    saved: State,
    last_state: State,
    /// Not while the game runs: Stop takes back what is done then.
    recording: bool,
}

impl CommandHistory {
    pub fn new(max_history: usize) -> Self {
        Self {
            undo_stack: VecDeque::new(),
            redo_stack: Vec::new(),
            max_history,
            state: 0,
            saved: 0,
            last_state: 0,
            recording: true,
        }
    }

    fn new_state(&mut self) -> State {
        self.last_state += 1;
        self.last_state
    }

    /// Change the history cap; trims the oldest entries if over it.
    pub fn set_max_history(&mut self, max: usize) {
        self.max_history = max.max(1);
        self.trim();
    }

    fn trim(&mut self) {
        let over = self.undo_stack.len().saturating_sub(self.max_history);
        self.undo_stack.drain(..over);
    }

    /// While off, nothing enters the history, and nothing comes out of it.
    pub fn set_recording(&mut self, recording: bool) {
        self.recording = recording;
    }

    /// Does `command`, and keeps it to be undone.
    pub fn execute(
        &mut self,
        mut command: Box<dyn Command>,
        doc: &mut SceneDocument,
    ) -> Result<Done, String> {
        let new = command.apply(doc)?;
        let entry = Entry {
            command,
            before: self.state,
            after: self.last_state + 1,
        };
        let done = entry.done(new);
        if self.recording {
            self.state = self.new_state();
            self.undo_stack.push_back(entry);
            self.redo_stack.clear();
            self.trim();
        }
        Ok(done)
    }

    /// Nothing when there is nothing to undo.
    pub fn undo(&mut self, doc: &mut SceneDocument) -> Result<Option<Done>, String> {
        if !self.can_undo() {
            return Ok(None);
        }
        let Some(entry) = self.undo_stack.back_mut() else {
            return Ok(None);
        };
        let new = entry.command.revert(doc)?;
        let done = entry.done(new);
        self.state = entry.before;
        self.redo_stack.extend(self.undo_stack.pop_back());
        Ok(Some(done))
    }

    /// Nothing when there is nothing to redo.
    pub fn redo(&mut self, doc: &mut SceneDocument) -> Result<Option<Done>, String> {
        if !self.can_redo() {
            return Ok(None);
        }
        let Some(entry) = self.redo_stack.last_mut() else {
            return Ok(None);
        };
        let new = entry.command.apply(doc)?;
        let done = entry.done(new);
        self.state = entry.after;
        self.undo_stack.extend(self.redo_stack.pop());
        self.trim();
        Ok(Some(done))
    }

    /// Whether the scene has unsaved modifications.
    pub fn is_dirty(&self) -> bool {
        self.state != self.saved
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.state;
    }

    /// The scene was changed by something that cannot be undone. An undo does not
    /// take that back, so no state of the history is what it was, and what was
    /// undone does not fit any more. From here undo and redo lead back to what is
    /// there now, because a command keeps what it takes away.
    pub fn mark_dirty(&mut self) {
        if !self.recording {
            return;
        }
        self.redo_stack.clear();
        let mut state = self.last_state + 1;
        for entry in &mut self.undo_stack {
            entry.before = state;
            state += 1;
            entry.after = state;
        }
        self.last_state = state;
        self.state = state;
    }

    pub fn can_undo(&self) -> bool {
        self.recording && !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        self.recording && !self.redo_stack.is_empty()
    }

    pub fn undo_description(&self) -> Option<&str> {
        self.undo_stack.back().map(|e| e.command.description())
    }

    pub fn redo_description(&self) -> Option<&str> {
        self.redo_stack.last().map(|e| e.command.description())
    }

    /// For another scene, which is as its file.
    pub fn clear(&mut self) {
        *self = Self::new(self.max_history);
    }
}

impl Default for CommandHistory {
    fn default() -> Self {
        Self::new(100) // Default to 100 undo levels
    }
}

/// A move that was made already: the gizmo writes while it is dragged.
pub struct TransformCommand {
    id: Uuid,
    other: OtherTransform,
}

enum OtherTransform {
    /// Before it is in the history: what it had, and what it has now.
    Moved(Transform, Transform),
    /// What it has when it does not have the present one, with what nobody knows.
    Value(Value),
}

impl TransformCommand {
    pub fn new(id: Uuid, old: Transform, new: Transform) -> Self {
        let other = OtherTransform::Moved(old, new);
        Self { id, other }
    }

    fn swap(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        const WITHOUT: &str = "it has no Transform any more";
        let entity = doc.find(self.id).ok_or(GONE)?;
        let component = doc.registry.get(&Transform::describe().key);
        let component = component.ok_or(WITHOUT)?;
        // The Inspector writes without a command, so it is read each time.
        let mut had = component.read(doc.world, entity).ok_or(WITHOUT)?;
        match &self.other {
            OtherTransform::Moved(old, new) => {
                let set = |to: &Transform| {
                    if let Ok(mut placed) = doc.world.get::<&mut Transform>(entity) {
                        *placed = *to;
                    }
                };
                set(old);
                had = component.read(doc.world, entity).unwrap_or(had);
                set(new);
                doc.registry.settle(doc.world, entity);
            }
            OtherTransform::Value(value) => {
                component.insert(doc.world, entity, value);
            }
        }
        self.other = OtherTransform::Value(had);
        mark_transform_dirty(doc.world, entity);
        Ok(Vec::new())
    }
}

impl Command for TransformCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.swap(doc)
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.swap(doc)
    }

    fn description(&self) -> &str {
        "Transform Entity"
    }
}

pub struct RenameCommand {
    id: Uuid,
    /// What it has when it is not `name`.
    other: Option<Name>,
}

impl RenameCommand {
    pub fn new(id: Uuid, name: impl Into<String>) -> Self {
        let other = Some(Name::new(name));
        Self { id, other }
    }

    fn swap(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        let entity = doc.find(self.id).ok_or(GONE)?;
        let old = doc.world.remove_one::<Name>(entity).ok();
        if let Some(name) = std::mem::replace(&mut self.other, old) {
            let _ = doc.world.insert_one(entity, name);
        }
        Ok(Vec::new())
    }
}

impl Command for RenameCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.swap(doc)
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.swap(doc)
    }

    fn description(&self) -> &str {
        "Rename Entity"
    }
}

/// Another parent, or another place among the same siblings.
pub struct MoveCommand {
    id: Uuid,
    /// Where it goes next.
    other: Place,
}

impl MoveCommand {
    pub fn new(id: Uuid, to: Place) -> Self {
        Self { id, other: to }
    }

    fn swap(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        let entity = doc.find(self.id).ok_or(GONE)?;
        let old = doc.place_of(entity).ok_or(GONE)?;
        doc.check_place(Some(entity), &self.other)?;
        doc.put(entity, &std::mem::replace(&mut self.other, old));
        Ok(Vec::new())
    }
}

impl Command for MoveCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.swap(doc)
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.swap(doc)
    }

    fn description(&self) -> &str {
        "Move in Hierarchy"
    }
}

/// An entity and all under it, while it is not in the scene.
struct Subtree {
    id: Uuid,
    /// Where it goes when those before it in the list are not there.
    place: Place,
    data: Vec<EntityData>,
}

fn take_out(doc: &mut SceneDocument, subtrees: &mut [Subtree]) -> Result<Vec<Uuid>, String> {
    let find = |subtree: &Subtree| {
        let entity = doc.find(subtree.id)?;
        doc.place_of(entity).map(|_| entity)
    };
    let entities: Option<Vec<Entity>> = subtrees.iter().map(find).collect();
    for (subtree, entity) in subtrees.iter_mut().zip(entities.ok_or(GONE)?) {
        subtree.place = doc.place_of(entity).unwrap_or_default();
        subtree.data = serialize_subtree(doc.registry, doc.world, entity);
        doc.remove(entity);
    }
    Ok(Vec::new())
}

fn put_back(doc: &mut SceneDocument, subtrees: &[Subtree]) -> Result<Vec<Uuid>, String> {
    let there = doc.ids();
    for subtree in subtrees {
        doc.check_place(None, &subtree.place)?;
        let mut ids = subtree.data.iter().filter_map(EntityData::id);
        if ids.any(|id| there.contains(&id)) {
            return Err("an object with the same id is in the scene".into());
        }
    }
    for subtree in subtrees.iter().rev() {
        if let Some(entity) = spawn_subtree(doc.registry, doc.world, &subtree.data) {
            doc.put(entity, &subtree.place);
            mark_transform_dirty(doc.world, entity);
        }
    }
    Ok(subtrees.iter().map(|subtree| subtree.id).collect())
}

/// Takes entities, and what is under them, out of the scene. Cut is one, too: the
/// clipboard keeps what it has when that is undone.
pub struct DeleteCommand {
    subtrees: Vec<Subtree>,
    description: String,
}

impl DeleteCommand {
    /// None of `roots` may be under another one: [`SceneDocument::topmost`].
    pub fn new(doc: &SceneDocument, roots: &[Entity], verb: &str) -> Self {
        let id = |&root: &Entity| id_of(doc.world, root);
        let out = |id| Subtree {
            id,
            place: Place::default(),
            data: Vec::new(),
        };
        Self {
            subtrees: roots.iter().filter_map(id).map(out).collect(),
            description: doc.label(verb, roots),
        }
    }
}

impl Command for DeleteCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        take_out(doc, &mut self.subtrees)
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        put_back(doc, &self.subtrees)
    }

    fn description(&self) -> &str {
        &self.description
    }
}

/// Brings new entities into the scene: Add, Paste, Duplicate.
pub struct SpawnCommand {
    subtrees: Vec<Subtree>,
    description: String,
}

impl SpawnCommand {
    /// A [copy](copy_of) of each subtree, for its place. That is counted without
    /// the subtrees before it.
    pub fn new(
        doc: &SceneDocument,
        verb: &str,
        subtrees: &[Vec<EntityData>],
        places: Vec<Place>,
    ) -> Self {
        let subtree = |(data, place): (Vec<EntityData>, Place)| {
            let id = data.first()?.id()?;
            Some(Subtree { id, place, data })
        };
        let subtrees = copy_of(doc.registry, subtrees, doc.ids())
            .into_iter()
            .zip(places);
        let subtrees: Vec<Subtree> = subtrees.filter_map(subtree).collect();
        let first = subtrees.first().map(|subtree| subtree.data[0].name.clone());
        let description = label(verb, subtrees.len(), first);
        Self {
            subtrees,
            description,
        }
    }
}

impl Command for SpawnCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        put_back(doc, &self.subtrees)
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        take_out(doc, &mut self.subtrees)
    }

    fn description(&self) -> &str {
        &self.description
    }
}
