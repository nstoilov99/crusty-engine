//! What somebody changes in the Inspector while the game runs. It has a history of its own,
//! which ends at Stop: the scene comes back as it was, and with it its history. What was
//! changed can then go into the scene as one edit, see [`PlayChanges::keep`].

use std::collections::HashMap;

use glam::Quat;
use hecs::Entity;
use schema::{Data, Field, Kind, New, Step, Type, Value};
use uuid::Uuid;

use super::commands::{Change, ChangeCommand, Command, Done, Edited, Part, Turn};
use super::component_looks::take_along;
use super::document::SceneDocument;
use super::edits::words_of_row;
use super::inspector_crusty::material_of;
use super::inspector_panel::{euler_degrees_to_quaternion, quaternion_to_euler_degrees};
use super::instance_look::field_at;
use super::row_layout::label_of;
use crate::engine::ecs::components::MeshRenderer;
use crate::engine::ecs::{Name, SceneView};
use crate::engine::physics::RigidBody;
use crate::engine::scene::links::TRANSFORM;

/// Why the component `key` of `entity` cannot be changed while the game runs. Physics makes a
/// body anew when something that it is made of changes, and that is also its place: all that
/// has moved would jump.
pub fn why_fixed(scene: SceneView<'_>, entity: Entity, key: &str) -> Option<&'static str> {
    match key {
        "RigidBody" | "Collider" => {
            Some("Physics uses this while the game runs. Stop the game to change it")
        }
        TRANSFORM if scene.has::<RigidBody>(entity) => {
            Some("Physics moves this object while the game runs. Stop the game to change it")
        }
        _ => None,
    }
}

/// What somebody gave for a place. Of a vector or a list only the parts that they changed: the
/// game may have moved the others.
#[derive(Debug, Clone)]
enum Given {
    Whole(Option<Value>),
    Items(Vec<Option<Value>>),
    Turn(Turn),
}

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
        let value = match (&self.given, old.at(&self.path)) {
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
            return Err("it names an object that is not in the scene");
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
        let now = component.read(doc.world, *found.get(id)?)?;
        match (value, now.at(&put.path)?) {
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
        let mesh = entity.and_then(|it| doc.world.get::<&MeshRenderer>(*it).ok());
        let own = mesh.as_ref().and_then(|it| it.own_materials());
        Asked {
            id: *id,
            part: part.clone(),
            path: put.path.clone(),
            given,
            own: own.unwrap_or_default().to_vec(),
        }
    });
    asked.collect()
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
    fn of(doc: &SceneDocument, asked: &'a [Asked]) -> Self {
        let found = doc.find_all(&asked.iter().map(|it| it.id).collect());
        let mut parts: Vec<(Uuid, Edited)> = Vec::new();
        let mut places: HashMap<Uuid, Vec<usize>> = HashMap::new();
        let mut left_out: Vec<(&Asked, _)> = Vec::new();
        for asked in asked {
            // The last word on a place counts.
            left_out.retain(|(it, _)| !it.is_at(asked));
            let Some(&entity) = found.get(&asked.id) else {
                left_out.push((asked, "the object is not in the scene any more"));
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
}

impl Edit {
    /// `later` is another step of it.
    fn take_in(&mut self, later: Self, doc: &SceneDocument) {
        self.back.take_in(later.back, doc);
        self.back.narrow(doc);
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
        let changes = step.changes();
        let found = doc.find_all(&changes.iter().map(|(id, ..)| *id).collect());
        for (id, part, put) in changes {
            let Part::Component(key) = part else {
                return Err("only values can change while the game runs".into());
            };
            if put.path.is_empty() {
                return Err("components stay as they are while the game runs".into());
            }
            let entity = found.get(id);
            let why = entity.and_then(|it| why_fixed(SceneView::new(doc.world), *it, key));
            if let Some(why) = why {
                return Err(why.into());
            }
        }
        if !(self.open.as_ref()).is_some_and(|open| open.back.goes_on_with(&step)) {
            self.finish();
        }
        let asked = asked_by(&step, doc);
        step.apply(doc)?;
        if step.did_nothing() {
            return Ok(());
        }
        step.narrow(doc);
        let edit = Edit { back: step, asked };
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
            let outcome = Outcome::of(doc, &edit.asked);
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
                _ => asked.push(next),
            }
        }
        // The game made the others.
        let found = doc.find_all(&asked.iter().map(|it| it.id).collect());
        asked.retain(|it| found.contains_key(&it.id));
        let name = |(id, entity): (Uuid, Entity)| {
            let name = doc.world.get::<&Name>(entity);
            (
                id,
                name.map_or_else(|_| "Unnamed".into(), |name| name.0.clone()),
            )
        };
        let names = found.into_iter().map(name).collect();
        let mut changes = PlayChanges {
            asked,
            names,
            rows: Vec::new(),
        };
        changes.look_again(doc);
        changes
    }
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
    /// If one line has room for its values: how they are written.
    pub(super) kind: Option<Field>,
}

/// What was changed while the game ran, until somebody keeps it or lets it go.
#[derive(Debug, Clone, Default)]
pub struct PlayChanges {
    asked: Vec<Asked>,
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

    /// Finds out what is different from the scene as it is now.
    pub fn look_again(&mut self, doc: &SceneDocument) {
        let outcome = Outcome::of(doc, &self.asked);
        let mut rows = Vec::new();
        for (id, part) in &outcome.parts {
            let Part::Component(key) = part.part() else {
                continue;
            };
            let Some(component) = doc.registry.get(key) else {
                continue;
            };
            let own = self.asked.iter().rev();
            let own = own.filter(|it| it.id == *id && !it.own.is_empty());
            let own = own.map(|it| &it.own[..]).next().unwrap_or_default();
            let places = differences(component.ty, part, own).into_iter();
            rows.extend(places.map(|(path, old, now)| PlayChange {
                object: self.name_of(*id),
                component: label_of(key),
                field: words_of_row(component.ty, without_only(part, &path)),
                old,
                now,
                left_out: None,
                kind: line_of(component.ty, &path),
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
                kind: None,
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
        self.rows = rows;
    }

    fn name_of(&self, id: Uuid) -> String {
        self.names.get(&id).cloned().unwrap_or_default()
    }

    /// The edit of the scene that brings in all that it has a place for and that is
    /// different: `None` if nothing is. What each does is as if somebody did it in the
    /// Inspector now, so the values fit together, and what was changed since Stop stays.
    pub fn keep(&mut self, doc: &SceneDocument) -> Option<ChangeCommand> {
        self.look_again(doc);
        let mut kept = self.iter().filter(|it| it.left_out.is_none());
        let first = kept.next()?;
        let what = match kept.count() {
            0 => format!("Keep {} of {}", first.field, first.object),
            others => format!("Keep {} Values from Play", others + 1),
        };
        Some(Outcome::of(doc, &self.asked).command(what))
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
