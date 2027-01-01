//! The undo history of a scene.
//!
//! Each edit is a [`Command`] that works on the [`SceneDocument`] and can be taken
//! back. It holds ids and no entities: an undone delete, and Stop, bring the
//! same objects back as other entities.

use hecs::Entity;
use schema::{Data, Kind, New, Put, Schema, Step, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use uuid::Uuid;

use super::document::{label, Place, SceneDocument};
use super::instances::{find_roots, swap_lists, without_parts, ListEdit, PartEdits};
use crate::engine::ecs::hierarchy::{children_of, id_of, mark_transform_dirty};
use crate::engine::ecs::{KeptData, Name, SceneView, Transform};
use crate::engine::physics::{Collider, RigidBody};
use crate::engine::scene::editor_data::OutlinerEdit;
use crate::engine::scene::instance::{part_of, Instance};
use crate::engine::scene::links::Resolved;
use crate::engine::scene::scene_format::EntityData;
use crate::engine::scene::scene_serializer::{copy_of, serialize_subtree};

pub(super) const GONE: &str = "the entity is not in the scene any more";
const ID_IS_TAKEN: &str = "an entity with the same id is in the scene";

/// An edit that can be undone. `apply` and `revert` look first whether they can
/// do all of it: one that fails has changed nothing. They give the ids of what
/// has come into the scene, which is then selected.
pub trait Command: Send + Sync {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String>;
    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String>;
    /// Whether everything was so already when it was applied.
    fn did_nothing(&self) -> bool {
        false
    }
    /// Whether the last undo or redo of it did all. What something else took away since
    /// then is left out, and the scene is not as it was.
    fn did_all(&self) -> bool {
        true
    }
    /// Whether it leaves the objects alone, and with them the file of the scene.
    fn is_of_ground(&self) -> bool {
        false
    }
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

/// A state of the scene: the number of all of it, and that of what its file has, which is not
/// the ground. No two states have the same.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct State {
    all: u64,
    objects: u64,
}

/// The number of none.
const NO_STATE: u64 = u64::MAX;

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
    /// The edit that goes on, and the state before it.
    open: Option<(ChangeCommand, State)>,
    /// What edits did that ended, for the console.
    ended: Vec<String>,
    max_history: usize,
    state: State,
    /// None that the history leads to, after an undo that left something out.
    saved: State,
    last_state: u64,
    /// Not while the game runs: Stop takes back what is done then.
    recording: bool,
}

impl CommandHistory {
    pub fn new(max_history: usize) -> Self {
        Self {
            undo_stack: VecDeque::new(),
            redo_stack: Vec::new(),
            open: None,
            ended: Vec::new(),
            max_history,
            state: State::default(),
            saved: State::default(),
            last_state: 0,
            recording: true,
        }
    }

    /// The one after `before`.
    fn new_state(&mut self, before: State, is_of_ground: bool) -> State {
        self.last_state += 1;
        let all = self.last_state;
        let objects = if is_of_ground { before.objects } else { all };
        State { all, objects }
    }

    /// The state that the scene is in.
    pub fn state(&self) -> State {
        self.state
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

    /// Does `command`, and keeps it to be undone if it did something.
    pub fn execute(
        &mut self,
        command: Box<dyn Command>,
        doc: &mut SceneDocument,
    ) -> Result<Done, String> {
        self.run(command, doc, false)
    }

    /// As [`execute`](Self::execute), for what follows from something that was done elsewhere:
    /// what can be redone still can.
    pub fn execute_keeping_redo(
        &mut self,
        command: Box<dyn Command>,
        doc: &mut SceneDocument,
    ) -> Result<Done, String> {
        self.run(command, doc, true)
    }

    fn run(
        &mut self,
        mut command: Box<dyn Command>,
        doc: &mut SceneDocument,
        keeps_redo: bool,
    ) -> Result<Done, String> {
        self.finish();
        let new = command.apply(doc)?;
        doc.apply_flags();
        let is_kept = self.recording && !command.did_nothing();
        let before = self.state;
        if is_kept {
            self.state = self.new_state(before, command.is_of_ground());
        }
        let entry = Entry {
            command,
            before,
            after: self.state,
        };
        let done = entry.done(new);
        if !is_kept {
            return Ok(done);
        }
        self.undo_stack.push_back(entry);
        self.trim();
        if !keeps_redo {
            self.redo_stack.clear();
        }
        // They lead to other states now, none of which was saved.
        let mut state = self.state;
        for place in (0..self.redo_stack.len()).rev() {
            let is_of_ground = self.redo_stack[place].command.is_of_ground();
            let after = self.new_state(state, is_of_ground);
            let entry = &mut self.redo_stack[place];
            (entry.before, entry.after) = (state, after);
            state = after;
        }
        Ok(done)
    }

    /// Does `command` as a step of an edit that goes on until [`finish`](Self::finish):
    /// a drag, or a text while somebody types it. All steps at one place are one entry.
    pub fn edit(
        &mut self,
        mut command: ChangeCommand,
        doc: &mut SceneDocument,
    ) -> Result<(), String> {
        let open = self.open.as_ref();
        if !open.is_some_and(|(open, _)| open.goes_on_with(&command)) {
            self.finish();
        }
        command.swap(doc)?;
        if command.did_nothing() || !self.recording {
            return Ok(());
        }
        match &mut self.open {
            Some((open, _)) => open.take_in(command, doc),
            None => {
                let before = self.state;
                self.state = self.new_state(before, false);
                self.open = Some((command, before));
            }
        }
        Ok(())
    }

    /// Ends the edit that goes on. Without a change in the end it was none.
    pub fn finish(&mut self) {
        let Some((command, before)) = self.open.take() else {
            return;
        };
        self.note(command.did_all(), false);
        if command.did_nothing() {
            self.state = before;
            return;
        }
        self.ended.push(command.description.clone());
        self.undo_stack.push_back(Entry {
            command: Box::new(command),
            before,
            after: self.state,
        });
        self.redo_stack.clear();
        self.trim();
    }

    /// Whether an undo or a redo brought back all.
    fn note(&mut self, did_all: bool, is_of_ground: bool) {
        if !did_all {
            self.saved.all = NO_STATE;
            if !is_of_ground {
                self.saved.objects = NO_STATE;
            }
        }
    }

    /// What the edits did that ended since the last call.
    pub fn take_ended(&mut self) -> Vec<String> {
        std::mem::take(&mut self.ended)
    }

    /// Nothing when there is nothing to undo.
    pub fn undo(&mut self, doc: &mut SceneDocument) -> Result<Option<Done>, String> {
        self.finish();
        if !self.can_undo() {
            return Ok(None);
        }
        let Some(entry) = self.undo_stack.back_mut() else {
            return Ok(None);
        };
        let new = entry.command.revert(doc)?;
        doc.apply_flags();
        let (done, did_all) = (entry.done(new), entry.command.did_all());
        self.state = entry.before;
        let is_of_ground = entry.command.is_of_ground();
        self.note(did_all, is_of_ground);
        self.redo_stack.extend(self.undo_stack.pop_back());
        Ok(Some(done))
    }

    /// Nothing when there is nothing to redo.
    pub fn redo(&mut self, doc: &mut SceneDocument) -> Result<Option<Done>, String> {
        self.finish();
        if !self.can_redo() {
            return Ok(None);
        }
        let Some(entry) = self.redo_stack.last_mut() else {
            return Ok(None);
        };
        let new = entry.command.apply(doc)?;
        doc.apply_flags();
        let (done, did_all) = (entry.done(new), entry.command.did_all());
        self.state = entry.after;
        let is_of_ground = entry.command.is_of_ground();
        self.note(did_all, is_of_ground);
        self.undo_stack.extend(self.redo_stack.pop());
        self.trim();
        Ok(Some(done))
    }

    /// Whether the scene has unsaved modifications.
    pub fn is_dirty(&self) -> bool {
        self.state.all != self.saved.all
    }

    /// Whether the file of the scene has all that was done to its objects, whatever became of
    /// the ground.
    pub fn has_saved_objects(&self) -> bool {
        self.state.objects == self.saved.objects
    }

    /// Call [`finish`](Self::finish) before the save.
    pub fn mark_saved(&mut self) {
        self.saved = self.state;
    }

    /// No undo leads to what is in the file.
    pub fn mark_unsaved(&mut self) {
        (self.saved.all, self.saved.objects) = (NO_STATE, NO_STATE);
    }

    pub fn can_undo(&self) -> bool {
        self.recording && (self.open.is_some() || !self.undo_stack.is_empty())
    }

    pub fn can_redo(&self) -> bool {
        self.recording && !self.redo_stack.is_empty()
    }

    pub fn undo_description(&self) -> Option<&str> {
        if let Some((open, _)) = &self.open {
            return Some(&open.description);
        }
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

/// Something of an entity that a [`Change`] can be of.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    /// Its name, as a text.
    Name,
    /// The component with this key.
    Component(schema::Name),
    /// The components that this build cannot make, each a field under its key. They can
    /// go, and come back with undo.
    Kept,
}

/// Another value for one place of an entity.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub id: Uuid,
    pub part: Part,
    /// Empty for the whole of it.
    pub path: Vec<Step>,
    /// `None` for a place where nothing is, such as a component that goes.
    pub value: Option<Value>,
}

/// The angles about the axes, in degrees, that somebody typed for a rotation. `None` for
/// those that they left alone.
pub type Turn = [Option<f32>; 3];

/// Changes values: a field, a component that comes or goes, a name.
#[derive(Debug)]
pub struct ChangeCommand {
    /// What the user edits: the object, a part of it and the place in that. `None` for
    /// what goes on with nothing.
    place: Option<(Uuid, Part, Vec<Step>)>,
    /// How many of the first changes the user gave. The others go with them.
    given: usize,
    /// What of a rotation is new. The changes have it whole.
    turn: Option<Turn>,
    /// What to change, one after another. Once that is done, the way back: only what is
    /// different, so that an undo leaves all else as it is by then.
    changes: Vec<(Uuid, Part, Put)>,
    /// The way back in the overrides of instances, for what is no value of their own.
    lists: Vec<ListEdit>,
    /// Whether that is so.
    is_way_back: bool,
    /// Whether the last way back had to leave something out.
    left_out: bool,
    description: String,
}

pub(super) fn put(path: Vec<Step>, value: Option<Value>) -> Put {
    let before = Vec::new();
    let new = value.map_or(New::Nothing, |value| New::Value { value, before });
    Put { path, new }
}

/// A part of an entity, before and after some changes.
#[derive(Clone)]
pub(super) struct Edited {
    entity: Entity,
    part: Part,
    before: Option<Value>,
    now: Option<Value>,
}

impl Edited {
    pub fn read(doc: &SceneDocument, entity: Entity, part: &Part) -> Self {
        let value = match part {
            Part::Name => {
                let name = doc.world.get::<&Name>(entity).ok();
                name.map(|name| Value::Text(name.0.clone()))
            }
            Part::Component(key) => {
                let component = doc.registry.get(key);
                component.and_then(|component| component.read(doc.world, entity))
            }
            Part::Kept => Some(KeptData::components_of(doc.world, entity)),
        };
        Self {
            entity,
            part: part.clone(),
            before: value.clone(),
            now: value,
        }
    }

    pub fn put(&mut self, path: &[Step], new: New) -> Result<(), String> {
        if path.is_empty() {
            self.now = match new {
                New::Value { value, .. } => Some(value),
                _ => None,
            };
            return Ok(());
        }
        let done = self.now.as_mut().is_some_and(|now| now.change(path, new));
        done.then_some(()).ok_or_else(|| match &self.part {
            Part::Name => "the entity has no name any more".to_string(),
            Part::Component(key) => format!("the entity has no {key} any more, or another one"),
            Part::Kept => "the entity has not this component any more".into(),
        })
    }

    pub fn part(&self) -> &Part {
        &self.part
    }

    pub fn value(&self) -> Option<&Value> {
        self.now.as_ref()
    }

    pub fn before(&self) -> Option<&Value> {
        self.before.as_ref()
    }

    /// Whether something is there now.
    pub fn has(&self, path: &[Step]) -> bool {
        self.now.as_ref().is_some_and(|now| now.at(path).is_some())
    }

    pub fn differs(&self) -> bool {
        self.now != self.before
    }

    /// What makes `old`, a value of this part, to `new`.
    fn changes(&self, old: &Option<Value>, new: &Option<Value>) -> Vec<Put> {
        match (old, new) {
            (Some(old), Some(new)) => old.changes_to(new),
            (old, new) if old == new => Vec::new(),
            (_, new) => vec![put(Vec::new(), new.clone())],
        }
    }

    pub fn check(&self, doc: &SceneDocument) -> Result<(), String> {
        let fits = match (&self.part, &self.now) {
            (Part::Name, value) => matches!(value, None | Some(Value::Text(_))),
            (Part::Component(key), value) => {
                let component = doc.registry.get(key).ok_or("nobody knows this component")?;
                if self.before.is_none() && component.is_refused(doc.world, self.entity) {
                    return Err(format!(
                        "the {key} of the entity is kept as its file has it"
                    ));
                }
                value.as_ref().is_none_or(|value| component.takes(value))
            }
            (Part::Kept, Some(Value::Struct(kept))) => {
                // It would be there twice.
                let is_there = |(key, _): &(schema::Name, Value)| {
                    let component = doc.registry.get(key);
                    component.is_some_and(|it| it.read(doc.world, self.entity).is_some())
                };
                !kept.iter().any(is_there)
            }
            (Part::Kept, _) => false,
        };
        fits.then_some(()).ok_or("this value does not fit".into())
    }

    pub fn write(&self, doc: &mut SceneDocument) {
        match (&self.part, &self.now) {
            (Part::Name, Some(Value::Text(name))) => {
                let _ = doc.world.insert_one(self.entity, Name::new(name.clone()));
            }
            (Part::Name, _) => {
                let _ = doc.world.remove_one::<Name>(self.entity);
            }
            (Part::Kept, value) => {
                if let Some(Value::Struct(kept)) = value {
                    KeptData::set_components(doc.world, self.entity, kept.clone());
                }
            }
            (Part::Component(key), value) => {
                let Some(component) = doc.registry.get(key) else {
                    return;
                };
                match value {
                    Some(value) => {
                        component.insert(doc.world, self.entity, value);
                    }
                    None => component.remove(doc.world, self.entity),
                }
                if component.is::<Transform>() {
                    mark_transform_dirty(doc.world, self.entity);
                }
            }
        }
    }
}

impl ChangeCommand {
    /// The first one of `changes` is what the user edits. The others go with it.
    pub fn new(changes: Vec<Change>, description: impl Into<String>) -> Self {
        let first = changes.first();
        let place = first.map(|it| (it.id, it.part.clone(), it.path.clone()));
        let given = changes.len();
        let changes = changes.into_iter();
        Self {
            place,
            given,
            turn: None,
            changes: changes
                .map(|it| (it.id, it.part, put(it.path, it.value)))
                .collect(),
            lists: Vec::new(),
            is_way_back: false,
            left_out: false,
            description: description.into(),
        }
    }

    /// Is no step of an edit that goes on, but an edit of its own: a number that somebody
    /// typed.
    pub fn at_once(mut self) -> Self {
        self.place = None;
        self
    }

    /// Only the first `given` changes are what the user gave.
    pub(super) fn given_first(mut self, given: usize) -> Self {
        self.given = given;
        self
    }

    /// The changes are of rotations, and the user typed these angles.
    pub fn turned(mut self, turn: Option<Turn>) -> Self {
        self.turn = turn;
        self
    }

    pub(super) fn turn(&self) -> Option<Turn> {
        self.turn
    }

    /// All that it is to change, before that is done.
    pub(super) fn changes(&self) -> &[(Uuid, Part, Put)] {
        &self.changes
    }

    /// What the user gave of that.
    pub(super) fn given(&self) -> &[(Uuid, Part, Put)] {
        &self.changes[..self.given.min(self.changes.len())]
    }

    /// Whether another step can go on with it.
    pub fn is_step(&self) -> bool {
        self.place.is_some()
    }

    /// Whether it only gives fields of components another value: nothing comes, goes or gets
    /// another name.
    pub fn is_of_values(&self) -> bool {
        let mut changes = self.changes.iter();
        changes.all(|(_, part, put)| matches!(part, Part::Component(_)) && !put.path.is_empty())
    }

    /// The objects whose place or body it changes.
    pub fn bodies(&self) -> HashSet<Uuid> {
        let types = [
            Transform::describe(),
            RigidBody::describe(),
            Collider::describe(),
        ];
        let is_of_body = |part: &Part| match part {
            Part::Component(key) => types.iter().any(|ty| ty.key == *key),
            _ => false,
        };
        let changes = self.changes.iter().filter(|it| is_of_body(&it.1));
        changes.map(|it| it.0).collect()
    }

    pub fn rename(id: Uuid, name: impl Into<String>) -> Self {
        let name = name.into();
        let description = format!("Rename {name}");
        let change = Change {
            id,
            part: Part::Name,
            path: Vec::new(),
            value: Some(Value::Text(name)),
        };
        Self::new(vec![change], description)
    }

    /// The fields of the Transform that `new` has another value of than the entity.
    pub fn transform(scene: SceneView<'_>, entity: Entity, new: &Transform) -> Option<Self> {
        Self::transforms(scene, &[(entity, *new)])
    }

    /// As [`transform`](Self::transform), of all that are moved together.
    pub fn transforms(scene: SceneView<'_>, moved: &[(Entity, Transform)]) -> Option<Self> {
        let key = &Transform::describe().key;
        // What is turned or scaled around another place moves, too.
        let verbs = [
            ("scale", "Scale"),
            ("rotation", "Rotate"),
            ("position", "Move"),
        ];
        let change = |id, field: &'static str, value: &Value| Change {
            id,
            part: Part::Component(key.clone()),
            path: vec![Step::Field(field.into())],
            value: value.field(field).cloned(),
        };
        let mut changes = Vec::new();
        for (entity, new) in moved {
            let id = scene.id_of(*entity)?;
            let old = scene.get::<&Transform>(*entity).ok()?.to_value();
            let new = new.to_value();
            let differs = verbs
                .iter()
                .filter(|(it, _)| old.field(it) != new.field(it));
            changes.extend(differs.map(|(field, _)| (*field, change(id, field, &new))));
        }
        let is_done = |(field, _): &&(&str, &str)| changes.iter().any(|(it, _)| it == field);
        let &(main, verb) = verbs.iter().find(is_done)?;
        // Each step of a drag is of the same field of the same entity, also when a step leaves
        // that as it was.
        let (first, new) = moved.first()?;
        let first = change(scene.id_of(*first)?, main, &new.to_value());
        let place = Some((first.id, first.part, first.path));
        let name = scene.get::<&Name>(moved[0].0).ok().map(|it| it.0.clone());
        let changes = changes.into_iter().map(|(_, it)| it).collect();
        Some(Self {
            place,
            ..Self::new(changes, label(verb, moved.len(), name))
        })
    }

    /// The entities that the changes are of.
    fn entities(&self, doc: &SceneDocument) -> HashMap<Uuid, Entity> {
        let ids: HashSet<Uuid> = self.changes.iter().map(|(id, ..)| *id).collect();
        match ids.is_empty() {
            true => HashMap::new(),
            false => doc.find_all(&ids),
        }
    }

    /// The parts that the changes make different, and whether one had no place any more.
    fn edited(&self, doc: &SceneDocument) -> Result<(Vec<(Uuid, Edited)>, bool), String> {
        let mut parts: Vec<(Uuid, Edited)> = Vec::new();
        // Where those of each entity are among them.
        let mut places: HashMap<Uuid, Vec<usize>> = HashMap::new();
        let mut left_out = false;
        let entities = self.entities(doc);
        for (id, part, put) in &self.changes {
            let of_it = places.entry(*id).or_default();
            let at = match of_it.iter().find(|&&at| parts[at].1.part == *part) {
                Some(&at) => at,
                None => {
                    let entity = *entities.get(id).ok_or(GONE)?;
                    parts.push((*id, Edited::read(doc, entity, part)));
                    of_it.push(parts.len() - 1);
                    parts.len() - 1
                }
            };
            let done = parts[at].1.put(&put.path, put.new.clone());
            // Something else took the place away since then, or put another case there:
            // that stays, and is not in the way of the rest.
            if self.is_way_back {
                left_out |= done.is_err();
            } else {
                done?;
            }
        }
        parts.retain(|(_, part)| part.differs());
        Ok((parts, left_out))
    }

    /// Makes all changes, or none if one cannot be made. After that they are the way
    /// back.
    fn swap(&mut self, doc: &mut SceneDocument) -> Result<(), String> {
        find_roots(doc, &mut self.lists);
        for list in &self.lists {
            list.check(doc)?;
        }
        let edits = match self.is_way_back {
            true => None,
            false => {
                self.split_places(doc);
                Some(self.part_edits(doc)?)
            }
        };
        let (parts, left_out) = self.edited(doc)?;
        parts.iter().try_for_each(|(_, part)| part.check(doc))?;
        parts.iter().for_each(|(_, part)| part.write(doc));
        self.set_changes(&parts, |part| part.changes(&part.now, &part.before));
        self.left_out = left_out;
        match edits {
            Some(edits) => {
                let entities = self.entities(doc);
                self.changes.retain(|(id, part, put)| {
                    let entity = entities.get(id);
                    entity.is_none_or(|entity| edits.is_own(*entity, part, &put.path))
                });
                self.lists = edits.end(doc);
            }
            None => self.left_out |= !swap_lists(doc, &mut self.lists)?,
        }
        self.is_way_back = true;
        Ok(())
    }

    /// Of an instance of a prefab, the place is its own and the scale is not. A whole
    /// Transform has both.
    fn split_places(&mut self, doc: &SceneDocument) {
        let entities = self.entities(doc);
        let transform = Part::Component(Transform::describe().key.clone());
        // Each after the changes before it.
        let mut now: HashMap<Uuid, Edited> = HashMap::new();
        for (id, part, put) in std::mem::take(&mut self.changes) {
            let root = entities.get(&id).copied();
            let root = root.filter(|it| doc.world.satisfies::<&Instance>(*it) == Ok(true));
            let Some(root) = root.filter(|_| part == transform) else {
                self.changes.push((id, part, put));
                continue;
            };
            let read = || Edited::read(doc, root, &part);
            let edited = now.entry(id).or_insert_with(read);
            let fields = match (&put.new, &edited.now) {
                (New::Value { value, .. }, Some(old)) if put.path.is_empty() => {
                    old.changes_to(value)
                }
                _ => vec![put.clone()],
            };
            // What cannot be done is refused with the rest.
            let _ = edited.put(&put.path, put.new);
            let fields = fields.into_iter().map(|put| (id, part.clone(), put));
            self.changes.extend(fields);
        }
    }

    fn part_edits(&self, doc: &mut SceneDocument) -> Result<PartEdits, String> {
        let entities = self.entities(doc);
        let changes = self.changes.iter().filter_map(|(id, part, put)| {
            let is_removed = put.new == New::Nothing;
            Some((*entities.get(id)?, part, &put.path[..], is_removed))
        });
        PartEdits::begin(doc, changes)
    }

    fn set_changes(&mut self, parts: &[(Uuid, Edited)], changes: impl Fn(&Edited) -> Vec<Put>) {
        let of_part = |(id, part): &(Uuid, Edited)| {
            let (id, key) = (*id, part.part.clone());
            changes(part)
                .into_iter()
                .map(move |put| (id, key.clone(), put))
        };
        self.changes = parts.iter().flat_map(of_part).collect();
    }

    /// Whether the scene has something that the way back is of.
    pub(super) fn has_place(&self, doc: &SceneDocument) -> bool {
        let mut lists = self.lists.iter();
        !self.entities(doc).is_empty() || lists.any(|list| list.check(doc).is_ok())
    }

    /// The way back leaves out what is not in the scene any more.
    pub(super) fn drop_gone(&mut self, doc: &SceneDocument) {
        let found = self.entities(doc);
        self.changes.retain(|(id, ..)| found.contains_key(id));
        find_roots(doc, &mut self.lists);
        self.lists.retain(|list| list.check(doc).is_ok());
    }

    /// The way back of a list is that of the items that are different now, so that it leaves
    /// the others as they are by then. A rotation is one value.
    pub(super) fn narrow(&mut self, doc: &SceneDocument) {
        let entities = self.entities(doc);
        let items = |(id, part, put): &(Uuid, Part, Put)| {
            let (Part::Component(key), New::Value { value, .. }) = (part, &put.new) else {
                return None;
            };
            let component = doc.registry.get(key)?;
            let now = component.read(doc.world, *entities.get(id)?)?;
            let (Value::List(old), Value::List(now)) = (value, now.at(&put.path)?) else {
                return None;
            };
            let is_one = component.ty.kind_at(&put.path) == Some(&Kind::Rotation);
            if is_one || old.len() != now.len() {
                return None;
            }
            let both = old.iter().zip(now).enumerate();
            let new = both.filter(|(_, (old, now))| old != now);
            let new = new.map(|(at, (old, _))| {
                let path = [&put.path[..], &[Step::Index(at)]].concat();
                (*id, part.clone(), self::put(path, Some(old.clone())))
            });
            Some(new.collect::<Vec<_>>())
        };
        let changes = self.changes.iter();
        let changes = changes.flat_map(|it| items(it).unwrap_or_else(|| vec![it.clone()]));
        self.changes = changes.collect();
    }

    /// Whether the edit goes on with `later`.
    pub(super) fn goes_on_with(&self, later: &Self) -> bool {
        self.place.is_some() && self.place == later.place
    }

    /// `later` was made after this one, and is undone together with it.
    pub(super) fn take_in(&mut self, later: Self, doc: &SceneDocument) {
        self.description = later.description;
        let known = self.lists.iter().enumerate();
        let known: HashMap<Uuid, usize> = known.map(|(at, it)| (it.root(), at)).collect();
        for list in later.lists {
            match known.get(&list.root()) {
                Some(&older) => self.lists[older].take_in(list, doc),
                None => self.lists.push(list),
            }
        }
        self.lists.retain(|list| !list.did_nothing());
        // Its way back goes first.
        let older = std::mem::replace(&mut self.changes, later.changes);
        self.changes.extend(older);
        // Without what one step did and another one took back.
        if let Ok((parts, left_out)) = self.edited(doc) {
            self.set_changes(&parts, |part| part.changes(&part.before, &part.now));
            self.left_out |= left_out;
        }
    }
}

impl Command for ChangeCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.swap(doc).map(|()| Vec::new())
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.swap(doc).map(|()| Vec::new())
    }

    fn did_nothing(&self) -> bool {
        self.changes.is_empty() && self.lists.is_empty()
    }

    fn did_all(&self) -> bool {
        !self.left_out
    }

    fn description(&self) -> &str {
        &self.description
    }
}

/// Another parent, another place among the same siblings, or another folder.
pub struct MoveCommand {
    /// Where each goes next, one after the other.
    other: Vec<(Uuid, Place)>,
    /// Whether they were there already.
    stays: bool,
}

impl MoveCommand {
    pub fn new(id: Uuid, to: Place) -> Self {
        Self::all(vec![(id, to)])
    }

    /// The place of each is how it is when those before it are at theirs.
    pub fn all(moves: Vec<(Uuid, Place)>) -> Self {
        Self {
            other: moves,
            stays: false,
        }
    }

    /// All of them, or none.
    fn swap(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.stays = true;
        for at in 0..self.other.len() {
            match move_one(doc, &mut self.other[at]) {
                Ok(stays) => self.stays &= stays,
                Err(error) => {
                    for back in self.other[..at].iter_mut().rev() {
                        move_one(doc, back)?;
                    }
                    return Err(error);
                }
            }
        }
        // The last one goes back first.
        self.other.reverse();
        Ok(Vec::new())
    }
}

/// Has the move hold the way back. Returns whether it was there already.
fn move_one(doc: &mut SceneDocument, (id, other): &mut (Uuid, Place)) -> Result<bool, String> {
    let entity = doc.find(*id).ok_or(GONE)?;
    if part_of(doc.world, entity).is_some_and(|(root, _)| root != entity) {
        return Err("a part of a prefab keeps its place, unless you unlink the prefab".into());
    }
    let old = doc.place_of(entity).ok_or(GONE)?;
    doc.check_place(Some(entity), other)?;
    doc.put(entity, &std::mem::replace(other, old));
    Ok(doc.place_of(entity).as_ref() == Some(other))
}

impl Command for MoveCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.swap(doc)
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.swap(doc)
    }

    fn did_nothing(&self) -> bool {
        self.stays
    }

    fn description(&self) -> &str {
        "Move in Hierarchy"
    }
}

/// Folders, what is in them, and what is hidden or locked.
pub struct OutlinerCommand {
    /// What is next, one after the other.
    other: Vec<OutlinerEdit>,
    stays: bool,
    description: String,
}

impl OutlinerCommand {
    pub fn new(changes: Vec<OutlinerEdit>, description: impl Into<String>) -> Self {
        Self {
            other: changes,
            stays: false,
            description: description.into(),
        }
    }

    fn swap(&mut self, doc: &mut SceneDocument) {
        self.stays = true;
        for change in &mut self.other {
            let old = doc.roots.edit(change.clone());
            self.stays &= old == *change;
            *change = old;
        }
        self.other.reverse();
    }
}

impl Command for OutlinerCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        if doc.prefab_root().is_some()
            && self
                .other
                .iter()
                .any(|it| !matches!(it, OutlinerEdit::Flag(..)))
        {
            return Err("a prefab has one root entity, so it has no folders".into());
        }
        let mut after = doc.roots.editor().clone();
        for change in &self.other {
            after.set(change.clone());
        }
        // Not before all are in: one can close a circle that another one began.
        for change in &self.other {
            if let OutlinerEdit::Folder(id, Some(folder)) = change {
                if !after.can_be_in(*id, folder.parent) {
                    return Err("a folder cannot be in itself".into());
                }
            }
        }
        self.swap(doc);
        Ok(Vec::new())
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.swap(doc);
        Ok(Vec::new())
    }

    fn did_nothing(&self) -> bool {
        self.stays
    }

    fn description(&self) -> &str {
        &self.description
    }
}

/// An entity and all under it, while it is not in the scene. An instance of a prefab is a
/// link there.
#[derive(Debug)]
pub(super) struct Subtree {
    pub id: Uuid,
    /// Where it goes when those before it in the list are not there.
    place: Place,
    pub data: Vec<EntityData>,
}

impl Subtree {
    /// One that is in the scene.
    pub fn of(id: Uuid) -> Self {
        Self {
            id,
            place: Place::default(),
            data: Vec::new(),
        }
    }
}

pub(super) fn find_all(doc: &SceneDocument, subtrees: &[Subtree]) -> Result<Vec<Entity>, String> {
    let found = doc.find_all(&subtrees.iter().map(|subtree| subtree.id).collect());
    let entities = subtrees.iter().map(|it| found.get(&it.id).copied());
    entities.collect::<Option<_>>().ok_or(GONE.into())
}

/// Has each hold what the scene has of it.
pub(super) fn serialize_all(doc: &SceneDocument, subtrees: &mut [Subtree]) -> Result<(), String> {
    let entities = find_all(doc, subtrees)?;
    for (subtree, entity) in subtrees.iter_mut().zip(entities) {
        subtree.data = serialize_subtree(doc.registry, doc.world, entity);
    }
    Ok(())
}

/// Takes them out of the scene, one after another.
pub(super) fn remove_all(doc: &mut SceneDocument, subtrees: &mut [Subtree]) -> Result<(), String> {
    let entities = find_all(doc, subtrees)?;
    for (subtree, entity) in subtrees.iter_mut().zip(entities) {
        subtree.place = doc.place_of(entity).unwrap_or_default();
        doc.remove(entity);
    }
    Ok(())
}

fn take_out(doc: &mut SceneDocument, subtrees: &mut [Subtree]) -> Result<Vec<Uuid>, String> {
    serialize_all(doc, subtrees)?;
    remove_all(doc, subtrees)?;
    Ok(Vec::new())
}

/// The other way round. `resolved`: what they all stand for.
pub(super) fn put_all(
    doc: &mut SceneDocument,
    subtrees: &[Subtree],
    resolved: Resolved,
) -> HashMap<Uuid, Entity> {
    let new = doc.spawn(resolved);
    for subtree in subtrees.iter().rev() {
        if let Some(&entity) = new.get(&subtree.id) {
            doc.put(entity, &subtree.place);
            mark_transform_dirty(doc.world, entity);
        }
    }
    new
}

/// Whether nothing else has an id of `resolved`, once `out` is not in the scene.
pub(super) fn check_ids(
    doc: &SceneDocument,
    resolved: &Resolved,
    out: &[Subtree],
) -> Result<(), String> {
    let mut there = doc.taken_ids();
    let mut open = find_all(doc, out)?;
    while let Some(entity) = open.pop() {
        id_of(doc.world, entity).map(|id| there.remove(&id));
        open.extend(children_of(doc.world, entity));
    }
    let mut ids = resolved.entities.iter().filter_map(EntityData::id);
    match ids.any(|id| there.contains(&id)) {
        true => Err(ID_IS_TAKEN.into()),
        false => Ok(()),
    }
}

/// What `data` stands for, if it can come into the scene once `out` is not there.
pub(super) fn resolve_all(
    doc: &SceneDocument,
    data: Vec<EntityData>,
    out: &[Subtree],
) -> Result<Resolved, String> {
    // The user heard them when the scene was opened.
    let resolved = doc.resolve(data, &mut Vec::new())?;
    if !resolved.broken.is_empty() {
        return Err(resolved.missing.join("; "));
    }
    check_ids(doc, &resolved, out)?;
    Ok(resolved)
}

/// What [`put_all`] needs, if all of them can come back.
fn resolve_back(doc: &SceneDocument, subtrees: &[Subtree]) -> Result<Resolved, String> {
    let mut places = subtrees.iter().map(|subtree| &subtree.place);
    places.try_for_each(|place| doc.check_place(None, place))?;
    let all = subtrees.iter().flat_map(|subtree| subtree.data.clone());
    resolve_all(doc, all.collect(), &[])
}

/// Takes entities, and what is under them, out of the scene. Cut is one, too: the
/// clipboard keeps what it has when that is undone.
pub struct DeleteCommand {
    ids: Vec<Uuid>,
    subtrees: Vec<Subtree>,
    /// Of the parts of instances among them.
    lists: Vec<ListEdit>,
    did_all: bool,
    description: String,
}

impl DeleteCommand {
    /// None of `roots` may be under another one: [`SceneDocument::topmost`].
    pub fn new(doc: &SceneDocument, roots: &[Entity], verb: &str) -> Self {
        let (mut whole, mut parts) = (Vec::new(), Vec::new());
        for &entity in roots {
            match part_of(doc.world, entity).filter(|(root, _)| *root != entity) {
                Some(_) => parts.push(entity),
                None => whole.push(entity),
            }
        }
        let id = |entity: &Entity| id_of(doc.world, *entity);
        Self {
            ids: roots.iter().filter_map(id).collect(),
            subtrees: whole.iter().filter_map(id).map(Subtree::of).collect(),
            lists: without_parts(doc, &parts),
            did_all: true,
            description: doc.label(verb, roots),
        }
    }
}

impl Command for DeleteCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        find_all(doc, &self.subtrees)?;
        let root = doc.prefab_root().and_then(|root| id_of(doc.world, root));
        if root.is_some() && self.subtrees.iter().any(|it| Some(it.id) == root) {
            return Err("the root entity of a prefab stays".into());
        }
        self.did_all = swap_lists(doc, &mut self.lists)?;
        take_out(doc, &mut self.subtrees)
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        let resolved = resolve_back(doc, &self.subtrees)?;
        self.did_all = swap_lists(doc, &mut self.lists)?;
        put_all(doc, &self.subtrees, resolved);
        let mut ids = self.ids.clone();
        ids.retain(|id| doc.find(*id).is_some());
        Ok(ids)
    }

    fn did_nothing(&self) -> bool {
        self.ids.is_empty()
    }

    fn did_all(&self) -> bool {
        self.did_all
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
        let subtrees = copy_of(doc.registry, subtrees, doc.taken_ids())
            .into_iter()
            .zip(places);
        Self::of(verb, subtrees)
    }

    /// The subtree itself, which is not in the scene and has ids of its own.
    pub fn of_new(verb: &str, subtree: Vec<EntityData>, place: Place) -> Self {
        Self::of(verb, std::iter::once((subtree, place)))
    }

    fn of(verb: &str, subtrees: impl Iterator<Item = (Vec<EntityData>, Place)>) -> Self {
        let subtree = |(data, place): (Vec<EntityData>, Place)| {
            let id = data.first()?.id()?;
            Some(Subtree { id, place, data })
        };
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
        let resolved = resolve_back(doc, &self.subtrees)?;
        put_all(doc, &self.subtrees, resolved);
        Ok(self.subtrees.iter().map(|subtree| subtree.id).collect())
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        take_out(doc, &mut self.subtrees)
    }

    fn did_nothing(&self) -> bool {
        self.subtrees.is_empty()
    }

    fn description(&self) -> &str {
        &self.description
    }
}
