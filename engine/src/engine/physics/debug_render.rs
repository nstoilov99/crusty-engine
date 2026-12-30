//! Debug visualization for physics colliders.
//!
//! Iterates ECS entities with `Transform + Collider` components and submits
//! wireframe lines for colliders that have `debug_draw_visible` enabled, or
//! for all of them when the viewer asks for that.
//! All geometry is generated directly in Z-up game space from the ECS data.

use crate::engine::debug_draw::primitives::{box_lines, capsule_lines, sphere_lines};
use crate::engine::debug_draw::{DebugDrawBuffer, DebugDrawOptions};
use crate::engine::ecs::components::Transform;
use crate::engine::ecs::hierarchy::WorldPlace;
use crate::engine::physics::components::{Collider, ColliderShape};
use glam::Vec3;
use hecs::World;

const COLLIDER_COLOR: [f32; 4] = [0.0, 1.0, 0.0, 0.5];

/// Submit the wireframes of the colliders with `debug_draw_visible`, for the
/// gizmos, and of every collider, for the collision.
///
/// Reads the shape and the place in the world from ECS components, which is what the
/// physics world makes a body from: it ignores the scale.
/// No Rapier physics access needed.
pub fn submit_collider_debug_draws(
    world: &World,
    options: DebugDrawOptions,
    buffer: &mut DebugDrawBuffer,
) {
    for (entity, collider) in world.query::<&Collider>().with::<&Transform>().iter() {
        if !(options.collision || options.gizmos && collider.debug_draw_visible) {
            continue;
        }

        let lines = match &collider.shape {
            ColliderShape::Cuboid { half_extents } => {
                box_lines([0.0; 3], (*half_extents).into(), COLLIDER_COLOR)
            }
            ColliderShape::Ball { radius } => sphere_lines([0.0; 3], *radius, COLLIDER_COLOR),
            ColliderShape::Capsule {
                half_height,
                radius,
            } => capsule_lines([0.0; 3], *half_height, *radius, COLLIDER_COLOR),
        };
        let stand = WorldPlace::of(world, entity);
        let place = |p: [f32; 3]| (stand.position() + stand.rotation() * Vec3::from(p)).into();
        for line in lines {
            buffer.line(place(line.start), place(line.end), line.color);
        }
    }
}
