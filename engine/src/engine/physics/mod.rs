//! Physics system using Rapier 3D
//!
//! Provides physics simulation integrated with the ECS.
//!
//! # Quick Start
//! ```ignore
//! use rust_engine::engine::physics::*;
//!
//! // Create physics world
//! let mut physics = PhysicsWorld::new();
//!
//! // Spawn an entity with physics components
//! world.spawn((
//!     Transform::new(Vec3::new(0.0, 10.0, 0.0)),
//!     RigidBody::dynamic(),
//!     Collider::ball(1.0),
//! ));
//!
//! // Make their bodies
//! physics.follow(&world);
//!
//! // In game loop
//! for entity in physics.step(delta_time, &world) {
//!     mark_transform_dirty(&mut world, entity);
//! }
//! ```

mod components;
pub mod debug_render;
mod ground;
mod settings;
pub mod system;
mod world;

pub use components::*;
pub use debug_render::submit_collider_debug_draws;
pub use settings::PhysicsSettings;
pub use system::{PhysicsFollowSystem, PhysicsHoldSystem, PhysicsStepSystem};
pub use world::{PhysicsWorld, RayHit};

use crate::engine::ecs::hierarchy::{children_of, mark_transform_dirty, WorldPlace};
use std::collections::HashMap;

/// Clear every Rapier body/collider and re-register the ECS world's physics
/// entities from scratch.
///
/// This is the *only* body-registration entry point (Task 39.8 P2): every
/// content moment funnels through it via the world-population helper, so
/// P5 has exactly one call to move into `RapierPhysicsPlugin`. Clearing
/// first makes it idempotent — running it twice on the same world cannot
/// double-register.
pub fn rebuild_bodies_from_world(physics_world: &mut PhysicsWorld, world: &mut hecs::World) {
    physics_world.rigid_body_set = rapier3d::prelude::RigidBodySet::new();
    physics_world.collider_set = rapier3d::prelude::ColliderSet::new();
    physics_world.island_manager = rapier3d::prelude::IslandManager::new();
    physics_world.broad_phase = rapier3d::prelude::DefaultBroadPhase::new();
    physics_world.narrow_phase = rapier3d::prelude::NarrowPhase::new();
    physics_world.impulse_joint_set = rapier3d::prelude::ImpulseJointSet::new();
    physics_world.multibody_joint_set = rapier3d::prelude::MultibodyJointSet::new();
    physics_world.ccd_solver = rapier3d::prelude::CCDSolver::new();
    physics_world.query_pipeline = rapier3d::prelude::QueryPipeline::new();
    physics_world.prev_poses.clear();
    physics_world.made.clear();
    physics_world.ground.clear();
    physics_world.reset_accumulator();
    // The handles that the components have are dangling now, and it gives them new ones.
    physics_world.follow(world);
}

/// Register **one** entity's body/collider, if it has both and is not
/// already registered.
///
/// The same call `rebuild_bodies_from_world` makes per entity, reachable on
/// its own — because a whole-world rebuild is the wrong tool for an entity
/// that appeared mid-play. A graph-spawned prefab with a `RigidBody` used to
/// get a `handle: None` that nothing ever filled, so it sat in the world
/// looking physical and never fell.
///
/// Returns whether a body was created. No-op when the entity lacks a
/// Transform/RigidBody/Collider triple — a prefab with only a mesh is a
/// normal thing to spawn.
///
/// Note: this creates the body. *Stepping* it still requires the Rapier
/// plugin to be active — `PhysicsWorld` is engine-core (39.8 D7), the
/// stepping system is the plugin's.
pub fn register_entity(
    physics_world: &mut PhysicsWorld,
    world: &mut hecs::World,
    entity: hecs::Entity,
) -> bool {
    use crate::engine::ecs::components::Transform;

    let mut query = world.query_one::<(&mut RigidBody, &mut Collider)>(entity);
    let Some((rigidbody, collider)) = query.as_mut().ok().and_then(|query| query.get()) else {
        return false;
    };
    if world.get::<&Transform>(entity).is_err() {
        return false;
    }
    if rigidbody.handle.is_some() {
        return false;
    }
    physics_world.register_entity(&WorldPlace::of(world, entity), rigidbody, collider);
    true
}

/// Remove one entity's body (and, with it, its attached colliders) from
/// Rapier, clearing the ECS-side handles.
///
/// The mirror of [`register_entity`], and the reason a graph despawn is not
/// simply `world.despawn`: the entity goes, but Rapier keeps simulating an
/// invisible body at the last known position — a leak that also keeps
/// colliding with things.
///
/// Returns whether a body was removed.
pub fn deregister_entity(
    physics_world: &mut PhysicsWorld,
    world: &mut hecs::World,
    entity: hecs::Entity,
) -> bool {
    let handle = match world.get::<&RigidBody>(entity) {
        Ok(rb) => rb.handle,
        Err(_) => None,
    };
    let Some(handle) = handle else {
        return false;
    };
    // The collider handle the ECS holds is a child of this body.
    physics_world.remove_body(handle);
    if let Ok(mut rb) = world.get::<&mut RigidBody>(entity) {
        rb.handle = None;
    }
    if let Ok(mut col) = world.get::<&mut Collider>(entity) {
        col.handle = None;
    }
    true
}

/// Where entities and all that is below them are drawn, before somebody edits them while the
/// simulation runs.
pub struct BeforeEdit {
    edited: Vec<hecs::Entity>,
    places: HashMap<hecs::Entity, WorldPlace>,
}

impl BeforeEdit {
    pub fn of(world: &hecs::World, edited: Vec<hecs::Entity>) -> Self {
        let mut places = HashMap::new();
        let mut rest = edited.clone();
        while let Some(entity) = rest.pop() {
            let place = WorldPlace::of(world, entity);
            if places.insert(entity, place).is_none() {
                rest.extend(children_of(world, entity));
            }
        }
        Self { edited, places }
    }

    /// After the edit: makes the bodies what their components say.
    ///
    /// What is below one that moved goes along, but no dynamic body: its transform is put
    /// back to where physics has it. A kinematic one is there at once, and does not hit what
    /// is on its way.
    pub fn make_bodies(self, physics_world: &mut PhysicsWorld, world: &mut hecs::World) {
        // First, as the place of the others can depend on it.
        let is_edited = |entity| self.edited.contains(&entity);
        for entity in physics_world.hold_children_but(world, is_edited) {
            mark_transform_dirty(world, entity);
        }
        let mut is_new = false;
        for (&entity, before) in &self.places {
            if is_edited(entity) || !physics_world.is_dynamic(world, entity) {
                is_new |= physics_world.make_again(world, entity, before);
            }
        }
        if is_new {
            physics_world.refresh_queries();
        }
    }
}

// Re-export useful Rapier types
pub use rapier3d::prelude::{ColliderHandle, RigidBodyHandle};
