//! What the user edits in a panel. A panel gets a [`SceneView`], which cannot be written
//! to, and leaves its edits here. The host does them right after the panel is drawn, and
//! can undo them.
//!
//! The Hierarchy leaves requests instead ([`HierarchyRequest`]): what it does is about the
//! tree, the selection and what is shown, and an edit of a component is not.
//!
//! ```no_run
//! # use crusty_gui::{context::Ui, math::Rect, widgets::DragValue};
//! # use rust_engine::engine::ecs::Entity;
//! # use rust_engine::engine::plugins::{PluginPanel, PluginPanelCtx};
//! # use schema::{Data, Step};
//! # #[derive(Clone, Default, schema::Schema)]
//! # struct Door {
//! #     speed: f32,
//! # }
//! struct DoorPanel {
//!     door: Entity,
//! }
//!
//! impl PluginPanel for DoorPanel {
//!     fn draw(&mut self, ui: &mut Ui, _: Rect, ctx: &mut PluginPanelCtx<'_>) {
//!         let speed = ctx.scene.get::<&Door>(self.door).map_or(1.0, |door| door.speed);
//!         let mut now = speed;
//!         DragValue::new(&mut now).show(ui);
//!         if now != speed {
//!             let door = [self.door];
//!             let speed = vec![Step::Field("speed".into())];
//!             let edit = ctx.objects(&door).set("Door", speed, Some(now.to_value()));
//!             // It says why if it cannot be done. Here that is no news to anybody.
//!             ctx.edits.extend(edit);
//!         }
//!     }
//! }
//! ```
//!
//! [`HierarchyRequest`]: super::HierarchyRequest

use crusty_gui::context::Ui;
use crusty_gui::input::Key;
use hecs::Entity;
use schema::{Step, Type, Value};

use super::commands::{Change, ChangeCommand, Part};
use super::component_looks::{comes_with, conflict, does_without, take_along, ONE_IN_SCENE};
use super::picture::PictureChange;
use super::row_layout::label_of;
use super::rows::words_of;
use crate::engine::ecs::{ComponentRegistry, KeptData, SceneView, Transform};
use crate::engine::scene::instance::Instance;

const UNKNOWN: &str = "This build has no such component";
const HAS_NONE: &str = "An entity does not have the component";
const NOT_IN_SCENE: &str = "An entity is not of the scene";
const NO_OBJECT: &str = "There is no entity";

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

/// As [`words_of`], of a row of the Inspector: the variables of a graph have rows of their own.
pub(super) fn words_of_row(ty: &Type, path: &[Step]) -> String {
    let path = match path {
        [Step::Field(_), below @ ..] if matches!(below, [Step::Key(_), ..]) => below,
        path => path,
    };
    words_of(ty, path)
}

/// Objects that are edited together: all of them, or none. An `Err` says why it cannot be
/// done.
#[derive(Clone, Copy)]
pub struct Targets<'a> {
    pub scene: SceneView<'a>,
    pub registry: &'a ComponentRegistry,
    pub entities: &'a [Entity],
}

impl Targets<'_> {
    /// Another value at `path` in their component `key`, with what that takes along. `None`
    /// for `value` takes away what is there.
    pub fn set(
        &self,
        key: &str,
        path: Vec<Step>,
        value: Option<Value>,
    ) -> Result<ChangeCommand, &'static str> {
        self.set_each(key, path, vec![value; self.entities.len()])
    }

    /// The same with a value for each of them, in their order.
    pub fn set_each(
        &self,
        key: &str,
        path: Vec<Step>,
        values: Vec<Option<Value>>,
    ) -> Result<ChangeCommand, &'static str> {
        self.change_each(key, path, values, true)
    }

    /// As [`set_each`](Self::set_each), with nothing taken along: what a prefab has goes in as
    /// it is.
    pub(super) fn set_as_in_prefab(
        &self,
        key: &str,
        path: Vec<Step>,
        values: Vec<Option<Value>>,
    ) -> Result<ChangeCommand, &'static str> {
        let command = self.change_each(key, path, values, false);
        command.map(ChangeCommand::at_once)
    }

    fn change_each(
        &self,
        key: &str,
        path: Vec<Step>,
        values: Vec<Option<Value>>,
        takes_along: bool,
    ) -> Result<ChangeCommand, &'static str> {
        if values.len() != self.entities.len() {
            return Err("Each entity needs a value");
        }
        let component = self.registry.get(key).ok_or(UNKNOWN)?;
        let part = Part::Component(component.ty.key.clone());
        let (mut changes, mut others) = (Vec::new(), Vec::new());
        for (&entity, value) in self.entities.iter().zip(values) {
            let id = self.scene.id_of(entity).ok_or(NOT_IN_SCENE)?;
            let change = |path, value| Change {
                id,
                part: part.clone(),
                path,
                value,
            };
            let old = component.read(self.scene.world(), entity);
            let old = old.ok_or(HAS_NONE)?;
            let mut new = old.clone();
            if !new.put(&path, value) {
                return Err("The component has no such place");
            }
            if takes_along {
                take_along(component.ty, &path, &old, &mut new);
            }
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
        if changes.is_empty() {
            return Err(NO_OBJECT);
        }
        let given = changes.len();
        changes.extend(others);
        let what = self.label_of_edit(component.ty, &path);
        Ok(ChangeCommand::new(changes, what).given_first(given))
    }

    /// The component `key`, as a new one is, for those that have none, with what it needs.
    pub fn add(&self, key: &str) -> Result<ChangeCommand, &'static str> {
        let component = self.registry.get(key).ok_or(UNKNOWN)?;
        if key == ONE_IN_SCENE && self.entities.len() > 1 {
            return Err("Only one entity can have it");
        }
        if self.entities.is_empty() {
            return Err(NO_OBJECT);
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
            let id = self.scene.id_of(entity).ok_or(NOT_IN_SCENE)?;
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

    /// Why nobody can remove the component `key` of all of them.
    pub(super) fn why_kept(&self, key: &str) -> Option<&'static str> {
        let known = self.registry.get(key);
        let is_place = known.is_some_and(|it| it.is::<Transform>());
        let mut entities = self.entities.iter();
        let has_to = is_place && entities.any(|it| self.scene.has::<Instance>(*it));
        has_to.then_some("An instance of a prefab always has a place")
    }

    /// Without the component `key`, also one that this build does not know, and without those
    /// that need it.
    pub fn remove(&self, key: &str) -> Result<ChangeCommand, &'static str> {
        if let Some(why) = self.why_kept(key) {
            return Err(why);
        }
        let change = |entity: Entity, key: &str| -> Result<Change, &'static str> {
            let id = self.scene.id_of(entity).ok_or(NOT_IN_SCENE)?;
            let known = self.registry.get(key);
            let known = known.filter(|it| it.read(self.scene.world(), entity).is_some());
            let (part, path) = match known {
                Some(known) => (Part::Component(known.ty.key.clone()), Vec::new()),
                None => {
                    let kept = KeptData::components_of(self.scene.world(), entity);
                    kept.field(key).ok_or(HAS_NONE)?;
                    (Part::Kept, vec![Step::Field(key.to_string().into())])
                }
            };
            Ok(Change {
                id,
                part,
                path,
                value: None,
            })
        };
        let mut changes = Vec::new();
        let mut gone = vec![label_of(key)];
        for &entity in self.entities {
            changes.push(change(entity, key)?);
            let all = self.registry.iter().map(|it| &*it.ty.key);
            let with = all.filter(|it| comes_with(it).contains(&key) && self.has(entity, it));
            let with = with.filter(|it| !does_without(it, self.scene, entity));
            for with in with {
                changes.push(change(entity, with)?);
                if !gone.contains(&label_of(with)) {
                    gone.push(label_of(with));
                }
            }
        }
        if changes.is_empty() {
            return Err(NO_OBJECT);
        }
        let last = gone.pop().unwrap_or_default();
        let gone = match gone.is_empty() {
            true => last,
            false => format!("{} and {last}", gone.join(", ")),
        };
        let what = format!("Remove {gone} from {}", self.names());
        Ok(ChangeCommand::new(changes, what))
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
        format!("Set {} of {}", words_of_row(ty, path), self.names())
    }

    /// `new` for their component `key` at several places, under this label.
    pub(super) fn set_all(
        &self,
        key: &schema::Name,
        new: Vec<(Vec<Step>, Value)>,
        what: String,
    ) -> ChangeCommand {
        let mut changes = Vec::new();
        for &entity in self.entities {
            let Some(id) = self.scene.id_of(entity) else {
                continue;
            };
            for (path, value) in &new {
                let mut value = value.clone();
                // Reset and Paste replace the whole component. Each target keeps its own
                // unknown fields, including those nested inside a known field.
                if path.is_empty() {
                    KeptData::put_back(self.scene.world(), entity, key, &mut value);
                }
                changes.push(Change {
                    id,
                    part: Part::Component(key.clone()),
                    path: path.clone(),
                    value: Some(value),
                });
            }
        }
        ChangeCommand::new(changes, what)
    }
}
