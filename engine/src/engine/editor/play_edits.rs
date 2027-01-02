//! What somebody changes in the Inspector while the game runs. It has a history of its own,
//! which ends at Stop: the scene comes back as it was, and with it its history. What was
//! changed can then go into the scene as one edit, see [`PlayChanges::keep`].

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use glam::Quat;
use hecs::Entity;
use schema::{Data, Field, Kind, New, Step, Type, Value};
use uuid::Uuid;

use super::commands::{Change, ChangeCommand, Command, Done, Edited, Part, State, Turn};
use super::component_looks::take_along;
use super::document::SceneDocument;
use super::edits::words_of_row;
use super::inspector_crusty::material_of;
use super::inspector_panel::{euler_degrees_to_quaternion, quaternion_to_euler_degrees};
use super::instance_look::field_at;
use super::row_layout::label_of;
use super::scene_tab::SceneId;
use crate::engine::ecs::components::MeshRenderer;
use crate::engine::ecs::{ComponentRegistry, Name, SceneView};

/// What somebody gave for a place. Of a vector or a list only the parts that they changed: the
/// game may have moved the others.
#[derive(Debug, Clone)]
enum Given {
    Whole(Option<Value>),
    Items(Vec<Option<Value>>),
    Turn(Turn),
}

/// Where a row of the list is: the object, the component, and the path in it.
type Place = (Uuid, Part, Vec<Step>);
/// The objects of the scene that something was asked for. To find them takes a look at all.
type Objects = HashMap<Uuid, Entity>;

/// What somebody gave for one place of an object.
#[derive(Debug, Clone)]
struct Asked {
    id: Uuid,
    part: Part,
    path: Vec<Step>,
    given: Given,
    /// Of an object with a mesh: the materials of that, which its empty slots show.
    own: Vec<String>,
}

impl Asked {
    fn is_at(&self, other: &Self) -> bool {
        (self.id, &self.part, &self.path) == (other.id, &other.part, &other.path)
    }

    /// One for each item of a list, which has a row of its own.
    fn each_item(self, doc: &SceneDocument) -> Vec<Self> {
        let Part::Component(key) = &self.part else {
            return vec![self];
        };
        let ty = doc.registry.get(key).map(|it| it.ty);
        let is_list = ty.is_some_and(|ty| matches!(ty.kind_at(&self.path), Some(Kind::List(_))));
        let Given::Items(items) = &self.given else {
            return vec![self];
        };
        let given: Vec<_> = (0..items.len()).filter(|at| items[*at].is_some()).collect();
        if !is_list || given.len() < 2 {
            return vec![self];
        }
        let alone = |at: usize| {
            let mut only = vec![None; items.len()];
            only[at] = items[at].clone();
            Self {
                given: Given::Items(only),
                ..self.clone()
            }
        };
        given.into_iter().map(alone).collect()
    }

    /// Whether it is about what the row at `place` shows, about more, or about a part of it.
    fn is_about(&self, (id, part, path): &Place) -> bool {
        let mut own = self.path.clone();
        if let Given::Items(items) = &self.given {
            let mut given = (0..items.len()).filter(|at| items[*at].is_some());
            if let (Some(only), None) = (given.next(), given.next()) {
                own.push(Step::Index(only));
            }
        }
        (self.id, &self.part) == (*id, part) && (own.starts_with(path) || path.starts_with(&own))
    }

    /// Which of the parts that it gives are already so in the scene: the items of a list, the
    /// angles of a rotation, or the one value.
    fn slots_as_in(&self, doc: &SceneDocument, found: &Objects) -> Vec<usize> {
        let Part::Component(key) = &self.part else {
            return Vec::new();
        };
        let component = doc.registry.get(key).zip(found.get(&self.id).copied());
        let value = component.and_then(|(it, entity)| it.read(doc.world, entity));
        let now = value.as_ref().and_then(|it| it.at(&self.path));
        let is_so = |slot: &usize| match (&self.given, now) {
            (Given::Whole(given), now) => given.as_ref() == now,
            (Given::Items(given), Some(Value::List(now))) => {
                given.len() == now.len() && given[*slot].as_ref() == Some(&now[*slot])
            }
            (Given::Turn(given), Some(now)) => {
                let now = <[f32; 4]>::from_value(now, &mut Default::default());
                let now = now.map(|it| quaternion_to_euler_degrees(&Quat::from_array(it)));
                // In the scene it is no angle, so it is not the same to the last digit.
                now.zip(given[*slot])
                    .is_some_and(|(now, given)| (now[*slot] - given).abs() < 1e-3)
            }
            _ => false,
        };
        let count = match &self.given {
            Given::Whole(_) => 1,
            Given::Items(items) => items.len(),
            Given::Turn(turn) => turn.len(),
        };
        (0..count).filter(is_so).collect()
    }

    /// Without what it gives for `slot`. `None` if that is all.
    fn without_slot(&self, slot: usize) -> Option<Self> {
        let mut without = self.clone();
        let is_left = match &mut without.given {
            Given::Whole(_) => false,
            Given::Items(items) => {
                items.get_mut(slot).map(Option::take);
                items.iter().any(Option::is_some)
            }
            Given::Turn(turn) => {
                turn[slot] = None;
                turn.iter().any(Option::is_some)
            }
        };
        is_left.then_some(without)
    }

    /// `later` was given for the same place.
    fn take_in(&mut self, later: Self) {
        fn fill<T>(old: &mut [Option<T>], new: impl IntoIterator<Item = Option<T>>) {
            for (old, new) in old.iter_mut().zip(new) {
                *old = new.or(old.take());
            }
        }
        match (&mut self.given, later.given) {
            (Given::Items(old), Given::Items(new)) if old.len() == new.len() => fill(old, new),
            (Given::Turn(old), Given::Turn(new)) => fill(old, new),
            (old, new) => *old = new,
        }
        self.own = later.own;
    }

    /// The component of `now` with it, and with what the Inspector takes along.
    fn put(&self, doc: &SceneDocument, now: &Edited) -> Result<Edited, &'static str> {
        const NO_PLACE: &str = "the scene has no place for it";
        let Part::Component(key) = &self.part else {
            return Err(NO_PLACE);
        };
        let ty = doc.registry.get(key).ok_or(NO_PLACE)?.ty;
        let old = now.value().ok_or(NO_PLACE)?;
        // The slots of a mesh that names no material show those of its file.
        let of_mesh = match (&self.given, old.at(&self.path)) {
            (Given::Items(new), Some(Value::List(list)))
                if self.own.len() == new.len() && is_unset(list) =>
            {
                Some(Value::List(shown_materials(list, &self.own)))
            }
            _ => None,
        };
        let value = match (&self.given, of_mesh.as_ref().or(old.at(&self.path))) {
            (Given::Whole(value), _) => value.clone(),
            (Given::Items(new), Some(Value::List(own))) if own.len() == new.len() => {
                let each = own.iter().zip(new);
                let each = each.map(|(own, new)| new.as_ref().unwrap_or(own).clone());
                Some(Value::List(each.collect()))
            }
            (Given::Turn(new), Some(own)) => {
                let own = <[f32; 4]>::from_value(own, &mut Default::default());
                let own = quaternion_to_euler_degrees(&Quat::from_array(own.ok_or(NO_PLACE)?));
                let angles = [0, 1, 2].map(|axis| new[axis].unwrap_or(own[axis]));
                Some(euler_degrees_to_quaternion(&angles).to_array().to_value())
            }
            _ => return Err(NO_PLACE),
        };
        let mut new = old.clone();
        if !new.put(&self.path, value) {
            return Err(NO_PLACE);
        }
        take_along(ty, &self.path, old, &mut new);
        let known = named_in(ty, old);
        let mut named = named_in(ty, &new).into_iter();
        if named.any(|id| !known.contains(&id) && doc.find(id).is_none()) {
            return Err("it names an entity that is not in the scene");
        }
        let mut next = now.clone();
        let new = New::Value {
            value: new,
            before: Vec::new(),
        };
        let done = next.put(&[], new).and_then(|()| next.check(doc));
        done.map(|()| next).map_err(|_| NO_PLACE)
    }
}

/// The objects that `value` names.
fn named_in(ty: &Type, value: &Value) -> Vec<Uuid> {
    let mut ids = Vec::new();
    ty.entities(&mut value.clone(), &mut |id| ids.extend(id.parse::<Uuid>()));
    ids.retain(|id| !id.is_nil());
    ids
}

/// What `step` gives, before it is done.
fn asked_by(step: &ChangeCommand, doc: &SceneDocument) -> Vec<Asked> {
    let given = step.given();
    let found = doc.find_all(&given.iter().map(|(id, ..)| *id).collect());
    // The new list and the one that is there, where they can be compared.
    let lists = given.iter().map(|(id, part, put)| {
        let (Part::Component(key), New::Value { value, .. }) = (part, &put.new) else {
            return None;
        };
        let component = doc.registry.get(key)?;
        // Its four numbers say nothing alone.
        let is_one = component.ty.kind_at(&put.path) == Some(&Kind::Rotation);
        let entity = *found.get(id)?;
        let now = component.read(doc.world, entity)?;
        let own = match put.path == materials() {
            true => own_materials(doc, entity),
            false => Vec::new(),
        };
        match (value, now.at(&put.path)?) {
            (Value::List(new), Value::List(old)) if own.len() == new.len() && is_unset(old) => {
                Some((new, shown_materials(old, &own)))
            }
            (Value::List(new), Value::List(old)) if !is_one && new.len() == old.len() => {
                Some((new, old.clone()))
            }
            _ => None,
        }
    });
    let lists: Vec<_> = lists.collect();
    // What is new for one of several objects was given to all of them.
    let mut new_items: Vec<(&[Step], Vec<bool>)> = Vec::new();
    for ((_, _, put), list) in given.iter().zip(&lists) {
        let Some((new, old)) = list else { continue };
        let is_new = new.iter().zip(old).map(|(new, old)| new != old);
        match new_items.iter_mut().find(|(path, _)| *path == put.path) {
            Some((_, all)) => {
                let longer = new.len().max(all.len());
                all.resize(longer, false);
                all.iter_mut()
                    .zip(is_new)
                    .for_each(|(all, new)| *all |= new);
            }
            None => new_items.push((&put.path, is_new.collect())),
        }
    }
    let asked = given.iter().zip(&lists).map(|((id, part, put), list)| {
        let items = list.as_ref().and_then(|(new, _)| {
            let (_, is_new) = new_items.iter().find(|(path, _)| *path == put.path)?;
            let items = new.iter().zip(is_new);
            Some(items.map(|(new, is_new)| is_new.then(|| new.clone())))
        });
        let given = match (step.turn(), items, &put.new) {
            (Some(turn), ..) => Given::Turn(turn),
            (None, Some(items), _) => Given::Items(items.collect()),
            (None, None, New::Value { value, .. }) => Given::Whole(Some(value.clone())),
            _ => Given::Whole(None),
        };
        let entity = found.get(id).filter(|_| put.path == materials());
        Asked {
            id: *id,
            part: part.clone(),
            path: put.path.clone(),
            given,
            own: entity.map_or_else(Vec::new, |it| own_materials(doc, *it)),
        }
    });
    asked.collect()
}

/// The materials in the file of its mesh.
fn own_materials(doc: &SceneDocument, entity: Entity) -> Vec<String> {
    let mesh = doc.world.get::<&MeshRenderer>(entity).ok();
    let own = mesh.as_ref().and_then(|it| it.own_materials());
    own.unwrap_or_default().to_vec()
}

/// Whether the materials of a mesh are those of its file.
fn is_unset(list: &[Value]) -> bool {
    let mut all = list.iter();
    all.all(|it| it.as_text().is_some_and(str::is_empty))
}

/// What the slots of a mesh show that has so many in its file.
fn shown_materials(list: &[Value], own: &[String]) -> Vec<Value> {
    let shown = |at| Value::Text(material_of(list, own, at).into());
    (0..own.len()).map(shown).collect()
}

/// Where a mesh has its materials.
fn materials() -> [Step; 1] {
    [Step::Field("material_paths".into())]
}

/// What `asked`, one after another, makes of the components in `doc`. Nothing is written.
struct Outcome<'a> {
    parts: Vec<(Uuid, Edited)>,
    left_out: Vec<(&'a Asked, &'static str)>,
}

impl<'a> Outcome<'a> {
    fn of(doc: &SceneDocument, asked: &[&'a Asked]) -> Self {
        let found = doc.find_all(&asked.iter().map(|it| it.id).collect());
        Self::with(doc, asked, &found)
    }

    fn with(doc: &SceneDocument, asked: &[&'a Asked], found: &Objects) -> Self {
        let mut parts: Vec<(Uuid, Edited)> = Vec::new();
        let mut places: HashMap<Uuid, Vec<usize>> = HashMap::new();
        let mut left_out: Vec<(&Asked, _)> = Vec::new();
        for &asked in asked {
            // The last word on a place counts.
            left_out.retain(|(it, _)| !it.is_at(asked));
            let Some(&entity) = found.get(&asked.id) else {
                left_out.push((asked, "the entity is not in the scene any more"));
                continue;
            };
            let of_it = places.entry(asked.id).or_default();
            let known = of_it.iter().find(|at| *parts[**at].1.part() == asked.part);
            let at = known.copied().unwrap_or_else(|| {
                parts.push((asked.id, Edited::read(doc, entity, &asked.part)));
                of_it.push(parts.len() - 1);
                parts.len() - 1
            });
            match asked.put(doc, &parts[at].1) {
                Ok(next) => parts[at].1 = next,
                Err(why) => left_out.push((asked, why)),
            }
        }
        parts.retain(|(_, part)| part.differs());
        Self { parts, left_out }
    }

    /// The edit that does it.
    fn command(&self, what: impl Into<String>) -> ChangeCommand {
        let mut changes = Vec::new();
        for (id, part) in &self.parts {
            let (Some(old), Some(new)) = (part.before(), part.value()) else {
                continue;
            };
            changes.extend(old.changes_to(new).into_iter().map(|put| Change {
                id: *id,
                part: part.part().clone(),
                value: new.at(&put.path).cloned(),
                path: put.path,
            }));
        }
        ChangeCommand::new(changes, what).at_once()
    }
}

/// An edit of the game that runs.
struct Edit {
    /// The way back, while it is done.
    back: ChangeCommand,
    /// What a redo does, and Keep.
    asked: Vec<Asked>,
    /// The objects whose place or body it changes. The way back does not say it of the parts
    /// of an instance: there it is a list of overrides.
    bodies: HashSet<Uuid>,
}

impl Edit {
    /// `later` is another step of it.
    fn take_in(&mut self, later: Self, doc: &SceneDocument) {
        self.back.take_in(later.back, doc);
        self.back.narrow(doc);
        self.bodies.extend(later.bodies);
        for (at, asked) in later.asked.into_iter().enumerate() {
            // The steps of a drag have the same places.
            let same = self.asked.get(at).is_some_and(|it| it.is_at(&asked));
            let at = match same {
                true => Some(at),
                false => self.asked.iter().position(|it| it.is_at(&asked)),
            };
            match at {
                Some(at) => self.asked[at].take_in(asked),
                None => self.asked.push(asked),
            }
        }
    }
}

/// The edits of one game, with an undo that lasts as long. An undo takes back what somebody
/// gave, and nothing that the game did since; what the game took away is skipped.
#[derive(Default)]
pub struct PlayEdits {
    done: Vec<Edit>,
    undone: Vec<Edit>,
    /// The one that goes on.
    open: Option<Edit>,
    ended: Vec<String>,
}

impl PlayEdits {
    /// Does `step`, for values alone: nothing comes, goes or gets a name. The steps at one
    /// place are one edit until [`finish`](Self::finish).
    pub fn edit(&mut self, mut step: ChangeCommand, doc: &mut SceneDocument) -> Result<(), String> {
        if !step.is_of_values() {
            return Err("only values can change while the game runs".into());
        }
        if !(self.open.as_ref()).is_some_and(|open| open.back.goes_on_with(&step)) {
            self.finish();
        }
        let (asked, bodies) = (asked_by(&step, doc), step.bodies());
        step.apply(doc)?;
        if step.did_nothing() {
            return Ok(());
        }
        step.narrow(doc);
        let edit = Edit {
            back: step,
            asked,
            bodies,
        };
        match &mut self.open {
            Some(open) => open.take_in(edit, doc),
            None => self.open = Some(edit),
        }
        Ok(())
    }

    /// Ends the edit that goes on. Without a change in the end it was none.
    pub fn finish(&mut self) {
        let Some(edit) = self.open.take().filter(|it| !it.back.did_nothing()) else {
            return;
        };
        self.ended.push(edit.back.description().to_string());
        self.done.push(edit);
        self.undone.clear();
    }

    /// What the edits did that ended since the last call.
    pub fn take_ended(&mut self) -> Vec<String> {
        std::mem::take(&mut self.ended)
    }

    /// The edit that an undo takes back.
    pub fn undo_description(&self) -> Option<&str> {
        let last = self.open.as_ref().or(self.done.last());
        last.map(|edit| edit.back.description())
    }

    pub fn redo_description(&self) -> Option<&str> {
        self.undone.last().map(|edit| edit.back.description())
    }

    /// The objects whose bodies the next undo changes.
    pub fn undo_bodies(&self, doc: &SceneDocument) -> HashSet<Uuid> {
        // The ones that it skips are those that `undo` does.
        let mut edits = self.done.iter().chain(&self.open).rev();
        let next = edits.find(|edit| edit.back.has_place(doc));
        next.map(|edit| edit.bodies.clone()).unwrap_or_default()
    }

    pub fn redo_bodies(&self, doc: &SceneDocument) -> HashSet<Uuid> {
        let does_something = |edit: &&Edit| {
            let asked: Vec<_> = edit.asked.iter().collect();
            !Outcome::of(doc, &asked).parts.is_empty()
        };
        let next = self.undone.iter().rev().find(does_something);
        next.map(|edit| edit.bodies.clone()).unwrap_or_default()
    }

    /// Nothing when there is nothing to undo.
    pub fn undo(&mut self, doc: &mut SceneDocument) -> Result<Option<Done>, String> {
        self.finish();
        while let Some(mut edit) = self.done.pop() {
            edit.back.drop_gone(doc);
            let is_gone = edit.back.did_nothing();
            let result = edit.back.revert(doc);
            let description = edit.back.description().to_string();
            // Also after an error: the next undo goes on with the edit before it.
            self.undone.push(edit);
            let new = result?;
            if !is_gone {
                return Ok(Some(Done { description, new }));
            }
        }
        Ok(None)
    }

    /// Nothing when there is nothing to redo. It gives what somebody gave, whatever the game
    /// had there when it was undone.
    pub fn redo(&mut self, doc: &mut SceneDocument) -> Result<Option<Done>, String> {
        self.finish();
        while let Some(mut edit) = self.undone.pop() {
            let outcome = Outcome::of(doc, &edit.asked.iter().collect::<Vec<_>>());
            let is_gone = outcome.parts.is_empty();
            let description = edit.back.description().to_string();
            edit.back = outcome.command(description.clone());
            let result = edit.back.apply(doc);
            edit.back.narrow(doc);
            self.done.push(edit);
            let new = result?;
            if !is_gone {
                return Ok(Some(Done { description, new }));
            }
        }
        Ok(None)
    }

    /// What was there in these objects before somebody changed it, where that is not so now.
    pub fn was_before(
        &self,
        scene: SceneView<'_>,
        registry: &ComponentRegistry,
        of: &[Entity],
    ) -> Vec<WasBefore> {
        let edits = self.done.iter().chain(&self.open);
        let mut all: Vec<WasBefore> = Vec::new();
        for (id, part, put) in edits.flat_map(|edit| edit.back.changes()) {
            let Part::Component(key) = part else {
                continue;
            };
            let is_known = |it: &WasBefore| {
                it.id == *id && it.component == *key && put.path.starts_with(&it.path)
            };
            // The first edit of a place has what was there when the game began.
            if all.iter().any(is_known) {
                continue;
            }
            all.push(WasBefore {
                id: *id,
                component: key.clone(),
                path: put.path.clone(),
                old: match &put.new {
                    New::Value { value, .. } => Some(value.clone()),
                    _ => None,
                },
            });
        }
        let ids: Vec<_> = of.iter().map(|it| scene.id_of(*it)).collect();
        let is_so = |it: &WasBefore| {
            let at = ids.iter().position(|id| *id == Some(it.id))?;
            let component = registry.get(&it.component)?;
            let now = component.read(scene.world(), of[at])?;
            Some(now.at(&it.path) == it.old.as_ref())
        };
        all.retain(|it| is_so(it) == Some(false));
        all
    }

    /// What is different with them from the scene `doc`, which is as it was before the game.
    pub fn changed(mut self, doc: &SceneDocument) -> PlayChanges {
        self.finish();
        let mut asked: Vec<Asked> = Vec::new();
        for next in self.done.into_iter().flat_map(|edit| edit.asked) {
            // The angles of a rotation make one, and are none by themselves.
            let last = asked.iter_mut().rev().find(|it| it.is_at(&next));
            match last {
                Some(last)
                    if matches!((&last.given, &next.given), (Given::Turn(_), Given::Turn(_))) =>
                {
                    last.take_in(next);
                }
                _ => asked.extend(next.each_item(doc)),
            }
        }
        // The game made the others.
        let found = doc.find_all(&asked.iter().map(|it| it.id).collect());
        asked.retain(|it| found.contains_key(&it.id));
        let name = |(id, entity): (&Uuid, &Entity)| {
            let name = doc.world.get::<&Name>(*entity);
            (
                *id,
                name.map_or_else(|_| "Unnamed".into(), |name| name.0.clone()),
            )
        };
        let names = found.iter().map(name).collect();
        let mut changes = PlayChanges {
            is_dropped: vec![false; asked.len()],
            asked,
            names,
            rows: Vec::new(),
        };
        changes.forget_taken_back(doc, &found);
        changes.look_again(doc);
        changes
    }
}

/// A place that somebody changed while the game runs, and what was there.
#[derive(Debug, Clone, PartialEq)]
pub struct WasBefore {
    pub id: Uuid,
    pub component: schema::Name,
    pub path: Vec<Step>,
    pub old: Option<Value>,
}

/// A field that has another value since the game.
#[derive(Debug, Clone)]
pub struct PlayChange {
    /// The names of the object and the component, and what the row of the field is called.
    pub object: String,
    pub component: String,
    pub field: String,
    /// `None` where there was nothing.
    pub old: Option<Value>,
    pub now: Option<Value>,
    /// Why the scene cannot have it. Then it is as before.
    pub left_out: Option<&'static str>,
    /// It has its check: [`PlayChanges::keep`] brings it into the scene.
    pub is_kept: bool,
    place: Place,
    /// If one line has room for its values: how they are written.
    pub(super) kind: Option<Field>,
}

impl PlayChange {
    /// The object, the component, and the path in that.
    pub fn place(&self) -> (Uuid, &str, &[Step]) {
        let (id, part, path) = &self.place;
        let key = match part {
            Part::Component(key) => key,
            _ => "",
        };
        (*id, key, path)
    }
}

/// Whether two rows are about the same, or one is about a part of the other.
fn is_same_row(a: &Place, b: &Place) -> bool {
    (a.0, &a.1) == (b.0, &b.1) && (a.2.starts_with(&b.2) || b.2.starts_with(&a.2))
}

/// What was changed while the game ran, until somebody keeps it or lets it go.
#[derive(Debug, Clone, Default)]
pub struct PlayChanges {
    asked: Vec<Asked>,
    /// Those of them that somebody took the check from.
    is_dropped: Vec<bool>,
    /// Those of the objects, also once they are gone.
    names: HashMap<Uuid, String>,
    rows: Vec<PlayChange>,
}

impl PlayChanges {
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &PlayChange> {
        self.rows.iter()
    }

    /// How many [`keep`](Self::keep) brings into the scene.
    pub fn kept(&self) -> usize {
        self.iter().filter(|it| it.is_kept).count()
    }

    /// How many it could bring in.
    pub fn can_keep(&self) -> usize {
        self.iter().filter(|it| it.left_out.is_none()).count()
    }

    /// Finds out what is different from the scene as it is now.
    pub fn look_again(&mut self, doc: &SceneDocument) {
        let all: Vec<&Asked> = self.asked.iter().collect();
        let mut rows = self.rows_of(doc, &all);
        rows.iter_mut().for_each(|it| it.is_kept = false);
        // The list keeps all rows, and each says what Keep would do now.
        for row in self.rows_of(doc, &self.wanted()) {
            if row.left_out.is_some() {
                continue;
            }
            match rows.iter_mut().find(|it| it.place == row.place) {
                Some(it) => *it = row,
                None => rows.push(row),
            }
        }
        self.rows = rows;
    }

    /// Forgets the numbers that somebody gave and then took back by hand: the last one is what
    /// the scene has. The list does not show them, and once the scene has another one there it
    /// would be lost. One that something else is different for stays.
    fn forget_taken_back(&mut self, doc: &SceneDocument, found: &Objects) {
        // Each component alone: nothing in another one goes along with it.
        let mut components: HashMap<(Uuid, String), Vec<(usize, Asked)>> = HashMap::new();
        let mut left = Vec::new();
        for (at, asked) in std::mem::take(&mut self.asked).into_iter().enumerate() {
            match &asked.part {
                Part::Component(key) => {
                    let of_it = components.entry((asked.id, key.to_string())).or_default();
                    of_it.push((at, asked));
                }
                _ => left.push((at, asked)),
            }
        }
        for mut asked in components.into_values() {
            self.forget_in(&mut asked, doc, found);
            left.append(&mut asked);
        }
        left.sort_by_key(|(at, _)| *at);
        self.asked = left.into_iter().map(|(_, asked)| asked).collect();
        self.is_dropped = vec![false; self.asked.len()];
    }

    /// The same for `all` that was asked for one component.
    fn forget_in(&self, all: &mut Vec<(usize, Asked)>, doc: &SceneDocument, found: &Objects) {
        // The last word on each part of a place.
        let mut last: Vec<Asked> = Vec::new();
        for (_, asked) in &*all {
            match last.iter_mut().find(|it| it.is_at(asked)) {
                Some(it) => it.take_in(asked.clone()),
                None => last.push(asked.clone()),
            }
        }
        for of in last {
            for slot in of.slots_as_in(doc, found) {
                let without = all.iter().filter_map(|(at, it)| match it.is_at(&of) {
                    true => Some((*at, it.without_slot(slot)?)),
                    false => Some((*at, it.clone())),
                });
                let without: Vec<_> = without.collect();
                let rows = |asked: &[(usize, Asked)]| {
                    let asked: Vec<&Asked> = asked.iter().map(|(_, it)| it).collect();
                    let own = all.iter().map(|(_, it)| it);
                    let rows = self.rows_with(doc, &asked, own, found).into_iter();
                    let rows = rows.map(|it| (it.place, it.now, it.left_out));
                    rows.collect::<Vec<_>>()
                };
                // Nothing goes along with an angle, and the rest is not the same to the last digit.
                let is_angle = matches!(of.given, Given::Turn(_));
                if is_angle || rows(&without) == rows(all) {
                    *all = without;
                }
            }
        }
    }

    /// Those that have their check.
    fn wanted(&self) -> Vec<&Asked> {
        let all = self.asked.iter().zip(&self.is_dropped);
        all.filter_map(|(it, is_dropped)| (!is_dropped).then_some(it))
            .collect()
    }

    /// Gives a row its check, or takes it away. What cannot be without the others comes and
    /// goes with them: [`PlayChange::is_kept`] says what became of each.
    pub fn set_kept(&mut self, row: usize, is_kept: bool, doc: &SceneDocument) {
        let Some(row) = self.rows.get(row) else {
            return;
        };
        if row.left_out.is_some() || row.is_kept == is_kept {
            return;
        }
        let place = row.place.clone();
        let count = self.asked.len();
        let is_beside = |at: &usize| {
            let asked = &self.asked[*at];
            (asked.id, &asked.part) == (place.0, &place.1)
        };
        // Those of the row itself, and then what may have taken it along. The last word first.
        let own: Vec<usize> = (0..count)
            .filter(|at| self.asked[*at].is_about(&place))
            .rev()
            .collect();
        let beside: Vec<usize> = (0..count).filter(is_beside).rev().collect();
        if is_kept {
            let whole = self.rows_of(doc, &self.asked.iter().collect::<Vec<_>>());
            let wanted = whole.into_iter().find(|it| it.place == place);
            for group in [own, beside] {
                group.iter().for_each(|at| self.is_dropped[*at] = false);
                let now = self.now_at(doc, &place);
                if now == wanted.as_ref().map(|it| it.now.clone()) {
                    break;
                }
            }
        } else {
            self.drop_at(doc, &place, [own, beside]);
        }
        self.look_again(doc);
    }

    /// Gives all rows their check, or takes it away.
    pub fn set_all_kept(&mut self, is_kept: bool, doc: &SceneDocument) {
        self.is_dropped.fill(!is_kept);
        self.look_again(doc);
    }

    /// As few as it takes for the scene to stay as it is there.
    fn drop_at(&mut self, doc: &SceneDocument, place: &Place, groups: [Vec<usize>; 2]) {
        for group in &groups {
            let group = group.iter().copied().filter(|at| !self.is_dropped[*at]);
            for at in group.collect::<Vec<_>>() {
                self.is_dropped[at] = true;
                if self.now_at(doc, place).is_none() {
                    return;
                }
                self.is_dropped[at] = false;
            }
        }
        for at in groups.into_iter().flatten() {
            self.is_dropped[at] = true;
            if self.now_at(doc, place).is_none() {
                return;
            }
        }
    }

    /// What Keep would write there now. `None`: nothing.
    fn now_at(&self, doc: &SceneDocument, place: &Place) -> Option<Option<Value>> {
        let beside = |it: &&Asked| (it.id, &it.part) == (place.0, &place.1);
        let wanted: Vec<&Asked> = self.wanted().into_iter().filter(beside).collect();
        let mut rows = self.rows_of(doc, &wanted).into_iter();
        let row = rows.find(|it| it.place == *place && it.left_out.is_none());
        row.map(|it| it.now)
    }

    /// What `asked` makes of the scene, and what of it that cannot have.
    fn rows_of(&self, doc: &SceneDocument, asked: &[&Asked]) -> Vec<PlayChange> {
        let found = doc.find_all(&asked.iter().map(|it| it.id).collect());
        self.rows_with(doc, asked, self.asked.iter(), &found)
    }

    /// `own`: those that know the materials of a mesh.
    fn rows_with<'a>(
        &self,
        doc: &SceneDocument,
        asked: &[&Asked],
        own: impl Iterator<Item = &'a Asked>,
        found: &Objects,
    ) -> Vec<PlayChange> {
        let outcome = Outcome::with(doc, asked, found);
        // The last one counts.
        let own = own.filter(|it| !it.own.is_empty());
        let own: HashMap<Uuid, &[String]> = own.map(|it| (it.id, &it.own[..])).collect();
        let mut rows = Vec::new();
        for (id, part) in &outcome.parts {
            let Part::Component(key) = part.part() else {
                continue;
            };
            let Some(component) = doc.registry.get(key) else {
                continue;
            };
            let own = own.get(id).copied().unwrap_or_default();
            let places = differences(component.ty, part, own).into_iter();
            rows.extend(places.map(|(path, old, now)| PlayChange {
                object: self.name_of(*id),
                component: label_of(key),
                field: words_of_row(component.ty, without_only(part, &path)),
                old,
                now,
                left_out: None,
                is_kept: true,
                kind: line_of(component.ty, &path),
                place: (*id, part.part().clone(), path),
            }));
        }
        for (asked, why) in &outcome.left_out {
            let Part::Component(key) = &asked.part else {
                continue;
            };
            let ty = doc.registry.get(key).map(|it| it.ty);
            let row = PlayChange {
                object: self.name_of(asked.id),
                component: label_of(key),
                field: ty.map_or_else(String::new, |ty| words_of_row(ty, &asked.path)),
                old: None,
                now: None,
                left_out: Some(why),
                is_kept: false,
                kind: None,
                place: (asked.id, asked.part.clone(), asked.path.clone()),
            };
            // With the others of its component.
            let is_beside =
                |it: &PlayChange| (&it.object, &it.component) == (&row.object, &row.component);
            let at = rows
                .iter()
                .rposition(is_beside)
                .map_or(rows.len(), |at| at + 1);
            rows.insert(at, row);
        }
        rows
    }

    fn name_of(&self, id: Uuid) -> String {
        self.names.get(&id).cloned().unwrap_or_default()
    }

    /// The edit of the scene that brings in all that has its check, that it has a place for and
    /// that is different: `None` if nothing is. What each does is as if somebody did it in the
    /// Inspector now, so the values fit together, and what was changed since Stop stays.
    ///
    /// It is never more than what was offered when somebody last looked: another value of the
    /// scene can make a difference of what was none then. That loses its check.
    pub fn keep(&mut self, doc: &SceneDocument) -> Option<ChangeCommand> {
        let offered = self.iter().filter(|it| it.is_kept);
        let offered: Vec<Place> = offered.map(|it| it.place.clone()).collect();
        self.look_again(doc);
        loop {
            let wanted = self.wanted();
            // What only goes along with another one fits that to the scene.
            let is_new = |it: &PlayChange| {
                it.is_kept
                    && !offered.iter().any(|place| is_same_row(place, &it.place))
                    && wanted.iter().any(|asked| asked.is_about(&it.place))
            };
            let Some(row) = self.rows.iter().position(is_new) else {
                break;
            };
            self.set_kept(row, false, doc);
        }
        let mut kept = self.iter().filter(|it| it.is_kept);
        let first = kept.next()?;
        let what = match kept.count() {
            0 => format!("Keep {} of {}", first.field, first.object),
            others => format!("Keep {} Values from Play", others + 1),
        };
        Some(Outcome::of(doc, &self.wanted()).command(what))
    }

    /// What to tell about the values that are left out, if there are any.
    pub fn left_out(&self) -> Option<String> {
        let mut all = self.iter();
        let (first, why) = all.find_map(|it| Some((it, it.left_out?)))?;
        let others = all.filter(|it| it.left_out.is_some()).count();
        let others = match others {
            0 => String::new(),
            1 => " One more is left out, too".into(),
            count => format!(" {count} more are left out, too"),
        };
        let (field, object) = (&first.field, &first.object);
        let end = if others.is_empty() { "" } else { "." };
        Some(format!(
            "{field} of {object} is left out: {why}{end}{others}"
        ))
    }
}

/// How long something that was discarded or kept can come back.
const ANSWERED: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    /// For an answer.
    Waits,
    /// The same, with the list of them open.
    Listed,
    /// Since then.
    Discarded(Instant),
    /// So many, since then, which brought the scene into this state.
    Kept(usize, Instant, State),
}

/// What was changed while the game ran in a scene, from Stop until somebody has decided. Only
/// [`PlayChanges::keep`] makes an edit of it: nothing here writes to the scene.
#[derive(Debug)]
pub struct AfterPlay {
    scene: SceneId,
    pub changes: PlayChanges,
    stage: Stage,
}

impl AfterPlay {
    pub fn new(scene: SceneId, changes: PlayChanges) -> Self {
        Self {
            scene,
            changes,
            stage: Stage::Waits,
        }
    }

    pub fn scene(&self) -> SceneId {
        self.scene
    }

    pub fn is_in(&self, scene: SceneId) -> bool {
        self.scene == scene
    }

    pub fn show(&mut self) {
        self.stage = Stage::Listed;
    }

    /// Closes the list, for an answer later.
    pub fn close(&mut self) {
        self.stage = Stage::Waits;
    }

    pub fn is_listed(&self) -> bool {
        self.stage == Stage::Listed
    }

    pub fn discard(&mut self, now: Instant) {
        if !self.is_discarded() {
            self.stage = Stage::Discarded(now);
        }
    }

    pub fn is_discarded(&self) -> bool {
        matches!(self.stage, Stage::Discarded(_))
    }

    /// `state`: that of the scene, which has them now.
    pub fn keep(&mut self, now: Instant, state: State) {
        self.stage = Stage::Kept(self.changes.kept(), now, state);
    }

    /// How many were kept.
    pub fn kept(&self) -> Option<usize> {
        match self.stage {
            Stage::Kept(count, ..) => Some(count),
            _ => None,
        }
    }

    /// Nobody has answered yet.
    pub fn waits(&self) -> bool {
        matches!(self.stage, Stage::Waits | Stage::Listed)
    }

    /// The scene may be another one by now.
    pub fn bring_back(&mut self, doc: &SceneDocument) {
        self.changes.look_again(doc);
        self.stage = Stage::Waits;
    }

    /// Whether it is too late to bring it back. `state`: that of its scene, where another edit
    /// may have come after the one that kept them.
    pub fn is_over(&self, now: Instant, state: State) -> bool {
        match self.stage {
            Stage::Discarded(since) => now.duration_since(since) >= ANSWERED,
            Stage::Kept(_, since, kept) => now.duration_since(since) >= ANSWERED || kept != state,
            _ => false,
        }
    }
}

type Difference = (Vec<Step>, Option<Value>, Option<Value>);

/// The places in a component of the type `ty` that are different, with both values. Of a list
/// with as many items as before these are the items. `own`: the materials of the mesh, which
/// slots show that have none.
fn differences(ty: &Type, part: &Edited, own: &[String]) -> Vec<Difference> {
    let (Some(old), Some(new)) = (part.before(), part.value()) else {
        return Vec::new();
    };
    let has_mesh = |of: &Value| of.field("mesh_path") == new.field("mesh_path");
    let own = if has_mesh(old) { own } else { &[] };
    let mut all = Vec::new();
    for put in old.changes_to(new) {
        let (before, now) = (old.at(&put.path), new.at(&put.path));
        let is_list = matches!(ty.kind_at(&put.path), Some(Kind::List(_)));
        let items: Vec<_> = match (before, now) {
            (Some(Value::List(before)), Some(Value::List(now))) if put.path == materials() => {
                let count = before.len().max(now.len()).max(own.len());
                let shown = |list, at| Some(Value::Text(material_of(list, own, at).into()));
                let slots = (0..count).map(|at| (shown(before, at), shown(now, at)));
                slots.collect()
            }
            (Some(Value::List(before)), Some(Value::List(now)))
                if is_list && before.len() == now.len() =>
            {
                let items = before.iter().cloned().zip(now.iter().cloned());
                items.map(|(old, new)| (Some(old), Some(new))).collect()
            }
            _ => {
                all.push((put.path, before.cloned(), now.cloned()));
                continue;
            }
        };
        let items = items.into_iter().enumerate();
        all.extend(
            items
                .filter(|(_, (old, new))| old != new)
                .map(|(at, (old, new))| {
                    let path = [&put.path[..], &[Step::Index(at)]].concat();
                    (path, old, new)
                }),
        );
    }
    all
}

/// The place of a list instead of that of its only item, which needs no number.
fn without_only<'a>(part: &Edited, path: &'a [Step]) -> &'a [Step] {
    let Some((Step::Index(0), list)) = path.split_last() else {
        return path;
    };
    match part.value().and_then(|value| value.at(list)) {
        Some(Value::List(items)) if items.len() == 1 => list,
        _ => path,
    }
}

/// How the value at `path` is written, if one line has room for it.
fn line_of(ty: &Type, path: &[Step]) -> Option<Field> {
    let Some(Step::Index(_)) = path.last() else {
        return field_at(ty, path).cloned();
    };
    let kind = ty.kind_at(path)?;
    let is_long = matches!(kind, Kind::Type(_) | Kind::List(_) | Kind::Map(_));
    (!is_long).then(|| Field::new("item", kind.clone(), Value::None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::assets::asset_source::AssetFiles;
    use crate::engine::ecs::components::{EntityGuid, PointLight};
    use crate::engine::ecs::guid::LOOKS;
    use crate::engine::editor::document::Roots;

    /// A look at a large scene is slow, and somebody can change many objects at once.
    #[test]
    fn stop_looks_at_the_scene_as_often_for_many_objects_as_for_one() {
        let looks_for = |count: usize| {
            let registry = ComponentRegistry::engine();
            let (mut world, mut roots) = (hecs::World::new(), Roots::default());
            let ids: Vec<EntityGuid> = (0..count).map(|_| EntityGuid::new()).collect();
            for id in &ids {
                world.spawn((id.clone(), PointLight::default()));
            }
            let doc = &mut SceneDocument {
                world: &mut world,
                roots: &mut roots,
                registry: &registry,
                files: &AssetFiles::in_folder("none"),
                path: "",
            };
            let mut edits = PlayEdits::default();
            let usual = PointLight::default().intensity;
            for intensity in [usual + 1.0, usual] {
                let changes = ids.iter().map(|id| Change {
                    id: id.0,
                    part: Part::Component("PointLight".into()),
                    path: vec![Step::Field("intensity".into())],
                    value: Some(intensity.to_value()),
                });
                let step = ChangeCommand::new(changes.collect(), "Set");
                edits.edit(step, doc).expect("set");
                edits.finish();
            }
            LOOKS.set(0);
            let changes = edits.changed(doc);
            assert!(changes.is_empty() && changes.asked.is_empty());
            LOOKS.get()
        };
        assert_eq!(looks_for(20), looks_for(1));
    }
}
