//! The scene as the editor edits it: its world, and the order of what is at the
//! top of it.

use hecs::{Entity, World};
use std::collections::HashSet;
use uuid::Uuid;

use crate::engine::ecs::components::{EntityGuid, Name};
use crate::engine::ecs::guid::object_by_id;
use crate::engine::ecs::hierarchy::{
    can_set_parent, despawn_recursive, has_all_roots, remove_parent, roots_in_order, set_parent,
    Children, MissingParent, Parent,
};
use crate::engine::ecs::ComponentRegistry;
use crate::engine::world::lifecycle::StreamedCell;

/// The entities without a parent, in the order that the hierarchy shows and a
/// save writes.
#[derive(Debug, Default)]
pub struct Roots {
    order: Vec<Entity>,
    /// How many ids there were when [`SceneDocument::sync`] last looked for two
    /// objects with one. A swap in one frame that leaves the number as it was is
    /// not noticed before it changes.
    ids: u32,
}

impl Roots {
    pub fn new(order: Vec<Entity>) -> Self {
        Self { order, ids: 0 }
    }

    pub fn order(&self) -> &[Entity] {
        &self.order
    }

    /// Drops what is a root no more, and adds the new ones at the end.
    pub fn sync(&mut self, world: &World) {
        if !has_all_roots(world, &self.order) {
            self.order = roots_in_order(world, &self.order);
        }
    }
}

/// Where an entity is in the tree.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Place {
    pub parent: Option<Uuid>,
    /// Among its siblings, itself not counted. More than there are is the end.
    pub index: usize,
    /// The parent that its file names, if that is not there.
    pub missing: Option<MissingParent>,
}

/// Where a row of the hierarchy is dropped, seen from the row under it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DropMode {
    /// Before it, with the same parent.
    InsertAbove,
    /// Its last child.
    MakeChild,
    /// After it, with the same parent.
    InsertBelow,
}

pub struct SceneDocument<'a> {
    pub world: &'a mut World,
    pub roots: &'a mut Roots,
    pub registry: &'a ComponentRegistry,
}

impl SceneDocument<'_> {
    /// Takes in what else has changed the world. Every entity of the scene has
    /// an id of its own from here on: an edit holds ids, and so does the file.
    pub fn sync(&mut self) {
        let mut query = (self.world.query::<()>())
            .without::<&EntityGuid>()
            .without::<&StreamedCell>();
        let without: Vec<Entity> = query.iter().map(|(entity, ())| entity).collect();
        drop(query);
        if !without.is_empty() {
            let mut taken = self.ids();
            for entity in without {
                let _ = (self.world).insert_one(entity, EntityGuid::fresh(&mut taken));
            }
        }
        // A plugin may spawn a copy with the id of the original. Looking for that
        // is dear in a large scene, so only when there are more or fewer.
        let ids = self.world.query::<&EntityGuid>().iter().len() as u32;
        if ids != self.roots.ids {
            self.roots.ids = ids;
            self.part_twins();
        }
        self.roots.sync(self.world);
    }

    /// Of the objects with one id, the one that was there first keeps it.
    fn part_twins(&mut self) {
        let mut all: Vec<(Entity, Uuid)> = Vec::new();
        for (entity, guid) in self.world.query::<&EntityGuid>().iter() {
            all.push((entity, guid.0));
        }
        all.sort_by_key(|(entity, _)| entity.id());
        let mut taken = HashSet::new();
        all.retain(|(_, id)| !taken.insert(*id));
        for (entity, _) in all {
            let _ = (self.world).insert_one(entity, EntityGuid::fresh(&mut taken));
        }
    }

    pub fn find(&self, id: Uuid) -> Option<Entity> {
        object_by_id(self.world, &EntityGuid(id))
    }

    pub fn ids(&self) -> HashSet<Uuid> {
        let mut query = self.world.query::<&EntityGuid>();
        query.iter().map(|(_, guid)| guid.0).collect()
    }

    fn siblings(&self, parent: Option<Entity>) -> Vec<Entity> {
        match parent {
            None => self.roots.order.clone(),
            Some(parent) => children_of(self.world, parent),
        }
    }

    pub fn place_of(&self, entity: Entity) -> Option<Place> {
        let parent = self.world.get::<&Parent>(entity).ok().map(|p| p.0);
        let index = self.siblings(parent).iter().position(|&e| e == entity)?;
        let missing = self.world.get::<&MissingParent>(entity);
        Some(Place {
            parent: parent.and_then(|p| id_of(self.world, p)),
            index,
            missing: missing.ok().map(|m| (*m).clone()),
        })
    }

    /// The end of what is under `parent`, or of the roots.
    pub fn end_of(&self, parent: Option<Entity>) -> Place {
        Place {
            parent: parent.and_then(|p| id_of(self.world, p)),
            index: self.siblings(parent).len(),
            missing: None,
        }
    }

    /// Where `source` would go, if that is another place than it has.
    pub fn drop_place(&self, source: Entity, target: Entity, mode: DropMode) -> Option<Place> {
        let old = self.place_of(source)?;
        let parent = match mode {
            DropMode::MakeChild => Some(target),
            _ => self.world.get::<&Parent>(target).ok().map(|p| p.0),
        };
        let mut others = self.siblings(parent);
        others.retain(|&e| e != source);
        let at = others.iter().position(|&e| e == target);
        let new = Place {
            parent: parent.and_then(|p| id_of(self.world, p)),
            index: match mode {
                DropMode::MakeChild => others.len(),
                DropMode::InsertAbove => at?,
                DropMode::InsertBelow => at? + 1,
            },
            // Another place below the same one, or among the roots, says nothing about it.
            missing: (old.missing.clone())
                .filter(|_| parent.and_then(|p| id_of(self.world, p)) == old.parent),
        };
        (new != old).then_some(new)
    }

    /// Why `entity` cannot go to `place`.
    pub fn check_place(&self, entity: Option<Entity>, place: &Place) -> Result<(), String> {
        let Some(id) = place.parent else {
            return Ok(());
        };
        let parent = self
            .find(id)
            .ok_or("the parent is not in the scene any more")?;
        match entity {
            Some(entity) if !can_set_parent(self.world, entity, parent) => {
                Err("an object cannot be its own parent".into())
            }
            _ => Ok(()),
        }
    }

    /// Puts `entity` at a place that [`check_place`](Self::check_place) allows.
    pub fn put(&mut self, entity: Entity, place: &Place) {
        self.roots.order.retain(|&e| e != entity);
        let Some(parent) = place.parent.and_then(|id| self.find(id)) else {
            remove_parent(self.world, entity);
            let index = place.index.min(self.roots.order.len());
            self.roots.order.insert(index, entity);
            if let Some(missing) = &place.missing {
                let _ = self.world.insert_one(entity, missing.clone());
            }
            return;
        };
        let has = |world: &World| world.get::<&Parent>(entity).map(|p| p.0) == Ok(parent);
        if has(self.world) || set_parent(self.world, entity, parent) {
            let _ = self.world.remove_one::<MissingParent>(entity);
            if let Ok(mut children) = self.world.get::<&mut Children>(parent) {
                children.move_to_index(entity, place.index);
            }
            if let Some(missing) = &place.missing {
                let _ = self.world.insert_one(entity, missing.clone());
            }
        }
    }

    /// Takes `entity` and all under it out of the scene.
    pub fn remove(&mut self, entity: Entity) {
        self.roots.order.retain(|&e| e != entity);
        despawn_recursive(self.world, entity);
    }

    /// The ones `wanted` that are not under another one of them, in the order
    /// of the tree.
    pub fn topmost(&self, wanted: impl Fn(Entity) -> bool) -> Vec<Entity> {
        let mut found = Vec::new();
        let mut open: Vec<Entity> = self.roots.order.iter().rev().copied().collect();
        while let Some(entity) = open.pop() {
            if wanted(entity) {
                found.push(entity);
            } else {
                open.extend(children_of(self.world, entity).into_iter().rev());
            }
        }
        found
    }

    pub fn label(&self, verb: &str, entities: &[Entity]) -> String {
        let name = |entity: &Entity| self.world.get::<&Name>(*entity).ok().map(|n| n.0.clone());
        label(verb, entities.len(), entities.first().and_then(name))
    }
}

/// "Delete Duck", "Paste 3 Entities".
pub(super) fn label(verb: &str, count: usize, first: Option<String>) -> String {
    match count {
        1 => format!("{verb} {}", first.as_deref().unwrap_or("Entity")),
        _ => format!("{verb} {count} Entities"),
    }
}

pub fn id_of(world: &World, entity: Entity) -> Option<Uuid> {
    world.get::<&EntityGuid>(entity).ok().map(|guid| guid.0)
}

fn children_of(world: &World, entity: Entity) -> Vec<Entity> {
    let children = world.get::<&Children>(entity);
    children.map(|c| c.0.clone()).unwrap_or_default()
}
