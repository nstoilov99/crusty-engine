//! Third-person orbit camera (Task 41.6 D3).
//!
//! Per `(Transform, Camera, OrbitCamera)` entity: the `look` axis turns
//! yaw/pitch, scroll zooms the boom, the pivot sits `pivot_height` above the
//! target and `shoulder` to its right, and the boom is shortened by a ray
//! from the pivot so walls never sit between camera and character. The
//! Camera entity's `Transform` is written directly — no hierarchy, the boom
//! is computed.
//!
//! Rotation convention: both hosts derive the view from the entity's render
//! matrix as forward = −column 2, which in Z-up is the entity's **local +X**.
//! `look_rotation` therefore aims local +X at the pivot with local +Z kept
//! roll-free (right = local +Y).
//!
//! Runs in `Update`: after the physics step (the target's body has moved)
//! and before transform propagation (the viewport follows this frame).

use game_shared::components::{CharacterMovement, OrbitCamera, PlayerInput};
use glam::{Quat, Vec3};
use rust_engine::engine::ecs::access::SystemDescriptor;
use rust_engine::engine::ecs::commands::CommandBuffer;
use rust_engine::engine::ecs::components::{Camera, EntityGuid, Transform, TransformDirty};
use rust_engine::engine::ecs::hierarchy::{Parent, WorldPlace};
use rust_engine::engine::ecs::resources::Resources;
use rust_engine::engine::ecs::schedule::System;
use rust_engine::engine::ecs::system_names;
use rust_engine::engine::input::subsystem::InputSubsystem;
use rust_engine::engine::math::exact_rot;
use rust_engine::engine::physics::{PhysicsWorld, RigidBody, RigidBodyHandle};
use rust_engine::InputManager;
use uuid::Uuid;

/// Clearance kept between a boom hit and the camera, metres.
const BOOM_PADDING: f32 = 0.2;
/// Boom length change per scroll line, metres (scroll up zooms in).
const ZOOM_PER_LINE: f32 = 0.5;
/// Enhanced Input action used when the target carries no `PlayerInput`.
const DEFAULT_LOOK_ACTION: &str = "look";

/// What the camera needs from the entity it follows.
struct Target {
    position: Vec3,
    body: Option<RigidBodyHandle>,
    look_action: String,
}

pub struct OrbitCameraSystem;

impl System for OrbitCameraSystem {
    fn run(
        &mut self,
        world: &hecs::World,
        resources: &mut Resources,
        commands: &mut CommandBuffer,
    ) {
        let cams: Vec<(hecs::Entity, Option<Uuid>)> = world
            .query::<(&Camera, &OrbitCamera)>()
            .with::<&Transform>()
            .iter()
            .map(|(e, (_, oc))| (e, oc.target))
            .collect();
        if cams.is_empty() {
            return;
        }
        let scroll = resources
            .get::<InputManager>()
            .map_or(0.0, |im| im.scroll_delta());
        let Some(input) = resources.get::<InputSubsystem>() else {
            return;
        };
        let Some(physics) = resources.get::<PhysicsWorld>() else {
            return;
        };

        for (entity, target_guid) in cams {
            let Some(target) = resolve_target(world, physics, target_guid) else {
                continue;
            };
            let look = input.axis_2d(&target.look_action);
            let Ok(mut query) = world.query_one::<(&mut Transform, &mut OrbitCamera)>(entity)
            else {
                continue;
            };
            let Some((transform, oc)) = query.get() else {
                continue;
            };

            oc.yaw = wrap_angle(oc.yaw + look.0 * oc.sensitivity);
            oc.pitch = clamp_pitch(
                oc.pitch - look.1 * oc.sensitivity,
                oc.pitch_min_deg,
                oc.pitch_max_deg,
            );
            oc.distance = within(
                oc.distance - scroll * ZOOM_PER_LINE,
                oc.min_distance,
                oc.max_distance,
            );

            let pivot = boom_pivot(target.position, oc.yaw, oc.pivot_height, oc.shoulder);
            let fwd = forward(oc.yaw, oc.pitch);
            let hit = physics
                .raycast_filtered(pivot, -fwd, oc.distance, target.body)
                .map(|h| h.distance);
            let len = boom_length(oc.distance, hit);

            transform.position = pivot - fwd * len;
            transform.rotation = look_rotation(oc.yaw, oc.pitch);
            commands.mark_transform_dirty(entity);
        }
    }

    fn name(&self) -> &str {
        system_names::ORBIT_CAMERA
    }
}

impl OrbitCameraSystem {
    pub fn descriptor() -> SystemDescriptor {
        let d = SystemDescriptor::new(system_names::ORBIT_CAMERA)
            .structural()
            .reads_resource::<InputSubsystem>()
            // Scroll is not an Enhanced Input action; read the raw delta.
            .reads_resource::<InputManager>()
            .reads_resource::<PhysicsWorld>()
            .writes::<Transform>()
            .writes::<TransformDirty>()
            .writes::<OrbitCamera>()
            .reads::<Camera>()
            .reads::<EntityGuid>()
            .reads::<Parent>()
            .reads::<RigidBody>()
            .reads::<CharacterMovement>()
            .reads::<PlayerInput>()
            .after(system_names::PHYSICS_STEP)
            .before(system_names::TRANSFORM_PROPAGATION);
        // The graph runner writes `Transform` in the same stage; a graph should
        // see this frame's movement and the camera should follow the graph's
        // result.
        #[cfg(feature = "graph-scripting")]
        let d = d.after(system_names::GRAPH_SCRIPT_RUNNER);
        d
    }
}

/// The followed entity: the one whose `EntityGuid` is `target`, or none if
/// nobody has it. A camera without a target follows the first
/// `CharacterMovement` entity. Its body excludes itself from the boom ray.
fn resolve_target(
    world: &hecs::World,
    physics: &PhysicsWorld,
    target: Option<Uuid>,
) -> Option<Target> {
    // A graph can have moved the parent, which takes no body along.
    let place = |entity, rb: Option<&RigidBody>| {
        let is_child = world.satisfies::<&Parent>(entity).unwrap_or(false);
        let body = rb.filter(|_| is_child);
        let shown = body.and_then(|body| physics.shown_position(body));
        shown.unwrap_or_else(|| WorldPlace::of(world, entity).position())
    };
    let make = |entity, rb: Option<&RigidBody>, pi: Option<&PlayerInput>| Target {
        position: place(entity, rb),
        body: rb.and_then(RigidBody::physics_handle),
        look_action: pi.map_or(DEFAULT_LOOK_ACTION.to_string(), |p| p.look_action.clone()),
    };
    if let Some(guid) = target {
        return world
            .query::<(&EntityGuid, Option<&RigidBody>, Option<&PlayerInput>)>()
            .with::<&Transform>()
            .iter()
            .find(|(_, (g, ..))| g.0 == guid)
            .map(|(entity, (_, rb, pi))| make(entity, rb, pi));
    }
    world
        .query::<(Option<&RigidBody>, Option<&PlayerInput>)>()
        .with::<(&CharacterMovement, &Transform)>()
        .iter()
        .next()
        .map(|(entity, (rb, pi))| make(entity, rb, pi))
}

/// Unit view direction for a heading `yaw` (0 = +X) and elevation `pitch`
/// (positive = up), Z-up.
pub fn forward(yaw: f32, pitch: f32) -> Vec3 {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    Vec3::new(cp * cy, cp * sy, sp)
}

/// Camera right for a heading `yaw`: +Y at yaw 0.
pub fn right(yaw: f32) -> Vec3 {
    let (sy, cy) = yaw.sin_cos();
    Vec3::new(-sy, cy, 0.0)
}

/// Pivot: `pivot_height` above the target's origin, `shoulder` along the
/// camera's right.
pub fn boom_pivot(target: Vec3, yaw: f32, pivot_height: f32, shoulder: f32) -> Vec3 {
    target + Vec3::new(0.0, 0.0, pivot_height) + right(yaw) * shoulder
}

/// Shortest boom a wall can push the camera to (`min_distance` is the
/// scroll-zoom floor, not a collision floor — a camera held at
/// `min_distance` inside a wall is worse than one at the pivot).
const BOOM_COLLISION_MIN: f32 = 0.05;

/// Boom length after collision: a hit at `hit_distance` pulls the camera to
/// `BOOM_PADDING` before it (down to [`BOOM_COLLISION_MIN`]), never further
/// than `distance`.
pub fn boom_length(distance: f32, hit_distance: Option<f32>) -> f32 {
    match hit_distance {
        Some(h) => (h - BOOM_PADDING).clamp(BOOM_COLLISION_MIN, distance.max(BOOM_COLLISION_MIN)),
        None => distance,
    }
}

/// Roll-free rotation aiming local +X along `forward(yaw, pitch)` with local
/// +Y kept horizontal (the render side reads forward from local +X).
pub fn look_rotation(yaw: f32, pitch: f32) -> Quat {
    // Pitch about local Y first (positive pitch = nose up = rotate X toward
    // +Z, which is a negative rotation about +Y), then yaw about world Z.
    exact_rot::quat_mul(
        Quat::from_axis_angle(Vec3::Z, yaw),
        Quat::from_axis_angle(Vec3::Y, -pitch),
    )
}

/// Clamp a pitch in radians to degree limits.
pub fn clamp_pitch(pitch: f32, min_deg: f32, max_deg: f32) -> f32 {
    within(pitch, min_deg.to_radians(), max_deg.to_radians())
}

/// Not `clamp`, which panics if a file has the bounds the wrong way round or NaN.
fn within(value: f32, min: f32, max: f32) -> f32 {
    value.max(min).min(max)
}

fn wrap_angle(a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (a + PI).rem_euclid(TAU) - PI
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-5
    }

    #[test]
    fn forward_and_right_follow_the_zup_convention() {
        assert!(close(forward(0.0, 0.0), Vec3::X));
        assert!(close(forward(FRAC_PI_2, 0.0), Vec3::Y));
        assert!(close(forward(0.0, FRAC_PI_2), Vec3::Z), "pitch up is +Z");
        assert!(close(right(0.0), Vec3::Y));
        assert!(close(right(FRAC_PI_2), Vec3::NEG_X));
    }

    #[test]
    fn a_camera_whose_target_is_gone_follows_nobody_else() {
        let mut world = hecs::World::new();
        let at = |x: f32| Transform::new(Vec3::new(x, 0.0, 0.0));
        let friend = EntityGuid::new().0;
        world.spawn((CharacterMovement::default(), at(1.0)));
        world.spawn((EntityGuid(friend), at(2.0)));
        let physics = PhysicsWorld::new();
        let x = |target| resolve_target(&world, &physics, target).map(|t| t.position.x);
        assert_eq!(x(None), Some(1.0), "the first character");
        assert_eq!(x(Some(friend)), Some(2.0));
        assert_eq!(x(Some(EntityGuid::new().0)), None);
    }

    /// A graph moves the parent of the body, and physics has the body where it was.
    #[test]
    fn the_camera_looks_at_the_body_and_not_at_where_its_parent_went() {
        use rust_engine::engine::ecs::hierarchy::set_parent;
        use rust_engine::engine::ecs::schedule::run_system;
        let mut world = hecs::World::new();
        let parent = world.spawn((Transform::default(),));
        let body = (
            RigidBody::dynamic(),
            rust_engine::engine::physics::Collider::ball(0.1),
        );
        let target = world.spawn((Transform::new(Vec3::X), CharacterMovement::default()));
        let _ = world.insert(target, body);
        assert!(set_parent(&mut world, target, parent));
        let camera = OrbitCamera {
            shoulder: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            ..Default::default()
        };
        let camera = world.spawn((Transform::default(), Camera::default(), camera));
        let mut physics = PhysicsWorld::new();
        physics.follow(&world);
        let mut resources = Resources::new();
        resources.insert(physics);
        resources.insert(InputSubsystem::new(Default::default()));
        let mut look = || {
            let commands = &mut CommandBuffer::new();
            run_system(&mut OrbitCameraSystem, &mut world, &mut resources, commands);
            let at = world.get::<&Transform>(camera).map(|it| it.position);
            if let Ok(mut parent) = world.get::<&mut Transform>(parent) {
                parent.position.x = 10.0;
            }
            at.expect("a camera")
        };
        let before = look();
        assert_ne!(before, Vec3::ZERO);
        assert!((look() - before).length() < 1e-4);
    }

    #[test]
    fn pivot_is_above_and_to_the_right_of_the_target() {
        let p = boom_pivot(Vec3::new(1.0, 2.0, 0.0), 0.0, 1.4, 0.4);
        assert!(close(p, Vec3::new(1.0, 2.4, 1.4)));
        let p = boom_pivot(Vec3::ZERO, FRAC_PI_2, 1.4, 0.4);
        assert!(close(p, Vec3::new(-0.4, 0.0, 1.4)));
    }

    #[test]
    fn boom_shortens_on_hit_with_padding_and_floors_at_min() {
        assert_eq!(boom_length(3.5, None), 3.5);
        assert!((boom_length(3.5, Some(2.0)) - 1.8).abs() < 1e-6);
        assert!(
            (boom_length(3.5, Some(0.5)) - 0.3).abs() < 1e-6,
            "a wall inside the zoom floor still keeps the camera in front of it"
        );
        assert_eq!(
            boom_length(3.5, Some(0.1)),
            BOOM_COLLISION_MIN,
            "never behind the pivot"
        );
        assert_eq!(boom_length(3.5, Some(3.5)), 3.3);
    }

    #[test]
    fn look_rotation_aims_local_x_at_forward_and_stays_level() {
        for (yaw, pitch) in [(0.0, 0.0), (0.7, 0.3), (-2.0, -0.9), (3.0, 1.1)] {
            let q = look_rotation(yaw, pitch);
            let fwd = exact_rot::rotate(q, Vec3::X);
            assert!(
                close(fwd, forward(yaw, pitch)),
                "yaw {yaw} pitch {pitch}: {fwd:?}"
            );
            let rgt = exact_rot::rotate(q, Vec3::Y);
            assert!(close(rgt, right(yaw)), "right stays horizontal: {rgt:?}");
            let up = exact_rot::rotate(q, Vec3::Z);
            assert!(up.z > 0.0, "never upside down");
        }
    }

    #[test]
    fn camera_sits_behind_the_pivot() {
        let pivot = boom_pivot(Vec3::ZERO, 0.0, 1.4, 0.0);
        let cam = pivot - forward(0.0, 0.0) * 3.5;
        assert!(close(cam, Vec3::new(-3.5, 0.0, 1.4)));
    }

    #[test]
    fn pitch_clamps_to_degree_limits() {
        assert!((clamp_pitch(2.0, -60.0, 70.0) - 70.0_f32.to_radians()).abs() < 1e-6);
        assert!((clamp_pitch(-2.0, -60.0, 70.0) + 60.0_f32.to_radians()).abs() < 1e-6);
        assert_eq!(clamp_pitch(0.1, -60.0, 70.0), 0.1);
        // As a file can have them.
        assert_eq!(within(5.0, 9.0, 1.0), 1.0);
        assert_eq!(within(5.0, f32::NAN, f32::NAN), 5.0);
    }
}
