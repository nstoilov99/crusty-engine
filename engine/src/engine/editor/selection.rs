//! Entity selection state for editor

use super::document::SceneDocument;
use crate::engine::ecs::hierarchy::{id_of, parent_of, Children, NotInScene};
use hecs::{Entity, World};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// Selection state for editor
#[derive(Debug, Default)]
pub struct Selection {
    /// The selected entities, as they were selected. The first one is the primary one.
    order: Vec<Entity>,
    selected: HashSet<Entity>,
    /// The synthetic streamed-world object (not an entity) is selected.
    /// Mutually exclusive with entity selection.
    world: bool,
}

impl Selection {
    pub fn new() -> Self {
        Self::default()
    }

    /// Select a single entity (clears previous selection)
    pub fn select(&mut self, entity: Entity) {
        self.clear();
        self.add(entity);
    }

    /// Add entity to selection (multi-select)
    pub fn add(&mut self, entity: Entity) {
        if self.selected.insert(entity) {
            self.order.push(entity);
        }
        self.world = false;
    }

    /// Select all of the scene.
    pub fn select_all(&mut self, world: &World) {
        let mut scene = world.query::<()>().without::<&NotInScene>();
        for (entity, ()) in scene.iter() {
            self.add(entity);
        }
    }

    /// Select the streamed-world object (clears entity selection).
    pub fn select_world(&mut self) {
        self.clear();
        self.world = true;
    }

    /// Whether the streamed-world object is selected.
    pub fn world_selected(&self) -> bool {
        self.world
    }

    /// Remove entity from selection
    pub fn remove(&mut self, entity: Entity) {
        if self.selected.remove(&entity) {
            self.order.retain(|other| *other != entity);
        }
    }

    /// Toggle entity selection
    pub fn toggle(&mut self, entity: Entity) {
        if self.selected.contains(&entity) {
            self.remove(entity);
        } else {
            self.add(entity);
        }
    }

    /// Clear all selection
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Check if entity is selected
    pub fn is_selected(&self, entity: Entity) -> bool {
        self.selected.contains(&entity)
    }

    /// Get primary selected entity
    pub fn primary(&self) -> Option<Entity> {
        self.order.first().copied()
    }

    /// Get all selected entities, the primary one first
    pub fn all(&self) -> &[Entity] {
        &self.order
    }

    /// The selected ones that are not under another one, in their order: what moves with its
    /// parent does not move once more by itself.
    pub fn topmost(&self, world: &World) -> Vec<Entity> {
        let is_top = |&entity: &Entity| {
            let mut above =
                std::iter::successors(parent_of(world, entity), |&it| parent_of(world, it));
            !above.any(|it| self.is_selected(it))
        };
        self.order.iter().copied().filter(is_top).collect()
    }

    /// What the viewport draws a line around: the selected entities and all
    /// that hangs under them. True for the primary one and its own.
    pub fn outlined(&self, world: &World) -> HashMap<Entity, bool> {
        let mut outlined = HashMap::new();
        // The primary one is taken first, so that what it has stays its own.
        let mut open: Vec<_> = self.all().iter().map(|&e| (e, false)).collect();
        if let Some(primary) = open.first_mut() {
            primary.1 = true;
        }
        open.reverse();
        while let Some((entity, is_primary)) = open.pop() {
            if outlined.contains_key(&entity) {
                continue;
            }
            outlined.insert(entity, is_primary);
            if let Ok(children) = world.get::<&Children>(entity) {
                open.extend(children.iter().map(|&child| (child, is_primary)));
            }
        }
        outlined
    }

    /// Get selected entity count
    pub fn count(&self) -> usize {
        self.order.len()
    }

    /// Check if selection is empty
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
}

/// What is selected in a scene whose entities are about to be other ones.
pub(super) struct Selected {
    /// The primary one first.
    ids: Vec<Uuid>,
    world: bool,
}

impl Selected {
    pub fn of(doc: &SceneDocument, selection: &Selection) -> Self {
        let ids = selection.all().iter();
        Self {
            ids: ids.filter_map(|&it| id_of(doc.world, it)).collect(),
            world: selection.world_selected(),
        }
    }

    pub fn restore(&self, doc: &SceneDocument, selection: &mut Selection) {
        selection.clear();
        if self.world {
            selection.select_world();
        }
        for &id in &self.ids {
            if let Some(entity) = doc.find(id) {
                selection.add(entity);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::hierarchy::set_parent;

    #[test]
    fn all_is_what_the_scene_has() {
        let mut world = World::new();
        let one = world.spawn(());
        world.spawn((NotInScene,));
        let two = world.spawn((1,));
        let mut selection = Selection::new();
        selection.select(two);
        selection.select_all(&world);
        assert_eq!(selection.all(), [two, one]);
    }

    #[test]
    fn what_goes_with_its_parent_is_not_at_the_top() {
        let mut world = World::new();
        let [root, arm, hand, other] = [(); 4].map(|()| world.spawn(()));
        assert!(set_parent(&mut world, arm, root));
        assert!(set_parent(&mut world, hand, arm));
        let mut selection = Selection::new();
        for entity in [hand, other, root] {
            selection.add(entity);
        }
        assert_eq!(selection.topmost(&world), [other, root]);
        selection.remove(root);
        assert_eq!(selection.topmost(&world), [hand, other]);
    }

    #[test]
    fn what_hangs_under_the_selected_is_outlined_with_it() {
        let mut world = World::new();
        let [root, arm, hand, crate_, other] = [(); 5].map(|()| world.spawn(()));
        assert!(set_parent(&mut world, arm, root));
        assert!(set_parent(&mut world, hand, arm));
        let mut selection = Selection::new();
        assert!(selection.outlined(&world).is_empty());

        selection.select(arm);
        selection.add(crate_);
        let outlined = selection.outlined(&world);
        assert_eq!(
            outlined,
            HashMap::from([(arm, true), (hand, true), (crate_, false)])
        );

        // The first one stays the first under a selected parent, and under
        // the first one all is its own.
        selection.add(root);
        let outlined = selection.outlined(&world);
        assert!(outlined[&arm] && outlined[&hand] && !outlined[&root]);
        selection.select(root);
        selection.add(hand);
        assert!(selection.outlined(&world).values().all(|first| *first));
        assert!(!selection.outlined(&world).contains_key(&other));
    }
}
