//! Entity selection state for editor

use crate::engine::ecs::hierarchy::Children;
use hecs::{Entity, World};
use std::collections::{HashMap, HashSet};

/// Selection state for editor
#[derive(Debug, Default)]
pub struct Selection {
    /// Currently selected entities
    selected: HashSet<Entity>,
    /// Primary selected entity (for single-select operations)
    primary: Option<Entity>,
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
        self.selected.clear();
        self.selected.insert(entity);
        self.primary = Some(entity);
        self.world = false;
    }

    /// Add entity to selection (multi-select)
    pub fn add(&mut self, entity: Entity) {
        self.selected.insert(entity);
        if self.primary.is_none() {
            self.primary = Some(entity);
        }
        self.world = false;
    }

    /// Select the streamed-world object (clears entity selection).
    pub fn select_world(&mut self) {
        self.selected.clear();
        self.primary = None;
        self.world = true;
    }

    /// Whether the streamed-world object is selected.
    pub fn world_selected(&self) -> bool {
        self.world
    }

    /// Remove entity from selection
    pub fn remove(&mut self, entity: Entity) {
        self.selected.remove(&entity);
        if self.primary == Some(entity) {
            self.primary = self.selected.iter().next().copied();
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
        self.selected.clear();
        self.primary = None;
        self.world = false;
    }

    /// Check if entity is selected
    pub fn is_selected(&self, entity: Entity) -> bool {
        self.selected.contains(&entity)
    }

    /// Get primary selected entity
    pub fn primary(&self) -> Option<Entity> {
        self.primary
    }

    /// Get all selected entities
    pub fn all(&self) -> impl Iterator<Item = &Entity> {
        self.selected.iter()
    }

    /// What the viewport draws a line around: the selected entities and all
    /// that hangs under them. True for the primary one and its own.
    pub fn outlined(&self, world: &World) -> HashMap<Entity, bool> {
        let mut outlined = HashMap::new();
        let primary = self.primary.filter(|e| self.is_selected(*e));
        let mut open: Vec<_> = self.all().map(|&e| (e, false)).collect();
        // Taken first, so that what the primary one has stays its own.
        open.extend(primary.map(|e| (e, true)));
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
        self.selected.len()
    }

    /// Check if selection is empty
    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::hierarchy::set_parent;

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
