//! Finding the objects of a scene by their ids.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use hecs::{Entity, World};
use uuid::Uuid;

use super::components::EntityGuid;

/// The ids that more than one object has: they name none of them.
pub fn shared_ids<T: Copy + Eq + Hash>(ids: impl Iterator<Item = T>) -> HashSet<T> {
    let mut seen = HashSet::new();
    ids.filter(|id| !seen.insert(*id)).collect()
}

/// The ids of all objects of the scene.
pub fn ids_in(world: &World) -> HashSet<Uuid> {
    let mut query = world.query::<&EntityGuid>();
    query.iter().map(|(_, id)| id.0).collect()
}

#[cfg(test)]
thread_local! {
    /// How often [`objects_by_id`] looked at a whole scene.
    pub(crate) static LOOKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The objects of the scene with the ids that are wanted, without
/// [`shared_ids`].
pub fn objects_by_id(
    world: &World,
    wanted: impl Fn(&EntityGuid) -> bool,
) -> HashMap<EntityGuid, Entity> {
    #[cfg(test)]
    LOOKS.set(LOOKS.get() + 1);
    let mut query = world.query::<&EntityGuid>();
    let found: Vec<_> = query.iter().filter(|(_, id)| wanted(id)).collect();
    let shared = shared_ids(found.iter().map(|&(_, id)| id));
    let named = found.into_iter().filter(|(_, id)| !shared.contains(id));
    named.map(|(entity, id)| (id.clone(), entity)).collect()
}

/// The object that alone has this id. For several, call [`objects_by_id`] once.
pub fn object_by_id(world: &World, id: &EntityGuid) -> Option<Entity> {
    objects_by_id(world, |found| found == id).remove(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_that_two_objects_have_names_neither() {
        let mut world = World::new();
        let (one, two) = (EntityGuid::new(), EntityGuid::new());
        let alone = world.spawn((one.clone(),));
        for _ in 0..3 {
            world.spawn((two.clone(),));
        }
        let found = objects_by_id(&world, |_| true);
        assert_eq!(found, HashMap::from([(one.clone(), alone)]));
        assert_eq!(object_by_id(&world, &one), Some(alone));
        assert_eq!(object_by_id(&world, &two), None);
    }
}
