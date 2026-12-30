//! The scene for whoever only looks at it.

use hecs::{
    Component, ComponentError, ComponentRef, ComponentRefShared, Entity, Query, QueryBorrow,
    QueryShared, World,
};
use uuid::Uuid;

use super::components::{name_of, EntityGuid};

/// A world that cannot be written to. A panel gets this one and not the [`World`]: that
/// gives out `&mut` components also when it is shared, and such a change goes past undo.
///
/// ```compile_fail
/// use rust_engine::engine::ecs::{Entity, Name, SceneView};
/// fn draw(scene: SceneView<'_>, entity: Entity) {
///     scene.get::<&mut Name>(entity).unwrap().0.clear();
/// }
/// ```
///
/// ```compile_fail
/// use rust_engine::engine::ecs::{Name, SceneView};
/// fn draw(scene: SceneView<'_>) {
///     scene.query::<&mut Name>();
/// }
/// ```
///
/// ```
/// use rust_engine::engine::ecs::{Entity, Name, SceneView};
/// fn draw(scene: SceneView<'_>, entity: Entity) -> usize {
///     scene.query::<&Name>().iter().count() + scene.get::<&Name>(entity).unwrap().0.len()
/// }
/// ```
#[derive(Clone, Copy)]
pub struct SceneView<'a> {
    world: &'a World,
}

impl<'a> SceneView<'a> {
    pub fn new(world: &'a World) -> Self {
        Self { world }
    }

    pub fn get<T: ComponentRefShared<'a>>(
        self,
        entity: Entity,
    ) -> Result<<T as ComponentRef<'a>>::Ref, ComponentError> {
        self.world.get::<T>(entity)
    }

    pub fn query<Q: Query + QueryShared>(self) -> QueryBorrow<'a, Q> {
        self.world.query::<Q>()
    }

    pub fn has<T: Component>(self, entity: Entity) -> bool {
        self.world.satisfies::<&T>(entity).unwrap_or(false)
    }

    pub fn contains(self, entity: Entity) -> bool {
        self.world.contains(entity)
    }

    /// How many entities there are.
    pub fn count(self) -> usize {
        self.world.len() as usize
    }

    pub fn name_of(self, entity: Entity) -> String {
        name_of(self.world, entity)
    }

    /// What an edit names the entity by. One that is not of the scene has none.
    pub fn id_of(self, entity: Entity) -> Option<Uuid> {
        self.get::<&EntityGuid>(entity).ok().map(|id| id.0)
    }

    /// Those of all that have one.
    pub fn ids_of(self, entities: &[Entity]) -> Vec<Uuid> {
        entities.iter().filter_map(|it| self.id_of(*it)).collect()
    }

    /// For the engine's own functions, which take a world and only read it.
    #[cfg(feature = "editor")]
    pub(crate) fn world(self) -> &'a World {
        self.world
    }
}
