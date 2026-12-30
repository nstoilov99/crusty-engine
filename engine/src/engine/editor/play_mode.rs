//! Play mode management: Edit <-> Playing <-> Paused, Stop restores snapshot.

use crate::engine::ecs::resources::PlayMode;
use crate::engine::ecs::ComponentRegistry;
use crate::engine::editor::document::{id_of, Roots, SceneDocument};
use crate::engine::editor::selection::Selection;
use crate::engine::physics::PhysicsWorld;
use crate::engine::scene::read::ReadScene;
use crate::engine::scene::scene_serializer::spawn_scene;
use crate::engine::scene::{read_scene, serialize_scene_to_string};
use hecs::Entity;
use uuid::Uuid;

/// Whether the game runs, and whose the camera is: what the panels show. The app
/// makes it from its own play state each frame.
#[derive(Clone, Copy)]
pub struct PlayView {
    pub mode: PlayMode,
    /// The game runs, but the camera, the mouse and the keys are the editor's.
    pub ejected: bool,
}

impl PlayView {
    pub fn camera_is_the_editors(self) -> bool {
        self.mode == PlayMode::Edit || self.ejected
    }
}

/// The scene as it was when Play was pressed.
pub struct PlayModeSnapshot {
    /// The entire scene serialized as a RON string.
    pub scene_data: String,
    /// The primary one first.
    selected: Vec<Uuid>,
    world_selected: bool,
}

impl PlayModeSnapshot {
    pub fn take(doc: &mut SceneDocument, selection: &Selection) -> Self {
        doc.sync();
        let mut selected: Vec<Entity> = selection.all().copied().collect();
        selected.sort_by_key(|&e| (selection.primary() != Some(e), e.to_bits()));
        Self {
            scene_data: serialize_scene_to_string(
                doc.registry,
                doc.world,
                "PlayModeSnapshot",
                doc.roots.order(),
            ),
            selected: selected
                .into_iter()
                .filter_map(|entity| id_of(doc.world, entity))
                .collect(),
            world_selected: selection.world_selected(),
        }
    }

    /// The scene, ready for [`restore`](Self::restore), which cannot fail. So Stop
    /// knows before it ends the game whether the scene comes back.
    pub fn read(&self, registry: &ComponentRegistry) -> Result<ReadScene, String> {
        // Taking it gave an id to every entity: none comes from a path.
        read_scene(registry, &self.scene_data, "")
    }

    /// Puts `scene`, which was [read](Self::read), in place of what the game made.
    ///
    /// This is a world-population moment: the caller must run the world-population
    /// helper afterwards, which re-registers physics bodies (the handles restored
    /// here are stale) and runs plugin `on_world_loaded` callbacks.
    pub fn restore(&self, scene: ReadScene, doc: &mut SceneDocument, selection: &mut Selection) {
        *doc.roots = Roots::new(spawn_scene(doc.registry, doc.world, scene).roots);
        selection.clear();
        if self.world_selected {
            selection.select_world();
        }
        for &id in &self.selected {
            if let Some(entity) = doc.find(id) {
                selection.add(entity);
            }
        }
    }
}

/// Clear and rebuild the physics world from current ECS state.
///
/// Play *enter* uses this to resync Rapier with transforms edited in edit
/// mode. It is not a world-population moment (nothing was loaded), so it does
/// not run plugin `on_world_loaded` callbacks — population moments go through
/// the world-population helper instead.
///
/// Not undone: bodies follow from the scene.
pub fn rebuild_physics(physics_world: &mut PhysicsWorld, world: &mut hecs::World) {
    crate::engine::physics::rebuild_bodies_from_world(physics_world, world);
}

#[cfg(test)]
mod tests {
    use super::rebuild_physics;
    use crate::engine::ecs::components::Transform;
    use crate::engine::physics::{Collider, PhysicsWorld, RigidBody};
    use glam::Vec3;
    use hecs::World;

    #[test]
    fn rebuild_physics_re_registers_bodies_with_stale_handles() {
        let mut world = World::new();
        let entity = world.spawn((
            Transform::new(Vec3::new(0.0, 0.0, 5.0)),
            RigidBody::dynamic(),
            Collider::cuboid(0.5, 0.5, 0.5),
        ));

        let mut physics_world = PhysicsWorld::new();
        {
            let mut query = world.query::<(&Transform, &mut RigidBody, &mut Collider)>();
            let (_, (transform, rigidbody, collider)) = query
                .iter()
                .next()
                .expect("spawned entity should have physics components");
            physics_world.register_entity(transform, rigidbody, collider);
            assert!(rigidbody.handle.is_some());
            assert!(collider.handle.is_some());
        }

        rebuild_physics(&mut physics_world, &mut world);

        assert_eq!(physics_world.rigid_body_set.len(), 1);
        assert_eq!(physics_world.collider_set.len(), 1);

        physics_world.step(0.5, &world);

        let transform = world
            .get::<&Transform>(entity)
            .expect("entity should still have a transform");
        assert!(transform.position.z < 5.0);
    }
}
