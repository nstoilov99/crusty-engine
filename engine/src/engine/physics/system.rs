//! Physics step system — wraps `PhysicsWorld::step()` as a scheduled system.

use super::PhysicsWorld;
use crate::engine::ecs::commands::CommandBuffer;
use crate::engine::ecs::resources::{Resources, Time};
use crate::engine::ecs::schedule::System;

/// Runs the fixed-timestep physics simulation each frame.
///
/// Reads `Time` for delta, writes `PhysicsWorld` (the Rapier state),
/// and writes `Transform` / `TransformDirty` components for dynamic bodies.
pub struct PhysicsStepSystem;

impl System for PhysicsStepSystem {
    fn run(
        &mut self,
        world: &hecs::World,
        resources: &mut Resources,
        commands: &mut CommandBuffer,
    ) {
        crate::profile_scope!("physics_step");
        let delta_time = resources.get::<Time>().map(|t| t.delta).unwrap_or(0.0);
        if let Some(physics) = resources.get_mut::<PhysicsWorld>() {
            for entity in physics.step(delta_time, world) {
                commands.mark_transform_dirty(entity);
            }
        }
    }

    fn name(&self) -> &str {
        "PhysicsStepSystem"
    }
}

/// Keeps the dynamic bodies that have a parent where physics has them, whatever moved the
/// parent after the step.
pub struct PhysicsHoldSystem;

impl System for PhysicsHoldSystem {
    fn run(
        &mut self,
        world: &hecs::World,
        resources: &mut Resources,
        commands: &mut CommandBuffer,
    ) {
        if let Some(physics) = resources.get::<PhysicsWorld>() {
            for entity in physics.hold_children(world) {
                commands.mark_transform_dirty(entity);
            }
        }
    }

    fn name(&self) -> &str {
        "PhysicsHoldSystem"
    }
}

/// While the scene is edited, its bodies are those that its components describe.
pub struct PhysicsFollowSystem;

impl System for PhysicsFollowSystem {
    fn run(&mut self, world: &hecs::World, resources: &mut Resources, _: &mut CommandBuffer) {
        if let Some(physics) = resources.get_mut::<PhysicsWorld>() {
            physics.follow(world);
        }
    }

    fn name(&self) -> &str {
        "PhysicsFollowSystem"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::components::{Transform, TransformDirty};
    use crate::engine::ecs::schedule::run_system;
    use crate::engine::physics::{register_entity, Collider, RigidBody};

    #[test]
    fn a_moved_body_is_marked_for_propagation() {
        let mut world = hecs::World::new();
        let mut physics = PhysicsWorld::new();
        let mut time = Time::new();
        time.delta = physics.fixed_dt();
        let mut spawn = |body: RigidBody| {
            let transform = Transform::new(glam::Vec3::ZERO);
            let entity = world.spawn((transform, body, Collider::ball(0.1)));
            register_entity(&mut physics, &mut world, entity);
            entity
        };
        let falling = spawn(RigidBody::dynamic());
        let fixed = spawn(RigidBody::fixed());
        let mut resources = Resources::new();
        resources.insert(time);
        resources.insert(physics);

        run_system(
            &mut PhysicsStepSystem,
            &mut world,
            &mut resources,
            &mut CommandBuffer::new(),
        );
        assert!(world.get::<&TransformDirty>(falling).is_ok());
        assert!(world.get::<&TransformDirty>(fixed).is_err());
    }
}
