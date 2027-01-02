//! What the editor shows of the instances of prefabs, and what a click on one selects.

use hecs::{Entity, World};
use schema::{Field, Kind, Step, Type, Value};
use uuid::Uuid;

use super::row_layout::{in_words, label_of};
use super::rows::words_of;
use super::selection::Selection;
use crate::engine::assets::asset_source::file_name;
use crate::engine::ecs::hierarchy::{id_of, parent_of};
use crate::engine::ecs::{ComponentRegistry, SceneView};
use crate::engine::scene::instance::{Instance, Trouble};
use crate::engine::scene::links::{Change, Override, Part};

/// What an entity is to the prefabs in its scene.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Role {
    /// Something of the instance around it, and not added to that.
    pub is_part: bool,
    /// The prefab that it is an instance of.
    pub prefab: Option<String>,
    /// The prefab of the instance around it, which does not have it.
    pub added_to: Option<String>,
    /// How much is different about it as an instance.
    pub changes: usize,
    /// Why there is less of it than there should be.
    pub trouble: Option<Trouble>,
    /// The Inspector can take another prefab for it.
    pub can_relink: bool,
}

/// The one thing that a row says of a [`Role`] at its end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mark {
    Trouble,
    Changed,
    Added,
}

impl Role {
    /// Of `entity`, in the instance with the root `around`: the nearest one above it that has
    /// an [`Instance`].
    pub fn of(world: &World, entity: Entity, around: Option<Entity>) -> Self {
        let outer = around.and_then(|root| world.get::<&Instance>(root).ok());
        let own = world.get::<&Instance>(entity).ok();
        let at = outer.as_ref().and_then(|outer| {
            let base = outer.base.as_ref()?;
            base.at_of(id_of(world, entity)?)
        });
        let mut role = Self {
            is_part: at.is_some(),
            ..Self::default()
        };
        if let (Some(outer), None) = (&outer, at) {
            role.added_to = Some(outer.link.prefab.clone());
        }
        let (instance, at) = match (&own, &outer, at) {
            (Some(own), ..) => (own, &[][..]),
            (None, Some(outer), Some(at)) => (outer, at),
            _ => return role,
        };
        role.prefab = match at {
            [] => Some(instance.link.prefab.clone()),
            at => instance.prefab_at(at).map(|(own, _)| own.to_owned()),
        };
        if role.prefab.is_some() {
            let overrides = instance.link.overrides.iter();
            role.changes = overrides.filter(|it| it.at.starts_with(at)).count();
            role.trouble = instance.trouble_at(at);
            // Not where it is about what is inside the prefab.
            role.can_relink = instance.base.is_none();
        }
        role
    }

    pub fn mark(&self) -> Option<Mark> {
        match self {
            _ if self.trouble.is_some() => Some(Mark::Trouble),
            _ if self.changes > 0 => Some(Mark::Changed),
            _ if self.added_to.is_some() => Some(Mark::Added),
            _ => None,
        }
    }

    /// What the mark says to somebody who points at it.
    pub fn tip(&self) -> Option<String> {
        fn prefab(path: &Option<String>) -> &str {
            file_name(path.as_deref().unwrap_or_default())
        }
        Some(match self.mark()? {
            Mark::Trouble => match self.trouble.as_ref()? {
                it @ Trouble::Missing(_) if self.can_relink => {
                    format!("{it}. The Inspector can take another one.")
                }
                it => it.to_string(),
            },
            Mark::Changed => {
                let overrides = overrides(self.changes);
                format!("{overrides} of {}", prefab(&self.prefab))
            }
            Mark::Added => format!("Added in this scene, not in {}", prefab(&self.added_to)),
        })
    }
}

/// What is not as in the prefab, or in the parent of a material.
pub fn overrides(count: usize) -> String {
    match count {
        0 => "No overrides".into(),
        1 => "1 override".into(),
        count => format!("{count} overrides"),
    }
}

/// What clicks on `hit` go through: the instance that it is in, those inside that on the way,
/// and itself.
fn levels(world: &World, hit: Entity) -> Vec<Entity> {
    let mut way: Vec<_> = std::iter::successors(Some(hit), |it| parent_of(world, *it)).collect();
    way.reverse();
    let mut around = None;
    way.retain(|entity| {
        let role = Role::of(world, *entity, around);
        if world.get::<&Instance>(*entity).is_ok() {
            around = Some(*entity);
        }
        role.prefab.is_some() || *entity == hit
    });
    way
}

/// The instance that `entity` is in, with no other one around it. Itself if it is in none.
pub fn outermost(world: &World, entity: Entity) -> Entity {
    levels(world, entity)[0]
}

/// What a click on `hit` in the picture selects: an instance first, and what is in it with
/// further clicks. In an instance that somebody is in already, the click stays on that level.
/// With `toggle`, what such a click takes out of the selection or adds to it.
pub fn clicked(world: &World, hit: Entity, selection: &Selection, toggle: bool) -> Entity {
    let to = levels(world, hit);
    let selected = to.iter().rev().find(|it| selection.is_selected(**it));
    if let (true, Some(selected)) = (toggle, selected) {
        return *selected;
    }
    let from = selection.primary().map(|primary| levels(world, primary));
    let same = from.iter().flatten().zip(&to).take_while(|(a, b)| a == b);
    to[same.count().min(to.len() - 1)]
}

/// One thing that is different about an instance, in words.
pub(super) struct Line<'a> {
    /// `Bulb`, `Point Light`: what it is a part of. Empty for the instance itself.
    pub part_of: Vec<String>,
    /// `Intensity`.
    pub name: String,
    pub value: String,
    /// The value and its field, if it is one that a row can show.
    pub field: Option<(&'a Field, &'a Value)>,
    /// The prefab has a place for it.
    pub is_used: bool,
}

impl Line<'_> {
    pub fn place(&self) -> String {
        self.words().join(" / ")
    }

    /// What it is of, from the outside in, and its own name.
    pub fn words(&self) -> Vec<&str> {
        let words = self.part_of.iter().chain([&self.name]);
        words.map(String::as_str).collect()
    }

    pub fn text(&self) -> String {
        format!("{}: {}", self.place(), self.value)
    }
}

/// The changes that nothing has any more once the instance `root` is unlinked, in words.
pub fn lost_when_unlinked(
    registry: &ComponentRegistry,
    scene: SceneView<'_>,
    root: Entity,
) -> Vec<String> {
    let Ok(instance) = scene.get::<&Instance>(root) else {
        return Vec::new();
    };
    let lost = instance.lost_when_unlinked().into_iter();
    lost.map(|it| line_of(registry, &instance, &[], it, false).text())
        .collect()
}

/// What `it` changes about `instance`, as seen from what is at `from` in it.
pub(super) fn line_of<'a>(
    registry: &ComponentRegistry,
    instance: &Instance,
    from: &[Uuid],
    it: &'a Override,
    is_used: bool,
) -> Line<'a> {
    let base = instance.base.as_ref();
    let names = base.and_then(|base| base.names_to(from, &it.at));
    let names = names.unwrap_or_else(|| vec!["A part"]);
    let mut words: Vec<String> = names.into_iter().map(String::from).collect();
    let mut field = None;
    match &it.part {
        Part::Entity => {}
        Part::Name => words.push("Name".into()),
        Part::Component(key) => {
            words.push(label_of(key));
            let known = registry.get(key);
            let path = known.map(|known| words_of(known.ty, &it.path));
            words.extend(path.filter(|path| !path.is_empty()));
            if let (Some(known), Change::Set(value)) = (known, &it.change) {
                field = field_at(known.ty, &it.path).map(|field| (field, value));
            }
        }
    }
    let value = match &it.change {
        Change::Set(value) => in_words(value),
        Change::Add(_) => "added".into(),
        Change::Remove => "removed".into(),
    };
    let name = words.pop().unwrap_or_default();
    Line {
        part_of: words,
        name,
        value,
        field,
        is_used,
    }
}

/// The field that `path` leads to, if it is one with a value in one line.
pub(super) fn field_at<'a>(ty: &'a Type, path: &[Step]) -> Option<&'a Field> {
    let (Step::Field(key), above) = path.split_last()? else {
        return None;
    };
    let field = ty.fields_at(above).iter().find(|it| it.key == *key)?;
    let kind = match &field.kind {
        Kind::Optional(inner) => inner,
        kind => kind,
    };
    let is_short = match kind {
        Kind::Type(_) | Kind::List(_) | Kind::Map(_) => false,
        Kind::Array(item, count) => **item == Kind::Bool && *count <= 4,
        _ => true,
    };
    is_short.then_some(field)
}
