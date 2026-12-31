//! What somebody changes in the Inspector while the game runs. It has a history of its own,
//! which ends at Stop: the scene comes back as it was, and with it its history. What was
//! changed can then go into the scene as one edit, see [`PlayChanges::keep`].

use hecs::Entity;
use schema::{Field, New, Step as At, Value};
use uuid::Uuid;

use super::commands::{Change, ChangeCommand, Command, CommandHistory, Done, Edited, Part};
use super::document::SceneDocument;
use super::instance_look::field_at;
use super::row_layout::label_of;
use super::rows::words_of;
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

/// [`CommandHistory::undo`] or [`CommandHistory::redo`].
pub type Step = fn(&mut CommandHistory, &mut SceneDocument) -> Result<Option<Done>, String>;

/// The edits of one game.
pub struct PlayEdits {
    history: CommandHistory,
}

impl Default for PlayEdits {
    fn default() -> Self {
        // All of them: what the oldest one gave can still be kept.
        let history = CommandHistory::new(usize::MAX);
        Self { history }
    }
}

impl PlayEdits {
    pub fn history(&self) -> &CommandHistory {
        &self.history
    }

    /// As [`CommandHistory::edit`], for values alone: nothing comes, goes or gets a name.
    pub fn edit(&mut self, step: ChangeCommand, doc: &mut SceneDocument) -> Result<(), String> {
        let asked = step.asked();
        let found = doc.find_all(&asked.iter().map(|it| it.id).collect());
        for change in asked {
            let Part::Component(key) = &change.part else {
                return Err("only values can change while the game runs".into());
            };
            if change.path.is_empty() {
                return Err("components stay as they are while the game runs".into());
            }
            let entity = found.get(&change.id);
            let why = entity.and_then(|it| why_fixed(SceneView::new(doc.world), *it, key));
            if let Some(why) = why {
                return Err(why.into());
            }
        }
        self.history.edit(step, doc)
    }

    /// Ends the edit that goes on.
    pub fn finish(&mut self) {
        self.history.finish();
    }

    /// What the edits did that ended since the last call.
    pub fn take_ended(&mut self) -> Vec<String> {
        self.history.take_ended()
    }

    /// An undo or a redo.
    pub fn step(&mut self, step: Step, doc: &mut SceneDocument) -> Result<Option<Done>, String> {
        step(&mut self.history, doc)
    }

    /// What is different with them from the scene `doc`, which is as it was before the game.
    pub fn changed(mut self, doc: &SceneDocument) -> PlayChanges {
        self.history.finish();
        PlayChanges::of(doc, &self.history.asked())
    }
}

/// A field that has another value since the game.
#[derive(Debug, Clone)]
pub struct PlayChange {
    change: Change,
    /// The names of the object and the component, and what the row of the field is called.
    pub object: String,
    pub component: String,
    pub field: String,
    /// `None` where there was nothing.
    pub old: Option<Value>,
    /// If one line has room for its values: how they are written.
    pub(super) kind: Option<Field>,
}

impl PlayChange {
    pub fn now(&self) -> Option<&Value> {
        self.change.value.as_ref()
    }
}

/// What was changed while the game ran, until somebody keeps it or lets it go.
#[derive(Debug, Clone, Default)]
pub struct PlayChanges(Vec<PlayChange>);

impl PlayChanges {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &PlayChange> {
        self.0.iter()
    }

    /// Makes `asked` one after another, without writing anything. What has no place in the
    /// scene is left out: the game made the object, or a longer list.
    fn of(doc: &SceneDocument, asked: &[Change]) -> Self {
        let found = doc.find_all(&asked.iter().map(|it| it.id).collect());
        // Each part that is changed, before and after that, and where it is changed.
        let mut parts: Vec<(Uuid, Edited, Edited, Vec<&[At]>)> = Vec::new();
        for change in asked {
            let Some(&entity) = found.get(&change.id) else {
                continue;
            };
            let is_it = |(id, before, ..): &(Uuid, Edited, Edited, Vec<_>)| {
                *id == change.id && *before.part() == change.part
            };
            let at = parts.iter().position(is_it).unwrap_or_else(|| {
                let before = Edited::read(doc, entity, &change.part);
                parts.push((change.id, before.clone(), before, Vec::new()));
                parts.len() - 1
            });
            let (_, _, now, places) = &mut parts[at];
            let mut next = now.clone();
            let new = match &change.value {
                Some(value) => New::Value {
                    value: value.clone(),
                    before: Vec::new(),
                },
                None => New::Nothing,
            };
            if next.put(&change.path, new).is_err() || next.check(doc).is_err() {
                continue;
            }
            *now = next;
            // A list is one value: its items have no names of their own.
            let is_index = |step: &At| matches!(step, At::Index(_));
            let end = change.path.iter().position(is_index);
            places.push(&change.path[..end.unwrap_or(change.path.len())]);
        }
        let mut rows = Vec::new();
        for (id, before, now, places) in &parts {
            for (at, place) in places.iter().enumerate() {
                // Once each, and not with one that has it all.
                let is_inside = |it: &&[At]| it.len() < place.len() && place.starts_with(it);
                if places.iter().any(is_inside) || places[..at].contains(place) {
                    continue;
                }
                rows.extend(row(doc, *id, (before, now), place));
            }
        }
        Self(rows)
    }

    /// The edit of the scene that brings them all in, of those that still have a place there
    /// and are different: `None` if none is.
    pub fn keep(&self, doc: &SceneDocument) -> Option<ChangeCommand> {
        let changes: Vec<_> = self.iter().map(|it| it.change.clone()).collect();
        let left = Self::of(doc, &changes);
        let what = match &left.0[..] {
            [] => return None,
            [one] => format!("Keep {} of {}", one.field, one.object),
            all => format!("Keep {} Values from Play", all.len()),
        };
        let changes = left.0.into_iter().map(|it| it.change).collect();
        Some(ChangeCommand::new(changes, what).at_once())
    }
}

/// What is different at `place`.
fn row(
    doc: &SceneDocument,
    id: Uuid,
    (before, now): (&Edited, &Edited),
    place: &[At],
) -> Option<PlayChange> {
    let Part::Component(key) = before.part() else {
        return None;
    };
    let at = |edited: &Edited| edited.value()?.at(place).cloned();
    let (old, new) = (at(before), at(now));
    if old == new {
        return None;
    }
    let ty = doc.registry.get(key)?.ty;
    let entity = doc.find(id)?;
    let name = doc.world.get::<&Name>(entity);
    Some(PlayChange {
        object: name.map_or_else(|_| "Unnamed".into(), |name| name.0.clone()),
        component: label_of(key),
        field: words_of(ty, place),
        old,
        kind: field_at(ty, place).cloned(),
        change: Change {
            id,
            part: before.part().clone(),
            path: place.to_vec(),
            value: new,
        },
    })
}
