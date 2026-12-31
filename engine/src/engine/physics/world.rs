//! Physics world management using Rapier 3D
//!
//! Rapier has no up axis of its own, so it runs in the engine's Z-up game space
//! (X=forward, Y=right, Z=up). Values pass through unchanged; `to_na` and its
//! siblings only change the maths library's types.

use super::components::{
    Collider as EcsCollider, ColliderShape, RigidBody as EcsRigidBody,
    RigidBodyType as EcsRigidBodyType, Velocity as EcsVelocity,
};
use crate::engine::ecs::components::Transform;
use crate::engine::ecs::hierarchy::{Parent, WorldPlace};
use glam::{Quat, Vec3};
use hecs::{Entity, World};
use rapier3d::na::{Isometry3, Point3, Quaternion, UnitQuaternion, Vector3};
use rapier3d::prelude::{
    CCDSolver, ColliderBuilder, ColliderHandle, ColliderSet, DefaultBroadPhase, ImpulseJointSet,
    IntegrationParameters, IslandManager, MultibodyJointSet, NarrowPhase, PhysicsPipeline,
    QueryFilter, QueryPipeline, Ray, RigidBodyBuilder, RigidBodyHandle, RigidBodySet, SharedShape,
};
use std::collections::{BTreeMap, HashMap, HashSet};

// TODO(CRU-102): Rapier's own types are glam from 0.32 on. The upgrade removes these
// four and their copies in `game_shared/src/collision/store.rs`.
pub(super) fn to_na(v: Vec3) -> Vector3<f32> {
    Vector3::new(v.x, v.y, v.z)
}

pub(super) fn from_na(v: &Vector3<f32>) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// Normalizes: scenes and scripts may hold a quaternion that is not unit length.
fn rotation_to_na(q: Quat) -> UnitQuaternion<f32> {
    UnitQuaternion::from_quaternion(Quaternion::new(q.w, q.x, q.y, q.z))
}

fn rotation_from_na(q: &UnitQuaternion<f32>) -> Quat {
    Quat::from_xyzw(q.i, q.j, q.k, q.w)
}

/// A [`PhysicsWorld::raycast_filtered`] hit, in Z-up game space.
pub struct RayHit {
    pub collider: ColliderHandle,
    /// Distance along the ray (assuming a unit-length direction).
    pub distance: f32,
    pub point: Vec3,
    /// Surface normal at the hit, unit length.
    pub normal: Vec3,
}

/// All that a body is made from, by its bits: a number that is none is like itself.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Recipe([u32; 23]);

impl Recipe {
    fn of(place: &WorldPlace, body: &EcsRigidBody, collider: &EcsCollider) -> Self {
        let (shape, sizes) = match collider.shape {
            ColliderShape::Cuboid { half_extents } => (0, half_extents.to_array()),
            ColliderShape::Ball { radius } => (1, [radius, 0.0, 0.0]),
            ColliderShape::Capsule {
                half_height,
                radius,
            } => (2, [half_height, radius, 0.0]),
        };
        let [a, b, c] = sizes;
        let (position, turn) = (place.position(), place.rotation());
        let [lock_x, lock_y, lock_z] = body.lock_rotation;
        // A list, so that the compiler counts.
        Self([
            shape,
            body.body_type as u32,
            body.linear_damping.to_bits(),
            body.angular_damping.to_bits(),
            body.gravity_scale.to_bits(),
            collider.friction.to_bits(),
            collider.restitution.to_bits(),
            a.to_bits(),
            b.to_bits(),
            c.to_bits(),
            position.x.to_bits(),
            position.y.to_bits(),
            position.z.to_bits(),
            turn.x.to_bits(),
            turn.y.to_bits(),
            turn.z.to_bits(),
            turn.w.to_bits(),
            body.can_sleep.into(),
            body.continuous_collision.into(),
            collider.is_sensor.into(),
            lock_x.into(),
            lock_y.into(),
            lock_z.into(),
        ])
    }

    /// Whether it differs in nothing but the place.
    fn is_like(mut self, other: &Self) -> bool {
        const PLACE: std::ops::Range<usize> = 10..17;
        self.0[PLACE].copy_from_slice(&other.0[PLACE]);
        self == *other
    }
}

/// Manages Rapier physics simulation
///
/// # Example
/// ```ignore
/// let mut physics = PhysicsWorld::new();
///
/// // Make the bodies of the entities that have the components
/// physics.follow(&world);
///
/// // In game loop
/// for entity in physics.step(delta_time, &world) {
///     mark_transform_dirty(&mut world, entity);
/// }
/// ```
pub struct PhysicsWorld {
    // Rapier data structures
    pub rigid_body_set: RigidBodySet,
    pub collider_set: ColliderSet,
    pub integration_parameters: IntegrationParameters,
    pub physics_pipeline: PhysicsPipeline,
    pub island_manager: IslandManager,
    pub broad_phase: DefaultBroadPhase,
    pub narrow_phase: NarrowPhase,
    pub impulse_joint_set: ImpulseJointSet,
    pub multibody_joint_set: MultibodyJointSet,
    pub ccd_solver: CCDSolver,
    pub query_pipeline: QueryPipeline,

    // Configuration
    pub gravity: Vector3<f32>,

    // Fixed timestep accumulator
    accumulator: f32,
    fixed_dt: f32,
    /// Every dynamic body's pose before its latest fixed step (Task 41.6
    /// P6, F3): the presentation pass after the accumulator loop lerps from
    /// here to the current pose by the accumulator fraction, so a 60 Hz
    /// simulation renders smoothly at any frame rate.
    pub(super) prev_poses: HashMap<RigidBodyHandle, Isometry3<f32>>,
    /// What each body was made from: see [`Self::follow`].
    pub(super) made: HashMap<RigidBodyHandle, Recipe>,
    /// By row and column of its cell: see [`Self::lay_ground`].
    pub(super) ground: BTreeMap<(i32, i32), RigidBodyHandle>,
}

impl PhysicsWorld {
    /// Create a new physics world with default settings
    pub fn new() -> Self {
        Self {
            rigid_body_set: RigidBodySet::new(),
            collider_set: ColliderSet::new(),
            integration_parameters: IntegrationParameters::default(),
            physics_pipeline: PhysicsPipeline::new(),
            island_manager: IslandManager::new(),
            broad_phase: DefaultBroadPhase::new(),
            narrow_phase: NarrowPhase::new(),
            impulse_joint_set: ImpulseJointSet::new(),
            multibody_joint_set: MultibodyJointSet::new(),
            ccd_solver: CCDSolver::new(),
            query_pipeline: QueryPipeline::new(),
            gravity: Vector3::new(0.0, 0.0, -9.81),
            accumulator: 0.0,
            fixed_dt: 1.0 / 60.0,
            prev_poses: HashMap::new(),
            made: HashMap::new(),
            ground: BTreeMap::new(),
        }
    }

    /// Makes the bodies those of the scene again after any edit of it: a changed,
    /// added or removed component, a deleted object, an undo. The simulation does not
    /// run then, so a body has nothing that its components do not have.
    pub fn follow(&mut self, scene: &World) {
        crate::profile_function!();
        let mut left: HashSet<RigidBodyHandle> = self.made.keys().copied().collect();
        type Parts<'a> = (
            hecs::Satisfies<&'a Transform>,
            Option<&'a mut EcsRigidBody>,
            Option<&'a mut EcsCollider>,
        );
        for (entity, parts) in scene.query::<Parts>().iter() {
            let (body, collider) = match parts {
                (true, Some(body), Some(collider)) => (body, collider),
                // One of them went, and the body goes with it.
                (_, body, collider) => {
                    body.into_iter().for_each(|it| it.handle = None);
                    collider.into_iter().for_each(|it| it.handle = None);
                    continue;
                }
            };
            let place = WorldPlace::of(scene, entity);
            // A handle that is not `left` belongs to a body before this one, or is one
            // of a body that is gone.
            if let Some(handle) = body.handle.filter(|handle| left.contains(handle)) {
                if self.made.get(&handle) == Some(&Recipe::of(&place, body, collider)) {
                    left.remove(&handle);
                    // It may be a new one that is like the old one.
                    let body = self.rigid_body_set.get(handle);
                    collider.handle = body.and_then(|it| it.colliders().first().copied());
                    continue;
                }
            }
            (body.handle, collider.handle) = (None, None);
            self.register_entity(&place, body, collider);
        }
        for handle in left {
            self.remove_body(handle);
        }
    }

    /// Another body in place of the one of `entity`, from its components as they are now.
    /// `before`: where it was drawn before the edit. A dynamic one goes on from where the
    /// simulation has it, which is further, and as fast as it was: only what the edit moved is
    /// moved. Returns whether it made one: not if nothing is different, or a body at
    /// rest would wake up.
    pub(super) fn make_again(
        &mut self,
        scene: &World,
        entity: Entity,
        before: &WorldPlace,
    ) -> bool {
        let parts = scene.query_one::<(&mut EcsRigidBody, &mut EcsCollider)>(entity);
        let Ok(mut parts) = parts else {
            return false;
        };
        let Some((body, collider)) = parts.get() else {
            return false;
        };
        let Some(old) = body.handle else {
            return false;
        };
        let now = WorldPlace::of(scene, entity);
        let is_there = (now.position(), now.rotation()) == (before.position(), before.rotation());
        let recipe = Recipe::of(&now, body, collider);
        if is_there && self.made.get(&old).is_some_and(|it| it.is_like(&recipe)) {
            return false;
        }
        let was = self.rigid_body_set.get(old).filter(|it| it.is_dynamic());
        let was = was.map(|it| (*it.position(), *it.linvel(), *it.angvel()));
        let previous = self.prev_poses.get(&old).copied();
        self.remove_body(old);
        (body.handle, collider.handle) = (None, None);
        self.register_entity(&now, body, collider);
        let Some(handle) = body.handle else {
            return false;
        };
        let new = self.rigid_body_set.get_mut(handle);
        if let (Some(new), Some((pose, linear, angular))) = (new, was) {
            if new.is_dynamic() {
                let way = to_na(now.position() - before.position());
                let turn = (now.rotation() != before.rotation()).then(|| {
                    rotation_to_na(now.rotation()) * rotation_to_na(before.rotation()).inverse()
                });
                let moved = |pose: Isometry3<f32>| {
                    let rotation = turn.map_or(pose.rotation, |turn| turn * pose.rotation);
                    Isometry3::from_parts((pose.translation.vector + way).into(), rotation)
                };
                new.set_position(moved(pose), true);
                new.set_linvel(linear, true);
                new.set_angvel(angular, true);
                let previous = moved(previous.unwrap_or(pose));
                self.prev_poses.insert(handle, previous);
            }
        }
        true
    }

    /// Whether physics has the place of this entity, and not its transform.
    pub(super) fn is_dynamic(&self, scene: &World, entity: Entity) -> bool {
        let body = scene.get::<&EcsRigidBody>(entity);
        body.is_ok_and(|body| dynamic_handle(&body).is_some())
    }

    /// Rays hit the bodies as they are now, and not as they were in the last step.
    pub(super) fn refresh_queries(&mut self) {
        let bodies = &self.rigid_body_set;
        bodies.propagate_modified_body_positions_to_colliders(&mut self.collider_set);
        self.query_pipeline.update(&self.collider_set);
    }

    /// Takes a body out, with its colliders.
    pub(super) fn remove_body(&mut self, handle: RigidBodyHandle) {
        self.rigid_body_set.remove(
            handle,
            &mut self.island_manager,
            &mut self.collider_set,
            &mut self.impulse_joint_set,
            &mut self.multibody_joint_set,
            true,
        );
        self.prev_poses.remove(&handle);
        self.made.remove(&handle);
    }

    /// Set gravity vector (Z-up)
    pub fn set_gravity(&mut self, gravity: Vec3) {
        let gravity = to_na(gravity);
        if gravity == self.gravity {
            return;
        }
        self.gravity = gravity;
        // A body at rest is asleep and would not notice.
        for (_, body) in self.rigid_body_set.iter_mut() {
            body.wake_up(true);
        }
    }

    /// Gravity vector, Z-up (default `(0, 0, -9.81)`).
    pub fn gravity(&self) -> Vec3 {
        from_na(&self.gravity)
    }

    /// Set fixed timestep for physics simulation (default: 1/60) — both the
    /// accumulator interval and the integrator's `dt`.
    pub fn set_timestep(&mut self, dt: f32) {
        self.fixed_dt = dt;
        self.integration_parameters.dt = dt;
    }

    /// The fixed simulation timestep, seconds. Per-frame control code that
    /// sets velocities must close gaps over *this* interval, not the render
    /// frame (Task 41.6 P6, F4).
    pub fn fixed_dt(&self) -> f32 {
        self.fixed_dt
    }

    /// Simulated time the next [`Self::step`] with this `delta_time` will
    /// integrate: the number of fixed steps the accumulator will release,
    /// times `fixed_dt` — at least one step's worth, so a velocity set to
    /// close a gap "this frame" divides by the horizon it is actually
    /// applied over (a 30 Hz frame runs two 60 Hz steps).
    pub fn integration_horizon(&self, delta_time: f32) -> f32 {
        let steps = ((self.accumulator + delta_time.max(0.0)) / self.fixed_dt).floor();
        steps.max(1.0) * self.fixed_dt
    }

    /// Reset the fixed-timestep accumulator to zero.
    /// Call after rebuilding physics to prevent stale time from triggering steps.
    pub fn reset_accumulator(&mut self) {
        self.accumulator = 0.0;
    }

    pub fn rigid_body_count(&self) -> u32 {
        self.rigid_body_set.len().min(u32::MAX as usize) as u32
    }

    /// Step physics with fixed timestep accumulator
    ///
    /// This accumulates frame time and runs physics at a fixed rate
    /// to ensure deterministic simulation.
    ///
    /// Returns the entities whose `Transform` it wrote, for the caller to mark
    /// dirty. One can be in there more than once.
    pub fn step(&mut self, delta_time: f32, ecs_world: &World) -> Vec<Entity> {
        crate::profile_function!();
        let mut moved = Vec::new();

        self.accumulator += delta_time;

        // A kinematic body below a dynamic one goes to where that one is, and not to where
        // it was drawn, between two steps. After the first step the transforms have it.
        if self.accumulator >= self.fixed_dt && has_kinematic_child(ecs_world) {
            self.place(ecs_world, |handle| self.simulated(handle), &mut moved);
        }

        while self.accumulator >= self.fixed_dt {
            self.snapshot_poses();
            // Sync ECS -> Physics (kinematic bodies)
            {
                crate::profile_scope!("physics_sync_to_rapier");
                self.sync_ecs_to_physics(ecs_world);
            }

            // Run physics step
            {
                crate::profile_scope!("physics_pipeline_step");
                self.physics_pipeline.step(
                    &self.gravity,
                    &self.integration_parameters,
                    &mut self.island_manager,
                    &mut self.broad_phase,
                    &mut self.narrow_phase,
                    &mut self.rigid_body_set,
                    &mut self.collider_set,
                    &mut self.impulse_joint_set,
                    &mut self.multibody_joint_set,
                    &mut self.ccd_solver,
                    Some(&mut self.query_pipeline),
                    &(),
                    &(),
                );
            }

            // Sync Physics -> ECS (dynamic bodies)
            {
                crate::profile_scope!("physics_sync_from_rapier");
                self.sync_physics_to_ecs(ecs_world, &mut moved);
            }

            self.accumulator -= self.fixed_dt;
        }

        // Presentation (F3): every frame, stepped or not, dynamic bodies
        // show the pose interpolated between their last two fixed steps.
        {
            crate::profile_scope!("physics_present");
            self.present(ecs_world, &mut moved);
        }
        moved
    }

    /// Remember every dynamic body's pose before a fixed step.
    fn snapshot_poses(&mut self) {
        for (handle, rb) in self.rigid_body_set.iter() {
            if rb.is_dynamic() {
                self.prev_poses.insert(handle, *rb.position());
            }
        }
    }

    /// Writes where each dynamic body is [shown](Self::shown) into its `Transform` (Z-up),
    /// for one with a parent against that. `moved` gets each body without a parent, and of
    /// the others those whose `Transform` is another one now.
    fn present(&self, ecs_world: &World, moved: &mut Vec<Entity>) {
        self.place(ecs_world, |handle| self.shown(handle), moved);
    }

    fn simulated(&self, handle: RigidBodyHandle) -> Option<Isometry3<f32>> {
        Some(*self.rigid_body_set.get(handle)?.position())
    }

    /// Where a body is drawn in this frame: between its last two fixed steps. Rotation is
    /// interpolated only for bodies with an unlocked rotation axis; a fully rotation-locked
    /// body (the character capsule) copies Rapier's rotation as-is — a controller owns that
    /// yaw and writes it every frame.
    fn shown(&self, handle: RigidBodyHandle) -> Option<Isometry3<f32>> {
        let rb = self.rigid_body_set.get(handle)?;
        let alpha = (self.accumulator / self.fixed_dt).clamp(0.0, 1.0);
        let curr = rb.position();
        let prev = self.prev_poses.get(&handle).unwrap_or(curr);
        let translation = prev
            .translation
            .vector
            .lerp(&curr.translation.vector, alpha);
        let rotation = if rb.is_rotation_locked().iter().all(|&locked| locked) {
            curr.rotation
        } else {
            prev.rotation
                .try_slerp(&curr.rotation, alpha, 1e-6)
                .unwrap_or(curr.rotation)
        };
        Some(Isometry3::from_parts(translation.into(), rotation))
    }

    /// Where an entity is drawn in this frame, also when something has moved a parent of it
    /// since the step: a dynamic body does not go along. For a system that runs before
    /// [`hold_children`](Self::hold_children) puts them back, such as the orbit camera, and
    /// with the same place as that.
    pub fn drawn_position(&self, ecs_world: &World, entity: Entity) -> Vec3 {
        let mut child = ecs_world.query_one::<&EcsRigidBody>(entity).ok();
        let body = child.as_mut().and_then(|it| it.get());
        let body = body.filter(|_| ecs_world.satisfies::<&Parent>(entity).unwrap_or(false));
        let shown = body.and_then(|body| self.shown(dynamic_handle(body)?));
        let shown = shown.map(|pose| from_na(&pose.translation.vector));
        shown.unwrap_or_else(|| WorldPlace::of(ecs_world, entity).position())
    }

    /// Puts each dynamic body with a parent back where [`present`](Self::present) showed
    /// it: a parent that moved since then has not taken it along. Returns those that it
    /// had to put back.
    pub fn hold_children(&self, ecs_world: &World) -> Vec<Entity> {
        self.hold_children_but(ecs_world, |_| false)
    }

    /// The same without those for which `is_free`.
    pub(super) fn hold_children_but(
        &self,
        ecs_world: &World,
        is_free: impl Fn(Entity) -> bool,
    ) -> Vec<Entity> {
        let mut moved = Vec::new();
        let mut children = ecs_world.query::<&EcsRigidBody>().with::<&Parent>();
        let children = children.iter().filter(|(entity, _)| !is_free(*entity));
        let children = children.filter_map(|(entity, body)| {
            let handle = dynamic_handle(body)?;
            Some((entity, self.shown(handle)?))
        });
        let children = children.collect();
        place_children(ecs_world, children, &mut moved);
        moved
    }

    /// Writes where physics has the dynamic bodies into their transforms.
    fn place(
        &self,
        ecs_world: &World,
        pose: impl Fn(RigidBodyHandle) -> Option<Isometry3<f32>>,
        moved: &mut Vec<Entity>,
    ) {
        let mut children = Vec::new();
        for (entity, (transform, rigidbody, is_child)) in ecs_world
            .query::<(&mut Transform, &EcsRigidBody, hecs::Satisfies<&Parent>)>()
            .iter()
        {
            let Some(pose) = dynamic_handle(rigidbody).and_then(&pose) else {
                continue;
            };
            if is_child {
                children.push((entity, pose));
                continue;
            }
            transform.position = from_na(&pose.translation.vector);
            transform.rotation = rotation_from_na(&pose.rotation);
            moved.push(entity);
        }
        place_children(ecs_world, children, moved);
    }

    /// Makes the body of an entity that stands there.
    /// Does nothing if already registered.
    pub(super) fn register_entity(
        &mut self,
        place: &WorldPlace,
        rigidbody: &mut EcsRigidBody,
        collider: &mut EcsCollider,
    ) {
        // Skip if already registered
        if rigidbody.handle.is_some() {
            return;
        }

        // Build Rapier rigidbody
        let rb_builder = match rigidbody.body_type {
            EcsRigidBodyType::Dynamic => RigidBodyBuilder::dynamic(),
            EcsRigidBodyType::Kinematic => RigidBodyBuilder::kinematic_position_based(),
            EcsRigidBodyType::Static => RigidBodyBuilder::fixed(),
        };

        let [lock_x, lock_y, lock_z] = rigidbody.lock_rotation;
        let rb = rb_builder
            .translation(to_na(place.position()))
            .rotation(rotation_to_na(place.rotation()).scaled_axis())
            .linear_damping(rigidbody.linear_damping)
            .angular_damping(rigidbody.angular_damping)
            .can_sleep(rigidbody.can_sleep)
            .gravity_scale(rigidbody.gravity_scale)
            .ccd_enabled(rigidbody.continuous_collision)
            .enabled_rotations(!lock_x, !lock_y, !lock_z)
            .build();

        let rb_handle = self.rigid_body_set.insert(rb);
        rigidbody.handle = Some(rb_handle);
        let recipe = Recipe::of(place, rigidbody, collider);
        self.made.insert(rb_handle, recipe);
        // No history yet: the presentation pass starts on the spawn pose.
        self.prev_poses
            .insert(rb_handle, *self.rigid_body_set[rb_handle].position());

        let shape = match &collider.shape {
            ColliderShape::Cuboid { half_extents } => {
                SharedShape::cuboid(half_extents.x, half_extents.y, half_extents.z)
            }
            ColliderShape::Ball { radius } => SharedShape::ball(*radius),
            ColliderShape::Capsule {
                half_height,
                radius,
            } => SharedShape::capsule_z(*half_height, *radius),
        };

        // Rapier combines the two colliders' frictions with `Average` by
        // default, so a "frictionless" (0.0) collider against a 0.8 floor
        // still gets 0.4 — enough to pin a character capsule on a stair
        // edge (Task 41.6 P7). A zero friction is a stated intent: make it
        // win the combination.
        let friction_rule = if collider.friction <= 0.0 {
            rapier3d::prelude::CoefficientCombineRule::Min
        } else {
            rapier3d::prelude::CoefficientCombineRule::Average
        };
        let col = ColliderBuilder::new(shape)
            .friction(collider.friction)
            .friction_combine_rule(friction_rule)
            .restitution(collider.restitution)
            .sensor(collider.is_sensor)
            .build();

        let col_handle =
            self.collider_set
                .insert_with_parent(col, rb_handle, &mut self.rigid_body_set);
        collider.handle = Some(col_handle);
    }

    /// Apply an impulse (Z-up) to a rigidbody
    pub fn apply_impulse(&mut self, handle: RigidBodyHandle, impulse: Vec3) {
        if let Some(rb) = self.rigid_body_set.get_mut(handle) {
            rb.apply_impulse(to_na(impulse), true);
        }
    }

    /// Apply a force (Z-up) to a rigidbody (continuous, cleared each step)
    pub fn apply_force(&mut self, handle: RigidBodyHandle, force: Vec3) {
        if let Some(rb) = self.rigid_body_set.get_mut(handle) {
            rb.add_force(to_na(force), true);
        }
    }

    /// A body's simulated position in Z-up game space — the authoritative
    /// pose, as opposed to the interpolated one on its `Transform`; `None`
    /// for a stale handle. Controllers probe from here (Task 41.6 P6, F3).
    pub fn body_position(&self, handle: RigidBodyHandle) -> Option<Vec3> {
        self.rigid_body_set
            .get(handle)
            .map(|rb| from_na(rb.translation()))
    }

    /// Linear velocity of a body in Z-up game space; `None` for a stale handle.
    pub fn linear_velocity(&self, handle: RigidBodyHandle) -> Option<Vec3> {
        self.rigid_body_set
            .get(handle)
            .map(|rb| from_na(rb.linvel()))
    }

    /// Set a body's linear velocity (Z-up game space) and wake it. The
    /// character controller drives its capsule this way (Task 41.6 D1).
    pub fn set_linear_velocity(&mut self, handle: RigidBodyHandle, velocity: Vec3) {
        if let Some(rb) = self.rigid_body_set.get_mut(handle) {
            rb.set_linvel(to_na(velocity), true);
        }
    }

    /// Set the friction coefficient of every collider attached to a body
    /// (Task 41.6 P7). The character controller runs frictionless while
    /// moving and grippy while standing, so it neither drags on risers nor
    /// slides off tread edges and slopes at rest.
    pub fn set_friction(&mut self, handle: RigidBodyHandle, friction: f32) {
        let Some(rb) = self.rigid_body_set.get(handle) else {
            return;
        };
        for &c in rb.colliders() {
            if let Some(col) = self.collider_set.get_mut(c) {
                if col.friction() != friction {
                    col.set_friction(friction);
                }
                // Controller-owned friction is a cap by intent: it must win
                // the combination whatever the collider was authored with.
                if col.friction_combine_rule() != rapier3d::prelude::CoefficientCombineRule::Min {
                    col.set_friction_combine_rule(rapier3d::prelude::CoefficientCombineRule::Min);
                }
            }
        }
    }

    /// How a body is turned, in Z-up game space; `None` for a stale handle.
    pub fn body_rotation(&self, handle: RigidBodyHandle) -> Option<Quat> {
        let rb = self.rigid_body_set.get(handle)?;
        Some(rotation_from_na(rb.rotation()))
    }

    /// Set a body's rotation in the world and wake it. The body owns the rotation of a
    /// dynamic one: every fixed step writes the `Transform` from it. A gameplay system may
    /// write that of an entity without a parent, too, to show it in this frame. That of a
    /// child is worked out against its parent. [`body_rotation`](Self::body_rotation) reads it.
    pub fn set_rotation(&mut self, handle: RigidBodyHandle, rotation: &Quat) {
        if let Some(rb) = self.rigid_body_set.get_mut(handle) {
            rb.set_rotation(rotation_to_na(*rotation), true);
        }
    }

    /// Cast a ray and return the first hit
    ///
    /// Returns (rigidbody handle, distance, hit point) if hit
    pub fn raycast(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
    ) -> Option<(RigidBodyHandle, f32, Vec3)> {
        let ray = Ray::new(Point3::from(to_na(origin)), to_na(direction));

        self.query_pipeline
            .cast_ray(
                &self.rigid_body_set,
                &self.collider_set,
                &ray,
                max_distance,
                true,
                QueryFilter::default(),
            )
            .map(|(handle, toi)| {
                let hit_point = ray.point_at(toi);
                let rb_handle = self.collider_set[handle].parent().unwrap();
                (rb_handle, toi, from_na(&hit_point.coords))
            })
    }

    /// Cast a ray and return the first hit *with its surface normal*,
    /// optionally excluding one rigid body (and every collider attached to
    /// it) — a character probing the ground must not hit itself.
    ///
    /// `origin` / `direction` are Z-up game space, like [`Self::raycast`]
    /// (which stays as-is for its callers); this variant exists for foot
    /// placement (Task 41.5 P6, I-D4).
    pub fn raycast_filtered(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
        exclude: Option<RigidBodyHandle>,
    ) -> Option<RayHit> {
        let ray = Ray::new(Point3::from(to_na(origin)), to_na(direction));
        let mut filter = QueryFilter::default();
        if let Some(rb) = exclude {
            filter = filter.exclude_rigid_body(rb);
        }

        self.query_pipeline
            .cast_ray_and_get_normal(
                &self.rigid_body_set,
                &self.collider_set,
                &ray,
                max_distance,
                true,
                filter,
            )
            .map(|(collider, hit)| {
                let point = ray.point_at(hit.time_of_impact);
                RayHit {
                    collider,
                    distance: hit.time_of_impact,
                    point: from_na(&point.coords),
                    normal: from_na(&hit.normal),
                }
            })
    }

    /// Sync ECS transforms to physics world (for kinematic bodies)
    fn sync_ecs_to_physics(&mut self, ecs_world: &World) {
        let mut bodies = ecs_world.query::<&EcsRigidBody>().with::<&Transform>();
        for (entity, rigidbody) in bodies.iter() {
            // Only update kinematic bodies
            if rigidbody.body_type != EcsRigidBodyType::Kinematic {
                continue;
            }

            if let Some(handle) = rigidbody.handle {
                if let Some(rb) = self.rigid_body_set.get_mut(handle) {
                    let place = WorldPlace::of(ecs_world, entity);
                    rb.set_next_kinematic_position(Isometry3::from_parts(
                        to_na(place.position()).into(),
                        rotation_to_na(place.rotation()),
                    ));
                }
            }
        }
    }

    /// The transforms of dynamic bodies, and the velocity of all that move. The others are
    /// where their transform says, and not the other way round.
    fn sync_physics_to_ecs(&self, ecs_world: &World, moved: &mut Vec<Entity>) {
        self.place(ecs_world, |handle| self.simulated(handle), moved);
        for (_, (rigidbody, velocity)) in ecs_world
            .query::<(&EcsRigidBody, &mut EcsVelocity)>()
            .iter()
        {
            if rigidbody.body_type == EcsRigidBodyType::Static {
                continue;
            }
            if let Some(rb) = rigidbody.handle.and_then(|h| self.rigid_body_set.get(h)) {
                velocity.linear = from_na(rb.linvel());
                velocity.angular = from_na(rb.angvel());
            }
        }
    }
}

fn has_kinematic_child(world: &World) -> bool {
    let mut bodies = world.query::<&EcsRigidBody>().with::<&Parent>();
    let mut bodies = bodies.iter();
    bodies.any(|(_, body)| body.body_type == EcsRigidBodyType::Kinematic)
}

/// The body whose place belongs to physics.
fn dynamic_handle(body: &EcsRigidBody) -> Option<RigidBodyHandle> {
    let is_dynamic = body.body_type == EcsRigidBodyType::Dynamic;
    body.handle.filter(|_| is_dynamic)
}

/// Gives entities with a parent the transform with which they stand there in the world.
/// Those that had it already are not in `moved`.
fn place_children(world: &World, children: Vec<(Entity, Isometry3<f32>)>, moved: &mut Vec<Entity>) {
    let depth = |entity| {
        let parent = |entity: &Entity| Some(world.get::<&Parent>(*entity).ok()?.0);
        std::iter::successors(parent(&entity), parent).count()
    };
    // One can be above another, and has to be in its place first.
    let mut children: Vec<_> = children
        .into_iter()
        .map(|(entity, pose)| (depth(entity), entity, pose))
        .collect();
    children.sort_by_key(|(depth, ..)| *depth);
    for (_, entity, pose) in children {
        let above = WorldPlace::above(world, entity);
        let position = from_na(&pose.translation.vector);
        let Some((position, rotation)) = above.to_local(position, rotation_from_na(&pose.rotation))
        else {
            continue;
        };
        let Ok(mut transform) = world.get::<&mut Transform>(entity) else {
            continue;
        };
        if (transform.position, transform.rotation) != (position, rotation) {
            (transform.position, transform.rotation) = (position, rotation);
            moved.push(entity);
        }
    }
}

impl Default for PhysicsWorld {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::components::Transform;
    use crate::engine::ecs::hierarchy::set_parent;
    use crate::engine::math::exact_rot;
    use crate::engine::physics::{rebuild_bodies_from_world, BeforeEdit};
    use glam::{Quat, Vec3};
    use hecs::World;

    /// Helper: spawn a physics entity and register it.
    fn spawn_and_register(
        world: &mut World,
        physics: &mut PhysicsWorld,
        pos: Vec3,
        rb: EcsRigidBody,
        col: EcsCollider,
    ) -> Entity {
        let entity = world.spawn((Transform::new(pos), rb, col));
        {
            let mut query = world.query::<(&mut EcsRigidBody, &mut EcsCollider)>();
            let (_, (rigidbody, collider)) = query
                .iter()
                .find(|(e, _)| *e == entity)
                .expect("spawned entity should exist");
            physics.register_entity(&WorldPlace::of(world, entity), rigidbody, collider);
        }
        entity
    }

    fn turned(degrees: f32) -> Quat {
        Quat::from_rotation_z(degrees.to_radians())
    }

    fn spawn_below(
        world: &mut World,
        parent: Entity,
        at: Vec3,
        body: EcsRigidBody,
        collider: EcsCollider,
    ) -> Entity {
        let entity = world.spawn((Transform::new(at), body, collider));
        assert!(set_parent(world, entity, parent));
        entity
    }

    /// Its long side points along Y in the world, and it is at (10, 3, 1).
    #[test]
    fn a_body_with_a_parent_stands_where_it_is_drawn() {
        let mut world = World::new();
        let mut parent = Transform::new(Vec3::new(10.0, 0.0, 1.0));
        parent.rotation = turned(90.0);
        let parent = world.spawn((parent,));
        let bodies = [EcsRigidBody::fixed(), EcsRigidBody::kinematic()];
        for body in bodies {
            let wall = EcsCollider::cuboid(2.0, 0.5, 0.5);
            let at = Vec3::new(3.0, 0.0, 0.0);
            let child = spawn_below(&mut world, parent, at, body, wall);
            let mut physics = PhysicsWorld::new();
            physics.follow(&world);
            // Twice: a kinematic one goes to its place with each step.
            for _ in 0..2 {
                physics.step(physics.fixed_dt(), &world);
                let hit = |x: f32, y: f32| {
                    let from = Vec3::new(x, y, 5.0);
                    Some(physics.raycast(from, Vec3::NEG_Z, 100.0)?.2.z)
                };
                assert!((hit(10.0, 4.8).expect("its end") - 1.5).abs() < 1e-3);
                assert!(hit(10.0, 5.2).is_none());
                assert!(hit(10.8, 3.0).is_none(), "its short side");
            }
            let stays = world.get::<&Transform>(child).unwrap().position;
            assert_eq!(stays, at, "nobody moved it");
            world.despawn(child).unwrap();
        }
    }

    /// How many steps a frame has changes nothing for what hangs on a moving body.
    #[test]
    fn a_kinematic_child_goes_with_its_dynamic_parent() {
        let run = |frames: &[f32]| {
            let mut world = World::new();
            let mut physics = PhysicsWorld::new();
            physics.set_gravity(Vec3::ZERO);
            let mut body = EcsRigidBody::dynamic();
            body.linear_damping = 0.0;
            let parent = world.spawn((Transform::default(), body, EcsCollider::ball(0.1)));
            let (body, shape) = (EcsRigidBody::kinematic(), EcsCollider::ball(0.1));
            let at = Vec3::new(0.0, 3.0, 0.0);
            let child = spawn_below(&mut world, parent, at, body, shape);
            physics.follow(&world);
            let handle = |it| world.get::<&EcsRigidBody>(it).unwrap().handle.unwrap();
            physics.set_linear_velocity(handle(parent), Vec3::X * 6.0);
            for steps in frames {
                physics.step(steps * physics.fixed_dt(), &world);
            }
            [parent, child].map(|it| physics.body_position(handle(it)).unwrap())
        };
        let [parent, child] = run(&[1.0, 1.0, 1.0, 1.0]);
        assert!((parent.x - 0.4).abs() < 1e-3, "{parent}");
        assert!(
            (child - Vec3::new(0.3, 3.0, 0.0)).length() < 1e-3,
            "{child}"
        );
        for frames in [&[2.0, 2.0][..], &[4.0], &[0.5, 1.0, 2.5]] {
            let other = run(frames);
            assert!((other[0] - parent).length() < 1e-4, "{frames:?}");
            assert!((other[1] - child).length() < 1e-4, "{frames:?}: {other:?}");
        }
    }

    /// Rapier has only unit rotations, and the engine draws a longer one bigger.
    #[test]
    fn a_long_rotation_above_makes_no_child_bigger() {
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();
        let mut parent = Transform::default();
        parent.rotation = Quat::from_xyzw(0.0, 0.0, 1.0, 1.0);
        let parent = world.spawn((parent,));
        let (body, shape) = (EcsRigidBody::dynamic(), EcsCollider::ball(0.1));
        let child = spawn_below(&mut world, parent, Vec3::X, body, shape);
        physics.follow(&world);
        let before = WorldPlace::of(&world, child);
        physics.step(0.0, &world);
        let after = WorldPlace::of(&world, child);
        assert!((after.position() - before.position()).length() < 1e-5);
        let own = world.get::<&Transform>(child).unwrap().rotation;
        assert!((own.length() - 1.0).abs() < 1e-5, "{own}");
    }

    /// Below a turned and scaled parent, and one of them below the other.
    #[test]
    fn a_falling_child_is_drawn_where_physics_has_it() {
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();
        let mut top = Transform::new(Vec3::new(5.0, 1.0, 50.0));
        (top.rotation, top.scale) = (turned(30.0), Vec3::splat(2.0));
        let top = world.spawn((top,));
        let ball = || (EcsRigidBody::dynamic(), EcsCollider::ball(0.1));
        let ((body, shape), (inner_body, inner_shape)) = (ball(), ball());
        let outer = spawn_below(&mut world, top, Vec3::X, body, shape);
        let inner = spawn_below(&mut world, outer, Vec3::Y * 3.0, inner_body, inner_shape);
        physics.follow(&world);
        let start = [outer, inner].map(|it| WorldPlace::of(&world, it).position());
        let handle = |entity| world.get::<&EcsRigidBody>(entity).unwrap().handle.unwrap();
        physics.set_linear_velocity(handle(inner), Vec3::new(1.0, 0.0, 0.0));

        for frame in 0..60 {
            let moved = physics.step(1.0 / 60.0, &world);
            assert!(frame == 0 || moved.contains(&outer) && moved.contains(&inner));
            let check = |when: &str| {
                for entity in [outer, inner] {
                    let shown = physics.shown(handle(entity)).expect("a body");
                    let drawn = WorldPlace::of(&world, entity);
                    let apart = drawn.position() - from_na(&shown.translation.vector);
                    assert!(apart.length() < 1e-3, "{frame} {when}: {apart}");
                    let turn = rotation_from_na(&shown.rotation);
                    assert!(drawn.rotation().dot(turn).abs() > 0.9999);
                }
            };
            check("after the step");
            // Something turns the parent and takes it away.
            {
                let mut top = world.get::<&mut Transform>(top).unwrap();
                top.position.y += 0.1;
                top.rotation = turned(30.0 + frame as f32 * 5.0);
            }
            physics.hold_children(&world);
            check("after the parent moved");
        }
        let [outer_now, inner_now] = [outer, inner].map(|it| WorldPlace::of(&world, it).position());
        let fell = start[0].z - outer_now.z;
        assert!((4.0..6.0).contains(&fell), "one second: {fell}");
        assert!(
            (outer_now.y - start[0].y).abs() < 1e-3,
            "the parent moved, not it"
        );
        assert!((inner_now.x - start[1].x - 1.0).abs() < 0.05);
        assert!(physics.hold_children(&world).is_empty(), "they are there");
    }

    /// Somebody edits `entity` while the simulation runs.
    fn edit_body(
        world: &mut World,
        physics: &mut PhysicsWorld,
        entity: Entity,
        edit: impl FnOnce(&mut Transform, &mut EcsRigidBody, &mut EcsCollider),
    ) {
        let before = BeforeEdit::of(world, vec![entity]);
        let mut parts =
            world.query_one::<(&mut Transform, &mut EcsRigidBody, &mut EcsCollider)>(entity);
        let (transform, body, collider) = parts.as_mut().unwrap().get().unwrap();
        edit(transform, body, collider);
        drop(parts);
        before.make_bodies(physics, world);
    }

    fn handle_of(world: &World, entity: Entity) -> RigidBodyHandle {
        world.get::<&EcsRigidBody>(entity).unwrap().handle.unwrap()
    }

    /// An edit of something else than its place does not stop a body: each step of a drag in
    /// a panel is one, and it must go on as one that nobody edits.
    #[test]
    fn a_body_that_is_edited_in_each_frame_falls_as_another() {
        let (mut world, mut physics) = (World::new(), PhysicsWorld::new());
        let [edited, other] = [0.0, 50.0].map(|x| {
            let place = Vec3::new(x, 0.0, 50.0);
            let (body, ball) = (EcsRigidBody::dynamic(), EcsCollider::ball(0.5));
            let entity = spawn_and_register(&mut world, &mut physics, place, body, ball);
            let turning = physics.rigid_body_set.get_mut(handle_of(&world, entity));
            turning
                .unwrap()
                .set_angvel(Vector3::new(1.0, 2.0, 3.0), true);
            entity
        });
        let dt = physics.fixed_dt();
        for frame in 0..60 {
            // Also with a part of a step left over.
            physics.step(if frame % 3 == 0 { dt * 1.4 } else { dt }, &world);
            edit_body(&mut world, &mut physics, edited, |_, _, collider| {
                collider.friction = frame as f32 / 60.0;
            });
        }
        assert_eq!(physics.rigid_body_count(), 2);
        let [a, b] = [edited, other].map(|it| *world.get::<&Transform>(it).unwrap());
        assert!(b.position.z < 47.0);
        assert!((a.position.z - b.position.z).abs() < 1e-3, "{a:?} {b:?}");
        assert!(a.rotation.angle_between(b.rotation) < 1e-2, "{a:?} {b:?}");

        // Its place goes there, and it is as fast as before.
        let speed = physics.linear_velocity(handle_of(&world, edited)).unwrap();
        edit_body(&mut world, &mut physics, edited, |place, body, _| {
            place.position = Vec3::new(3.0, 0.0, 80.0);
            body.gravity_scale = 0.0;
        });
        let now = handle_of(&world, edited);
        assert_eq!(physics.linear_velocity(now), Some(speed));
        // It is drawn there before the next step, too.
        physics.step(0.0, &world);
        let place = world.get::<&Transform>(edited).unwrap().position;
        assert!(
            (place - Vec3::new(3.0, 0.0, 80.0)).length() < 1e-3,
            "{place}"
        );
        physics.step(dt, &world);
        let place = world.get::<&Transform>(edited).unwrap().position;
        assert!(
            (place.x - 3.0).abs() < 1e-3 && (place.z - 80.0).abs() < 0.3,
            "{place}"
        );
        let after = physics.linear_velocity(now).unwrap();
        assert!((after.z - speed.z).abs() < 0.05, "no gravity any more");
    }

    /// Only the picture has a scale.
    #[test]
    fn a_body_that_is_scaled_sleeps_on() {
        let (mut world, mut physics) = (World::new(), PhysicsWorld::new());
        let (body, ball) = (EcsRigidBody::dynamic(), EcsCollider::ball(0.5));
        let ball = spawn_and_register(&mut world, &mut physics, Vec3::ZERO, body, ball);
        let handle = handle_of(&world, ball);
        physics.rigid_body_set.get_mut(handle).unwrap().sleep();
        edit_body(&mut world, &mut physics, ball, |it, _, _| {
            it.scale = Vec3::splat(2.0)
        });
        assert_eq!(handle_of(&world, ball), handle);
        assert!(physics.rigid_body_set[handle].is_sleeping());
    }

    /// Before the next step, and so also while the game is paused.
    #[test]
    fn a_ray_hits_a_body_right_after_an_edit() {
        let (mut world, mut physics) = (World::new(), PhysicsWorld::new());
        let (body, cube) = (EcsRigidBody::fixed(), EcsCollider::cuboid(5.0, 5.0, 0.5));
        let floor = spawn_and_register(&mut world, &mut physics, Vec3::ZERO, body, cube);
        physics.step(physics.fixed_dt(), &world);
        let height = |physics: &PhysicsWorld| {
            let hit = physics.raycast(Vec3::Z * 10.0, -Vec3::Z, 50.0);
            hit.map(|(_, _, at)| at.z)
        };
        assert_eq!(height(&physics), Some(0.5));
        edit_body(&mut world, &mut physics, floor, |_, _, it| {
            it.friction = 0.1
        });
        assert_eq!(height(&physics), Some(0.5));
        edit_body(&mut world, &mut physics, floor, |it, _, _| {
            it.position.z = -3.0
        });
        assert_eq!(height(&physics), Some(-2.5));
    }

    /// Whether each of these is drawn at this y, and a ray finds its body there.
    fn assert_at(world: &World, physics: &PhysicsWorld, places: [(Entity, f32); 4]) {
        for (entity, y) in places {
            let drawn = WorldPlace::of(world, entity).position();
            assert!((drawn.y - y).abs() < 1e-3, "{drawn} is not at {y}");
            let hit = physics.raycast(drawn + Vec3::Z * 5.0, -Vec3::Z, 10.0);
            let body = handle_of(world, entity);
            assert_eq!(hit.map(|(it, _, _)| it), Some(body), "{drawn}");
        }
    }

    /// What is below one that is moved: a static body goes along, but not one below a dynamic
    /// body, which does not go along itself. All of it at once, so also while the game is
    /// paused.
    #[test]
    fn an_edited_parent_takes_its_static_bodies_along() {
        for selects_both in [false, true] {
            let (mut world, mut physics) = (World::new(), PhysicsWorld::new());
            let mut spawn = |body, x: f32| {
                let ball = EcsCollider::ball(0.5);
                spawn_and_register(&mut world, &mut physics, Vec3::X * x, body, ball)
            };
            let parent = spawn(EcsRigidBody::fixed(), 0.0);
            let wall = spawn(EcsRigidBody::fixed(), 5.0);
            let mut floating = EcsRigidBody::dynamic();
            floating.gravity_scale = 0.0;
            let floating = spawn(floating, 20.0);
            let on_it = spawn(EcsRigidBody::fixed(), 5.0);
            set_parent(&mut world, wall, parent);
            set_parent(&mut world, floating, parent);
            set_parent(&mut world, on_it, floating);
            rebuild_bodies_from_world(&mut physics, &mut world);
            physics.step(physics.fixed_dt(), &world);

            let mut edited = vec![parent];
            edited.extend(selects_both.then_some(on_it));
            let before = BeforeEdit::of(&world, edited.clone());
            for &entity in &edited {
                let mut transform = world.get::<&mut Transform>(entity).unwrap();
                transform.position.y = 10.0;
                transform.rotation = Quat::from_rotation_z(1.0);
            }
            before.make_bodies(&mut physics, &mut world);
            let below = if selects_both { 10.0 } else { 0.0 };
            let turned = 10.0 + 5.0 * 1.0_f32.sin();
            let places = [
                (parent, 10.0),
                (wall, turned),
                (floating, 0.0),
                (on_it, below),
            ];
            assert_at(&world, &physics, places);
            // Still paused.
            edit_body(&mut world, &mut physics, on_it, |_, _, it| {
                it.friction = 0.1
            });
            assert_at(&world, &physics, places);
            for _ in 0..3 {
                physics.step(physics.fixed_dt(), &world);
            }
            assert_at(&world, &physics, places);
        }
    }

    /// A dynamic body stays where it is when something above it gets another scale, but what is
    /// below that body does not.
    #[test]
    fn a_scale_goes_through_a_dynamic_body() {
        let (mut world, mut physics) = (World::new(), PhysicsWorld::new());
        let root = world.spawn((Transform::default(),));
        let mut spawn = |body, x: f32, z: f32| {
            let plate = EcsCollider::cuboid(0.4, 0.4, 0.4);
            let place = Vec3::new(x, 0.0, z);
            spawn_and_register(&mut world, &mut physics, place, body, plate)
        };
        let mut floating = EcsRigidBody::dynamic();
        floating.gravity_scale = 0.0;
        let floating = spawn(floating, 0.0, 0.0);
        let wall = spawn(EcsRigidBody::fixed(), 5.0, 0.0);
        let lift = spawn(EcsRigidBody::kinematic(), 0.0, 3.0);
        let rider = spawn(EcsRigidBody::dynamic(), 0.0, 3.8);
        set_parent(&mut world, floating, root);
        set_parent(&mut world, wall, floating);
        set_parent(&mut world, lift, floating);
        rebuild_bodies_from_world(&mut physics, &mut world);
        for _ in 0..30 {
            physics.step(physics.fixed_dt(), &world);
        }
        // Above the 0.4 of the lift, and below the rider.
        let lift_at = |physics: &PhysicsWorld| {
            let hit = physics.raycast(Vec3::new(5.0, 0.0, 3.0), -Vec3::X, 4.9);
            hit.map(|(it, _, _)| it)
        };
        assert_eq!(lift_at(&physics), Some(handle_of(&world, lift)));

        let before = BeforeEdit::of(&world, vec![root]);
        world.get::<&mut Transform>(root).unwrap().scale = Vec3::new(2.0, 1.0, 1.1);
        before.make_bodies(&mut physics, &mut world);
        let mut highest = 0.0f32;
        for steps in 0..60 {
            for (entity, x, z) in [(floating, 0.0, 0.0), (wall, 10.0, 0.0), (lift, 0.0, 3.3)] {
                let place = Vec3::new(x, 0.0, z);
                let drawn = WorldPlace::of(&world, entity).position();
                let body = physics.body_position(handle_of(&world, entity)).unwrap();
                assert!((drawn - place).length() < 1e-3, "{steps}: {drawn} {place}");
                assert!((body - place).length() < 1e-3, "{steps}: {body} {place}");
            }
            physics.step(physics.fixed_dt(), &world);
            highest = highest.max(world.get::<&Transform>(rider).unwrap().position.z);
        }
        // 4.1 is on the lift. Thrown at 18 m/s it comes to 20.
        assert!((4.05..5.5).contains(&highest), "{highest}");
    }

    /// A lift below something that is moved is there at once, and does not hit what stands on
    /// it. What says that it is dynamic but has no collider is held by nobody.
    #[test]
    fn a_lift_below_an_edited_parent_is_there_at_once() {
        let (mut world, mut physics) = (World::new(), PhysicsWorld::new());
        let parent = world.spawn((Transform::default(),));
        let between = world.spawn((Transform::default(), EcsRigidBody::dynamic()));
        let plate = || EcsCollider::cuboid(2.0, 2.0, 0.5);
        let lift = EcsRigidBody::kinematic();
        let lift = spawn_and_register(&mut world, &mut physics, Vec3::ZERO, lift, plate());
        let wall = EcsRigidBody::fixed();
        let wall = spawn_and_register(&mut world, &mut physics, Vec3::X * 50.0, wall, plate());
        set_parent(&mut world, lift, parent);
        set_parent(&mut world, between, parent);
        set_parent(&mut world, wall, between);
        let (body, ball) = (EcsRigidBody::dynamic(), EcsCollider::ball(0.5));
        let rider = spawn_and_register(&mut world, &mut physics, Vec3::Z, body, ball);
        for _ in 0..30 {
            physics.step(physics.fixed_dt(), &world);
        }

        let before = BeforeEdit::of(&world, vec![parent]);
        world.get::<&mut Transform>(parent).unwrap().position.z = 0.3;
        before.make_bodies(&mut physics, &mut world);
        for x in [1.5, 50.0] {
            let hit = physics.raycast(Vec3::new(x, 0.0, 10.0), -Vec3::Z, 50.0);
            let height = hit.map(|(_, _, at)| at.z);
            assert!(height.is_some_and(|z| (z - 0.8).abs() < 1e-3), "{height:?}");
        }
        let mut highest = 0.0f32;
        for _ in 0..60 {
            physics.step(physics.fixed_dt(), &world);
            highest = highest.max(world.get::<&Transform>(rider).unwrap().position.z);
        }
        // 1.3 is on the lift. Thrown at 18 m/s it comes to 17.
        assert!((1.25..2.5).contains(&highest), "{highest}");
    }

    /// Else the body stays as it was when somebody edits such a field.
    #[test]
    fn every_field_of_a_body_is_in_its_recipe() {
        fn others<T: schema::Schema + Default>() -> Vec<(String, T)> {
            let mut dice = schema::sample::Dice::new(3);
            let new = T::default().to_value();
            let fields = T::describe().fields().iter().filter(|it| !it.transient);
            let other = |field: &schema::Field| {
                let mut values = (0..100).map(|_| dice.value(&field.kind));
                let is_other = |value: &schema::Value| Some(value) != new.field(&field.key);
                let mut other = new.clone();
                let path = [schema::Step::Field(field.key.clone())];
                assert!(other.put(&path, values.find(is_other)));
                let other = T::from_value(&other, &mut Default::default());
                (field.key.to_string(), other.expect("it can have this"))
            };
            fields.map(other).collect()
        }

        let (body, collider) = Default::default();
        let place = WorldPlace::default();
        let recipe = Recipe::of(&place, &body, &collider);
        for (field, other) in others::<EcsRigidBody>() {
            let is_same = Recipe::of(&place, &other, &collider) == recipe;
            // No body has it yet (CRU-234).
            assert_eq!(is_same, field == "mass", "{field}");
        }
        for (field, other) in others::<EcsCollider>() {
            let is_same = Recipe::of(&place, &body, &other) == recipe;
            assert!(!is_same, "{field}");
        }
    }

    #[test]
    fn register_dynamic_body() {
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();

        let entity = spawn_and_register(
            &mut world,
            &mut physics,
            Vec3::new(0.0, 0.0, 5.0),
            EcsRigidBody::dynamic(),
            EcsCollider::cuboid(0.5, 0.5, 0.5),
        );

        assert_eq!(physics.rigid_body_set.len(), 1);
        assert_eq!(physics.collider_set.len(), 1);

        let rb = world.get::<&EcsRigidBody>(entity).expect("rb should exist");
        assert!(
            rb.handle.is_some(),
            "handle should be assigned after registration"
        );
    }

    #[test]
    fn velocity_and_rotation_roundtrip_in_zup() {
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();
        let entity = spawn_and_register(
            &mut world,
            &mut physics,
            Vec3::Z,
            EcsRigidBody::dynamic(),
            EcsCollider::capsule(0.5, 0.4),
        );
        let handle = world.get::<&EcsRigidBody>(entity).unwrap().handle.unwrap();

        physics.set_linear_velocity(handle, Vec3::new(1.0, 2.0, 3.0));
        let v = physics.linear_velocity(handle).expect("live handle");
        assert!((v - Vec3::new(1.0, 2.0, 3.0)).length() < 1e-5, "{v:?}");

        let yaw = Quat::from_axis_angle(Vec3::Z, 0.7);
        physics.set_rotation(handle, &yaw);
        let rb = &physics.rigid_body_set[handle];
        let back = rotation_from_na(rb.rotation());
        let fwd = exact_rot::rotate(back, Vec3::X);
        assert!((fwd.y.atan2(fwd.x) - 0.7).abs() < 1e-5);
    }

    #[test]
    fn the_integration_horizon_counts_the_steps_a_frame_releases() {
        let world = World::new();
        let mut physics = PhysicsWorld::new();
        let dt = physics.fixed_dt();
        // Empty accumulator: a 60 Hz frame is one step, a 30 Hz frame two,
        // and a frame shorter than a step still divides by one step.
        assert!((physics.integration_horizon(dt) - dt).abs() < 1e-6);
        assert!((physics.integration_horizon(2.0 * dt) - 2.0 * dt).abs() < 1e-6);
        assert!((physics.integration_horizon(0.25 * dt) - dt).abs() < 1e-6);
        // Half a step left over from the last frame tips a 60 Hz frame to
        // two steps.
        physics.step(0.5 * dt, &world);
        assert!((physics.integration_horizon(0.6 * dt) - dt).abs() < 1e-6);
        assert!((physics.integration_horizon(1.6 * dt) - 2.0 * dt).abs() < 1e-6);
    }

    #[test]
    fn zero_friction_colliders_win_the_friction_combination() {
        use rapier3d::prelude::CoefficientCombineRule;
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();
        let slick = spawn_and_register(
            &mut world,
            &mut physics,
            Vec3::Z,
            EcsRigidBody::dynamic(),
            EcsCollider::capsule(0.5, 0.4).with_friction(0.0),
        );
        let rough = spawn_and_register(
            &mut world,
            &mut physics,
            Vec3::new(3.0, 0.0, 1.0),
            EcsRigidBody::dynamic(),
            EcsCollider::cuboid(0.5, 0.5, 0.5).with_friction(0.8),
        );
        let rule_of = |e: Entity| {
            let h = world.get::<&EcsCollider>(e).unwrap().handle.unwrap();
            physics.collider_set[h].friction_combine_rule()
        };
        assert_eq!(rule_of(slick), CoefficientCombineRule::Min);
        assert_eq!(rule_of(rough), CoefficientCombineRule::Average);

        // Runtime friction changes reach every collider of the body.
        let body = world.get::<&EcsRigidBody>(slick).unwrap().handle.unwrap();
        let col = world.get::<&EcsCollider>(slick).unwrap().handle.unwrap();
        physics.set_friction(body, 1.0);
        assert_eq!(physics.collider_set[col].friction(), 1.0);
        physics.set_friction(body, 0.0);
        assert_eq!(physics.collider_set[col].friction(), 0.0);
    }

    #[test]
    fn lock_rotation_locks_the_named_axes() {
        for lock in [
            [true, false, false],
            [false, true, false],
            [false, false, true],
        ] {
            let mut world = World::new();
            let mut physics = PhysicsWorld::new();
            let mut rb = EcsRigidBody::dynamic();
            rb.lock_rotation = lock;
            let entity = spawn_and_register(
                &mut world,
                &mut physics,
                Vec3::Z,
                rb,
                EcsCollider::cuboid(0.5, 0.5, 0.5),
            );
            let handle = world.get::<&EcsRigidBody>(entity).unwrap().handle.unwrap();
            assert_eq!(physics.rigid_body_set[handle].is_rotation_locked(), lock);
        }
    }

    /// Distance from the origin to a body's surface along `axis`.
    fn extent_along(physics: &PhysicsWorld, axis: Vec3) -> f32 {
        let (_, distance, _) = physics
            .raycast(axis * 10.0, -axis, 20.0)
            .expect("the ray should hit the body");
        10.0 - distance
    }

    #[test]
    fn collider_sizes_are_along_the_axes_they_name() {
        for (collider, expected) in [
            (EcsCollider::cuboid(0.5, 1.0, 2.0), Vec3::new(0.5, 1.0, 2.0)),
            // A capsule stands: its length is along Z.
            (EcsCollider::capsule(1.0, 0.5), Vec3::new(0.5, 0.5, 1.5)),
        ] {
            let mut world = World::new();
            let mut physics = PhysicsWorld::new();
            let body = EcsRigidBody::fixed();
            spawn_and_register(&mut world, &mut physics, Vec3::ZERO, body, collider);
            physics.step(1.0 / 60.0, &world); // fills the query pipeline
            let found = Vec3::new(
                extent_along(&physics, Vec3::X),
                extent_along(&physics, Vec3::Y),
                extent_along(&physics, Vec3::Z),
            );
            assert!((found - expected).length() < 1e-4, "{found:?}");
        }
    }

    /// CRU-96: `Velocity.angular` pointed against the turn it described.
    #[test]
    fn angular_velocity_matches_how_the_rotation_changes() {
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();
        let mut rb = EcsRigidBody::dynamic();
        rb.angular_damping = 0.0;
        let entity = spawn_and_register(
            &mut world,
            &mut physics,
            Vec3::Z,
            rb,
            EcsCollider::ball(0.5),
        );
        world.insert_one(entity, EcsVelocity::default()).unwrap();
        let handle = world.get::<&EcsRigidBody>(entity).unwrap().handle.unwrap();
        let spin = Vec3::new(0.3, 0.5, 0.9);
        physics.rigid_body_set[handle].set_angvel(to_na(spin), true);

        let dt = physics.fixed_dt();
        physics.step(dt, &world);
        let before = rotation_from_na(physics.rigid_body_set[handle].rotation());
        physics.step(dt, &world);
        let after = rotation_from_na(physics.rigid_body_set[handle].rotation());

        let turned = exact_rot::quat_mul(after, before.inverse()).to_scaled_axis() / dt;
        let reported = world.get::<&EcsVelocity>(entity).unwrap().angular;
        assert!((reported - spin).length() < 1e-3, "{reported:?}");
        assert!((turned - reported).length() < 1e-2, "{turned:?}");
    }

    #[test]
    fn other_gravity_moves_a_body_that_sleeps() {
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();
        let (body, ball) = (EcsRigidBody::dynamic(), EcsCollider::ball(0.5));
        let entity = spawn_and_register(&mut world, &mut physics, Vec3::Z, body, ball);
        let handle = world.get::<&EcsRigidBody>(entity).unwrap().handle.unwrap();
        physics.rigid_body_set[handle].sleep();
        physics.set_gravity(physics.gravity());
        assert!(physics.rigid_body_set[handle].is_sleeping());
        physics.set_gravity(Vec3::Z);
        physics.step(physics.fixed_dt(), &world);
        assert!(physics.rigid_body_set[handle].linvel().z > 0.0);
    }

    #[test]
    fn register_static_body() {
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();

        spawn_and_register(
            &mut world,
            &mut physics,
            Vec3::ZERO,
            EcsRigidBody::fixed(),
            EcsCollider::cuboid(10.0, 10.0, 0.1),
        );

        assert_eq!(physics.rigid_body_set.len(), 1);
        assert_eq!(physics.collider_set.len(), 1);
    }

    #[test]
    fn register_kinematic_body() {
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();

        spawn_and_register(
            &mut world,
            &mut physics,
            Vec3::new(1.0, 2.0, 3.0),
            EcsRigidBody::kinematic(),
            EcsCollider::ball(1.0),
        );

        assert_eq!(physics.rigid_body_set.len(), 1);
        assert_eq!(physics.collider_set.len(), 1);
    }

    #[test]
    fn skip_already_registered() {
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();

        let entity = spawn_and_register(
            &mut world,
            &mut physics,
            Vec3::ZERO,
            EcsRigidBody::dynamic(),
            EcsCollider::cuboid(1.0, 1.0, 1.0),
        );

        // Try to register again
        {
            let mut query = world.query::<(&mut EcsRigidBody, &mut EcsCollider)>();
            let (_, (rigidbody, collider)) = query
                .iter()
                .find(|(e, _)| *e == entity)
                .expect("entity should exist");
            physics.register_entity(&WorldPlace::of(&world, entity), rigidbody, collider);
        }

        // Should still have only one body
        assert_eq!(physics.rigid_body_set.len(), 1);
    }

    #[test]
    fn dynamic_body_falls_under_gravity() {
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();

        let entity = spawn_and_register(
            &mut world,
            &mut physics,
            Vec3::new(0.0, 0.0, 10.0),
            EcsRigidBody::dynamic(),
            EcsCollider::ball(0.5),
        );

        // Step physics for several frames
        for _ in 0..10 {
            physics.step(1.0 / 60.0, &world);
        }

        let transform = world
            .get::<&Transform>(entity)
            .expect("transform should exist");
        assert!(
            transform.position.z < 10.0,
            "dynamic body should have fallen: z = {}",
            transform.position.z
        );
    }

    #[test]
    fn static_body_does_not_move() {
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();

        let entity = spawn_and_register(
            &mut world,
            &mut physics,
            Vec3::ZERO,
            EcsRigidBody::fixed(),
            EcsCollider::cuboid(10.0, 10.0, 0.1),
        );

        for _ in 0..10 {
            physics.step(1.0 / 60.0, &world);
        }

        let transform = world
            .get::<&Transform>(entity)
            .expect("transform should exist");
        assert!(
            (transform.position.z).abs() < 0.001,
            "static body should not move: z = {}",
            transform.position.z
        );
    }

    /// F3: the presentation pose is `lerp(prev, curr, alpha)` — prev being
    /// the pose before the body's latest fixed step.
    #[test]
    fn presentation_interpolates_between_the_last_two_fixed_steps() {
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();
        let mut rb = EcsRigidBody::dynamic();
        rb.gravity_scale = 0.0;
        rb.linear_damping = 0.0;
        let entity = spawn_and_register(
            &mut world,
            &mut physics,
            Vec3::Z,
            rb,
            EcsCollider::ball(0.1),
        );
        let handle = world.get::<&EcsRigidBody>(entity).unwrap().handle.unwrap();
        physics.set_linear_velocity(handle, Vec3::new(6.0, 0.0, 0.0));
        // Exactly one fixed step: prev = spawn pose, curr = 0.1 m along +X.
        physics.step(1.0 / 60.0, &world);
        let curr = physics.body_position(handle).unwrap();
        assert!((curr.x - 0.1).abs() < 1e-4, "one step at 6 m/s: {curr:?}");
        let pos = |world: &World| world.get::<&Transform>(entity).unwrap().position;

        physics.accumulator = 0.0;
        physics.present(&world, &mut Vec::new());
        assert!(
            (pos(&world).x - 0.0).abs() < 1e-4,
            "alpha 0 = previous pose: {:?}",
            pos(&world)
        );
        physics.accumulator = 0.5 * physics.fixed_dt;
        physics.present(&world, &mut Vec::new());
        assert!(
            (pos(&world).x - 0.05).abs() < 1e-4,
            "alpha 0.5 = half-way: {:?}",
            pos(&world)
        );
        let mut moved = Vec::new();
        physics.accumulator = physics.fixed_dt;
        physics.present(&world, &mut moved);
        assert!(
            (pos(&world).x - 0.1).abs() < 1e-4,
            "alpha 1 = current pose: {:?}",
            pos(&world)
        );
        assert_eq!(moved, [entity], "presentation names what it moved");
        physics.accumulator = 0.0;

        // A frame that steps twice and leaves half a step in the accumulator
        // presents half-way between step 2 and step 3.
        physics.step(2.5 / 60.0, &world);
        let curr = physics.body_position(handle).unwrap();
        assert!((curr.x - 0.3).abs() < 1e-4, "three steps: {curr:?}");
        assert!(
            (pos(&world).x - 0.25).abs() < 1e-4,
            "presented at alpha 0.5: {:?}",
            pos(&world)
        );
    }

    /// F3: a fully rotation-locked body shows Rapier's rotation as-is (the
    /// controller writes its yaw every frame); an unlocked one is slerped.
    #[test]
    fn rotation_locked_bodies_keep_their_rotation_unlocked_ones_interpolate() {
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();
        let mut locked = EcsRigidBody::dynamic();
        locked.lock_rotation = [true; 3];
        let locked_e = spawn_and_register(
            &mut world,
            &mut physics,
            Vec3::Z,
            locked,
            EcsCollider::capsule(0.5, 0.4),
        );
        let free_e = spawn_and_register(
            &mut world,
            &mut physics,
            Vec3::new(3.0, 0.0, 1.0),
            EcsRigidBody::dynamic(),
            EcsCollider::ball(0.4),
        );
        let yaw = Quat::from_axis_angle(Vec3::Z, 0.8);
        for e in [locked_e, free_e] {
            let handle = world.get::<&EcsRigidBody>(e).unwrap().handle.unwrap();
            physics.set_rotation(handle, &yaw); // prev = identity, curr = yaw
        }
        physics.accumulator = 0.5 * physics.fixed_dt;
        physics.present(&world, &mut Vec::new());
        let yaw_of = |e: Entity| {
            let q = world.get::<&Transform>(e).unwrap().rotation;
            let fwd = exact_rot::rotate(q, Vec3::X);
            fwd.y.atan2(fwd.x)
        };
        assert!(
            (yaw_of(locked_e) - 0.8).abs() < 1e-4,
            "locked: {}",
            yaw_of(locked_e)
        );
        assert!(
            (yaw_of(free_e) - 0.4).abs() < 1e-4,
            "free, half-way: {}",
            yaw_of(free_e)
        );
    }

    #[test]
    fn set_timestep_drives_the_integrator_too() {
        let mut physics = PhysicsWorld::new();
        physics.set_timestep(1.0 / 120.0);
        assert!((physics.fixed_dt() - 1.0 / 120.0).abs() < 1e-9);
        assert!((physics.integration_parameters.dt - 1.0 / 120.0).abs() < 1e-9);
    }

    #[test]
    fn collider_ball_shape() {
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();

        spawn_and_register(
            &mut world,
            &mut physics,
            Vec3::ZERO,
            EcsRigidBody::dynamic(),
            EcsCollider::ball(2.5),
        );

        assert_eq!(physics.collider_set.len(), 1);
        // Verify the collider was created (we can't easily inspect shape type
        // without Rapier internals, but creation success is the key test)
    }

    #[test]
    fn collider_capsule_shape() {
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();

        spawn_and_register(
            &mut world,
            &mut physics,
            Vec3::ZERO,
            EcsRigidBody::dynamic(),
            EcsCollider::capsule(1.0, 0.5),
        );

        assert_eq!(physics.collider_set.len(), 1);
    }

    #[test]
    fn gravity_direction_is_correct() {
        let physics = PhysicsWorld::new();
        assert_eq!(physics.gravity(), Vec3::new(0.0, 0.0, -9.81));
    }

    #[test]
    fn multiple_bodies_registered() {
        let mut world = World::new();
        let mut physics = PhysicsWorld::new();

        for i in 0..5 {
            spawn_and_register(
                &mut world,
                &mut physics,
                Vec3::new(i as f32 * 2.0, 0.0, 5.0),
                EcsRigidBody::dynamic(),
                EcsCollider::cuboid(0.5, 0.5, 0.5),
            );
        }

        assert_eq!(physics.rigid_body_set.len(), 5);
        assert_eq!(physics.collider_set.len(), 5);
    }
}
