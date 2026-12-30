//! What the user edits in a panel. A panel gets a [`SceneView`], which cannot be written
//! to, and leaves its edits here. The host does them right after the panel is drawn, and
//! can undo them.
//!
//! ```ignore
//! fn draw(&mut self, ui: &mut Ui, _: Rect, ctx: &mut PluginPanelCtx<'_>) {
//!     let speed = ctx.scene.get::<&Door>(self.door).map_or(1.0, |door| door.speed);
//!     let mut now = speed;
//!     DragValue::new(&mut now).show(ui);
//!     if now != speed {
//!         let door = [self.door];
//!         let speed = vec![Step::Field("speed".into())];
//!         let edit = ctx.objects(&door).set("Door", speed, Some(now.to_value()));
//!         ctx.edits.extend(edit);
//!     }
//! }
//! ```

use crusty_gui::context::Ui;
use crusty_gui::input::Key;
use hecs::Entity;
use schema::{Step, Type, Value};
use uuid::Uuid;

use super::commands::{Change, ChangeCommand, Part};
use super::component_looks::{comes_with, conflict, take_along, ONE_IN_SCENE};
use super::picture::PictureChange;
use super::row_layout::label_of;
use super::rows::words_of;
use crate::engine::ecs::{ComponentRegistry, SceneView, Transform};

#[derive(Default)]
pub struct Edits {
    commands: Vec<ChangeCommand>,
    pictures: Vec<(Entity, PictureChange)>,
    /// The user made an edit in the panel, and still holds the pointer down or types: it
    /// goes on.
    is_held: bool,
    /// The same, from one frame to the next.
    went_on: bool,
}

impl Edits {
    /// Steps of a drag, or of a text that somebody types, are one entry of the undo
    /// history. For one that is an entry by itself: [`ChangeCommand::at_once`].
    pub fn push(&mut self, command: ChangeCommand) {
        self.commands.push(command);
    }

    pub fn change_picture(&mut self, entity: Entity, change: PictureChange) {
        self.pictures.push((entity, change));
    }

    /// Call this when the panel was drawn. Whoever draws the panel of a plugin does it.
    pub(crate) fn after_drawing(&mut self, ui: &Ui) {
        // A text field that made none, such as a filter, holds nothing.
        let held = ui.ctx().input.pointer_down || ui.ctx().text_focused();
        // Somebody goes to another field, or comes back to this one.
        let input = &ui.ctx().input;
        let went_on = self.went_on && !input.pointer_pressed && !input.key_pressed(Key::Tab);
        let mut new = self.commands.iter();
        self.went_on = held && (went_on || new.any(ChangeCommand::is_step));
        self.is_held = self.went_on;
    }

    /// What there is to do since the last call.
    pub fn take(&mut self) -> (Vec<ChangeCommand>, Vec<(Entity, PictureChange)>) {
        let pictures = std::mem::take(&mut self.pictures);
        (std::mem::take(&mut self.commands), pictures)
    }

    /// Whether an edit goes on. Also `false` when the panel was not drawn since the last
    /// call.
    pub fn take_held(&mut self) -> bool {
        std::mem::take(&mut self.is_held)
    }

    #[cfg(test)]
    pub(super) fn is_going_on(&self) -> bool {
        self.went_on
    }

    /// What goes on is over: something else changed the scene.
    pub fn let_go(&mut self) {
        (self.is_held, self.went_on) = (false, false);
    }
}

impl Extend<ChangeCommand> for Edits {
    fn extend<T: IntoIterator<Item = ChangeCommand>>(&mut self, commands: T) {
        self.commands.extend(commands);
    }
}

/// Objects that are edited together: all of them, or none.
#[derive(Clone, Copy)]
pub struct Targets<'a> {
    pub scene: SceneView<'a>,
    pub registry: &'a ComponentRegistry,
    pub entities: &'a [Entity],
}

impl Targets<'_> {
    /// Another value at `path` in their component `key`, with what that takes along. `None`
    /// for `value` takes away what is there. Nothing if one of them has no such place.
    pub fn set(&self, key: &str, path: Vec<Step>, value: Option<Value>) -> Option<ChangeCommand> {
        self.set_each(key, path, vec![value; self.entities.len()])
    }

    /// The same with a value for each of them, in their order.
    pub fn set_each(
        &self,
        key: &str,
        path: Vec<Step>,
        values: Vec<Option<Value>>,
    ) -> Option<ChangeCommand> {
        if values.len() != self.entities.len() {
            return None;
        }
        let component = self.registry.get(key)?;
        let part = Part::Component(component.ty.key.clone());
        let (mut changes, mut others) = (Vec::new(), Vec::new());
        for (&entity, value) in self.entities.iter().zip(values) {
            let id = self.scene.id_of(entity)?;
            let change = |path, value| Change {
                id,
                part: part.clone(),
                path,
                value,
            };
            let old = component.read(self.scene.world(), entity)?;
            let mut new = old.clone();
            if !new.put(&path, value) {
                return None;
            }
            take_along(component.ty, &path, &old, &mut new);
            changes.push(change(path.clone(), new.at(&path).cloned()));
            let along = old.changes_to(&new).into_iter();
            let along = along
                .map(|put| put.path)
                .filter(|at| !at.starts_with(&path));
            others.extend(along.map(|at| {
                let value = new.at(&at).cloned();
                change(at, value)
            }));
        }
        changes.extend(others);
        let what = self.label_of_edit(component.ty, &path);
        (!changes.is_empty()).then(|| ChangeCommand::new(changes, what))
    }

    /// The component `key`, as a new one is, for those that have none, with what it needs.
    /// `Err` says why one of them cannot have it.
    pub fn add(&self, key: &str) -> Result<ChangeCommand, &'static str> {
        let component = self.registry.get(key).ok_or("This build has none")?;
        if key == ONE_IN_SCENE && self.entities.len() > 1 {
            return Err("Only one object can have it");
        }
        let mut changes = Vec::new();
        for &entity in self.entities {
            let has = |key: &str| self.has(entity, key);
            if has(key) {
                continue;
            }
            if let Some(why) = conflict(key, has, self.scene) {
                return Err(why);
            }
            let id = self.scene.id_of(entity).ok_or("It is not of the scene")?;
            let with = comes_with(key).iter().filter(|other| !has(other));
            let with = with.filter_map(|other| self.registry.get(other));
            changes.extend([component].into_iter().chain(with).map(|new| Change {
                id,
                part: Part::Component(new.ty.key.clone()),
                path: Vec::new(),
                value: Some(new.ty.default_value()),
            }));
        }
        if changes.is_empty() {
            return Err("It is there already");
        }
        let what = format!("Add {} to {}", label_of(key), self.names());
        Ok(ChangeCommand::new(changes, what))
    }

    /// Without the component `key`, also one that this build does not know. Nothing for the
    /// Transform: each object has a place.
    pub fn remove(&self, key: &str) -> Option<ChangeCommand> {
        if self
            .registry
            .get(key)
            .is_some_and(|it| it.is::<Transform>())
        {
            return None;
        }
        let change = |&entity: &Entity| {
            let id = self.scene.id_of(entity)?;
            let known = self.registry.get(key);
            let known = known.filter(|it| it.read(self.scene.world(), entity).is_some());
            let (part, path) = match known {
                Some(known) => (Part::Component(known.ty.key.clone()), Vec::new()),
                None => (Part::Kept, vec![Step::Field(key.to_string().into())]),
            };
            Some(Change {
                id,
                part,
                path,
                value: None,
            })
        };
        let changes: Vec<Change> = self.entities.iter().map(change).collect::<Option<_>>()?;
        let what = format!("Remove {} from {}", label_of(key), self.names());
        (!changes.is_empty()).then(|| ChangeCommand::new(changes, what))
    }

    /// Whether `entity` has the component, or its file has one that this build cannot read.
    pub(super) fn has(&self, entity: Entity, key: &str) -> bool {
        let world = self.scene.world();
        self.registry
            .get(key)
            .is_some_and(|it| it.is_in(world, entity) || it.is_refused(world, entity))
    }

    /// The name of the one, or how many there are.
    pub(super) fn names(&self) -> String {
        match self.entities {
            [one] => self.scene.name_of(*one),
            all => format!("{} Entities", all.len()),
        }
    }

    /// The undo entry of an edit at `path` in a component of theirs.
    fn label_of_edit(&self, ty: &Type, path: &[Step]) -> String {
        let path = match path {
            // The variables of a graph have rows of their own.
            [Step::Field(_), below @ ..] if matches!(below, [Step::Key(_), ..]) => below,
            path => path,
        };
        format!("Set {} of {}", words_of(ty, path), self.names())
    }

    /// `new` for their component `key` at several places, under this label.
    pub(super) fn set_all(
        &self,
        key: &schema::Name,
        new: Vec<(Vec<Step>, Value)>,
        what: String,
    ) -> ChangeCommand {
        let ids = self.entities.iter().filter_map(|&it| self.scene.id_of(it));
        let changes = ids.flat_map(|id: Uuid| {
            new.iter().map(move |(path, value)| Change {
                id,
                part: Part::Component(key.clone()),
                path: path.clone(),
                value: Some(value.clone()),
            })
        });
        ChangeCommand::new(changes.collect(), what)
    }
}
