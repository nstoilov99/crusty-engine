//! Parent-child hierarchy components for scene graph
//!
//! These components enable transform inheritance and tree-structured scenes.

use glam::{Mat3, Mat4, Quat, Vec3};
use hecs::{Entity, World};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use super::components::{EditorVisibility, EntityGuid, TransformDirty};
use super::Transform;
use crate::engine::math::exact_rot;

/// Parent component - references the parent entity
#[derive(Debug, Clone, Copy)]
pub struct Parent(pub Entity);

impl Parent {
    pub fn new(entity: Entity) -> Self {
        Self(entity)
    }

    pub fn entity(&self) -> Entity {
        self.0
    }
}

/// The parent that an entity names and that is not in the scene. It is written
/// back with it, and is gone when the entity gets another place.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MissingParent {
    pub name: String,
    pub guid: Option<String>,
    /// The instance of a prefab that lost it. The entity is below that one meanwhile, and
    /// otherwise it is a root.
    pub instance: Option<String>,
}

/// Children component - list of child entities
#[derive(Debug, Clone, Default)]
pub struct Children(pub Vec<Entity>);

impl Children {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn with_children(children: Vec<Entity>) -> Self {
        Self(children)
    }

    pub fn add(&mut self, child: Entity) {
        if !self.0.contains(&child) {
            self.0.push(child);
        }
    }

    pub fn remove(&mut self, child: Entity) {
        self.0.retain(|&e| e != child);
    }

    pub fn iter(&self) -> impl Iterator<Item = &Entity> {
        self.0.iter()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Insert a child at a specific index
    pub fn insert_at(&mut self, child: Entity, index: usize) {
        if !self.0.contains(&child) {
            let clamped = index.min(self.0.len());
            self.0.insert(clamped, child);
        }
    }

    /// Move existing child to new index
    pub fn move_to_index(&mut self, child: Entity, new_index: usize) -> bool {
        if let Some(current) = self.0.iter().position(|&e| e == child) {
            self.0.remove(current);
            let clamped = new_index.min(self.0.len());
            self.0.insert(clamped, child);
            true
        } else {
            false
        }
    }

    /// Get index of a child
    pub fn index_of(&self, child: Entity) -> Option<usize> {
        self.0.iter().position(|&e| e == child)
    }
}

/// Marker component for root entities (no parent)
/// Optional - entities without Parent component are implicitly roots
#[derive(Debug, Clone, Copy, Default)]
pub struct Root;

/// Walk the parent chain to resolve effective editor visibility. Returns
/// `true` unless `entity` or any ancestor carries `EditorVisibility { visible:
/// false }`. Visibility-component absence is treated as "visible" so the
/// flag is opt-in.
pub fn is_editor_visible(world: &World, entity: Entity) -> bool {
    let mut current = entity;
    loop {
        if let Ok(v) = world.get::<&EditorVisibility>(current) {
            if !v.visible {
                return false;
            }
        }
        match world.get::<&Parent>(current) {
            Ok(p) => current = p.0,
            Err(_) => return true,
        }
    }
}

pub fn id_of(world: &World, entity: Entity) -> Option<Uuid> {
    world.get::<&EntityGuid>(entity).ok().map(|id| id.0)
}

pub fn parent_of(world: &World, entity: Entity) -> Option<Entity> {
    world.get::<&Parent>(entity).ok().map(|parent| parent.0)
}

pub fn children_of(world: &World, entity: Entity) -> Vec<Entity> {
    let children = world.get::<&Children>(entity);
    children.map(|it| it.0.clone()).unwrap_or_default()
}

/// Check if `ancestor` is an ancestor of `descendant` in the hierarchy.
/// Used to prevent creating cycles when reparenting.
pub fn is_ancestor_of(world: &World, ancestor: Entity, descendant: Entity) -> bool {
    let mut current = descendant;
    while let Ok(parent) = world.get::<&Parent>(current) {
        if parent.0 == ancestor {
            return true;
        }
        current = parent.0;
    }
    false
}

/// Check if reparenting would create a cycle
/// Returns true if the operation is valid (no cycle would be created)
pub fn can_set_parent(world: &World, child: Entity, new_parent: Entity) -> bool {
    // Cannot parent to self
    if child == new_parent {
        return false;
    }
    // Cannot parent to a descendant (would create cycle)
    if is_ancestor_of(world, child, new_parent) {
        return false;
    }
    true
}

/// Set parent-child relationship
/// Returns false if operation would create a cycle (and does nothing in that case)
pub fn set_parent(world: &mut World, child: Entity, parent: Entity) -> bool {
    // Prevent cycles
    if !can_set_parent(world, child, parent) {
        return false;
    }
    let _ = world.remove_one::<MissingParent>(child);
    // Remove from old parent if exists
    if let Ok(old_parent) = world.get::<&Parent>(child) {
        let old_parent_entity = old_parent.0;
        drop(old_parent); // Release borrow before mutable borrow
        if let Ok(mut old_children) = world.get::<&mut Children>(old_parent_entity) {
            old_children.remove(child);
        }
    }

    // Add Parent component to child
    if world.get::<&Parent>(child).is_ok() {
        // Update existing Parent
        if let Ok(mut p) = world.get::<&mut Parent>(child) {
            p.0 = parent;
        }
    } else {
        // Insert new Parent
        let _ = world.insert_one(child, Parent(parent));
    }

    // Add child to parent's Children list
    // Check if Children component exists first
    let has_children = world.get::<&Children>(parent).is_ok();
    if has_children {
        if let Ok(mut children) = world.get::<&mut Children>(parent) {
            children.add(child);
        }
    } else {
        // Create Children component if it doesn't exist
        let mut children = Children::new();
        children.add(child);
        let _ = world.insert_one(parent, children);
    }
    // It has not moved, but its place in the world is another.
    mark_transform_dirty(world, child);
    true
}

/// Remove parent (make entity a root)
pub fn remove_parent(world: &mut World, entity: Entity) {
    let _ = world.remove_one::<MissingParent>(entity);
    if leave_parent(world, entity) {
        mark_transform_dirty(world, entity);
    }
}

/// False for a root.
fn leave_parent(world: &mut World, entity: Entity) -> bool {
    if let Ok(parent) = world.get::<&Parent>(entity) {
        let parent_entity = parent.0;
        drop(parent); // Release borrow before mutable borrow
                      // Remove from parent's children list
        if let Ok(mut children) = world.get::<&mut Children>(parent_entity) {
            children.remove(entity);
        }
    }
    world.remove_one::<Parent>(entity).is_ok()
}

/// Marks what is in the world and in no scene: the cells that are streamed in, and the light
/// and the sky that the editor puts around a prefab. It is in no list, no file and no copy,
/// and nobody can edit it.
pub struct NotInScene;

/// Get all root entities (entities without Parent component).
///
/// Not those that are [`NotInScene`]: the hierarchy, saves and play-mode snapshots are
/// all driven by this list.
pub fn get_root_entities(world: &World) -> Vec<Entity> {
    let mut roots = (world.query::<()>())
        .without::<&NotInScene>()
        .without::<&Parent>();
    roots.iter().map(|(entity, ())| entity).collect()
}

/// The roots in `order`, and after them the ones it does not know: those have an
/// order of their own, so that two saves of a scene are the same.
pub fn roots_in_order(world: &World, order: &[Entity]) -> Vec<Entity> {
    let mut unknown: HashSet<Entity> = get_root_entities(world).into_iter().collect();
    let mut roots: Vec<Entity> = order.to_vec();
    roots.retain(|root| unknown.remove(root));
    let known = roots.len();
    roots.extend(unknown);
    roots[known..].sort_by_key(|root| root.to_bits());
    roots
}

/// Whether `order` has every root and nothing else. Cheaper than
/// [`roots_in_order`]: the editor asks in each frame.
pub fn has_all_roots(world: &World, order: &[Entity]) -> bool {
    let mut roots = (world.query::<()>())
        .without::<&NotInScene>()
        .without::<&Parent>();
    let view = roots.view();
    order.iter().all(|&root| view.get(root).is_some()) && {
        drop(view);
        roots.iter().len() == order.len()
    }
}

/// Recursively despawn entity and all children
pub fn despawn_recursive(world: &mut World, entity: Entity) {
    // Collect children first to avoid borrow issues
    let children: Vec<Entity> = world
        .get::<&Children>(entity)
        .map(|c| c.0.clone())
        .unwrap_or_default();

    // Recursively despawn children
    for child in children {
        despawn_recursive(world, child);
    }

    // Remove from parent's children list
    leave_parent(world, entity);

    // Despawn the entity
    let _ = world.despawn(entity);
}

/// Calculate world transform for an entity (recursive up the hierarchy).
///
/// This correctly handles non-uniform scaling combined with rotation in hierarchies.
pub fn get_world_transform(world: &World, entity: Entity) -> Mat4 {
    let local_transform = world
        .get::<&Transform>(entity)
        .map(|t| t.local_matrix())
        .unwrap_or(Mat4::IDENTITY);

    // Check for parent
    if let Ok(parent) = world.get::<&Parent>(entity) {
        let parent_world = get_world_transform(world, parent.0);
        parent_world * local_transform
    } else {
        local_transform
    }
}

/// Where an entity stands in the world and how it is turned, for what has no scale: a body.
/// For a root these are the numbers of its [`Transform`], bit by bit. The rotation of a
/// child is of unit length, whatever those above it have.
#[derive(Debug, Clone, Copy)]
pub struct WorldPlace {
    position: Vec3,
    rotation: Quat,
    matrix: Mat4,
    /// Minus one for each axis in which it is a mirror image.
    mirror: Vec3,
}

/// The origin of the world.
impl Default for WorldPlace {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            matrix: Mat4::IDENTITY,
            mirror: Vec3::ONE,
        }
    }
}

impl WorldPlace {
    pub fn position(&self) -> Vec3 {
        self.position
    }

    pub fn rotation(&self) -> Quat {
        self.rotation
    }

    /// It reads the `Transform` of the entity and of all that are above it.
    pub fn of(world: &World, entity: Entity) -> Self {
        let own = world.get::<&Transform>(entity).map(|it| *it);
        let own = own.unwrap_or_default();
        match world.get::<&Parent>(entity).map(|parent| parent.0) {
            Ok(parent) => Self::of(world, parent).below(&own),
            Err(_) => Self {
                position: own.position,
                rotation: own.rotation,
                matrix: own.local_matrix(),
                mirror: own.scale.map(sign),
            },
        }
    }

    /// That of the parent, or of the world for a root.
    pub fn above(world: &World, entity: Entity) -> Self {
        let parent = world.get::<&Parent>(entity).map(|parent| parent.0);
        parent.map_or_else(|_| Self::default(), |parent| Self::of(world, parent))
    }

    /// Whether something that stands there has another size than its own.
    pub fn is_scaled(&self) -> bool {
        let axes = [self.matrix.x_axis, self.matrix.y_axis, self.matrix.z_axis];
        axes.iter().any(|axis| (axis.length() - 1.0).abs() > 1e-3)
    }

    fn below(&self, own: &Transform) -> Self {
        let matrix = self.matrix * own.local_matrix();
        Self {
            position: matrix.w_axis.truncate(),
            rotation: exact_rot::unit(exact_rot::quat_mul(
                self.rotation,
                self.mirrored(own.rotation),
            )),
            matrix,
            mirror: self.mirror * own.scale.map(sign),
        }
    }

    /// The position and the rotation that a child must have to stand there in the world.
    /// `None` if none is right: a scale of zero has everything in one plane.
    pub fn to_local(&self, position: Vec3, rotation: Quat) -> Option<(Vec3, Quat)> {
        let axes = Mat3::from_mat4(self.matrix);
        let room = axes.x_axis.length() * axes.y_axis.length() * axes.z_axis.length();
        // Below a turned one it is only about zero.
        if axes.determinant().abs() <= room * 1e-6 {
            return None;
        }
        let position = self.matrix.inverse().transform_point3(position);
        let rotation = exact_rot::unit(exact_rot::quat_mul(self.rotation.conjugate(), rotation));
        let is_there = position.is_finite() && rotation.is_finite();
        is_there.then(|| (position, self.mirrored(rotation)))
    }

    /// A turn as it looks in the mirror. Twice is the same turn again.
    fn mirrored(&self, turn: Quat) -> Quat {
        let mirror = self.mirror;
        let axis = Vec3::new(turn.x, turn.y, turn.z) * mirror * mirror.element_product();
        Quat::from_xyzw(axis.x, axis.y, axis.z, turn.w)
    }
}

fn sign(scale: f32) -> f32 {
    if scale < 0.0 {
        -1.0
    } else {
        1.0
    }
}

/// Authoritative, single-pass transform cache.
///
/// Call [`TransformCache::propagate`] once per frame (PostUpdate) to walk the
/// hierarchy top-down and compute every entity's world-space matrix.  All
/// downstream consumers (mesh submission, camera sync, editor gizmos) then
/// read from the cache with zero recursion.
pub struct TransformCache {
    world_cache: HashMap<Entity, Mat4>,
    /// When true, the next propagation must be a full rebuild
    /// (set on spawn, despawn, reparent, scene load, play-mode transitions).
    needs_full: bool,
}

impl TransformCache {
    pub fn new() -> Self {
        Self {
            world_cache: HashMap::new(),
            needs_full: true, // first propagation must be full
        }
    }

    /// Request a full hierarchy rebuild on the next propagation.
    ///
    /// Call this after structural changes: spawn, despawn, reparent,
    /// scene load, or play-mode enter/exit.
    pub fn request_full_propagation(&mut self) {
        self.needs_full = true;
    }

    /// Single-pass top-down propagation of every entity's world matrix.
    ///
    /// Automatically chooses between full and incremental propagation:
    /// - Full rebuild after structural changes (spawn, despawn, reparent, scene load).
    /// - Incremental re-propagation when only transform values have changed.
    /// - No-op when nothing is dirty and no full rebuild is required.
    pub fn propagate(&mut self, world: &mut World) {
        clear_dirty(world, self.propagate_marked(world));
    }

    /// [`propagate`](Self::propagate) without clearing the markers: returns
    /// the entities whose `TransformDirty` it has dealt with.
    fn propagate_marked(&mut self, world: &World) -> Vec<Entity> {
        crate::profile_scope!("transform_propagation");

        // Detect structural changes (spawn/despawn/reparent) that happened
        // outside of GameWorld tracking by comparing entity counts.
        let world_entity_count = world.len() as usize;
        if !self.needs_full && world_entity_count != self.world_cache.len() {
            self.needs_full = true;
        }

        let dirty = dirty_entities(world);
        if self.needs_full {
            self.propagate_full_inner(world);
            self.needs_full = false;
        } else {
            self.propagate_incremental(world, &dirty);
        }
        dirty
    }

    /// Full rebuild — clears caches and walks the entire hierarchy.
    ///
    /// Used on first frame and after structural changes.  Kept as a
    /// public method so callers that *know* they need a full rebuild
    /// (e.g. scene load) can invoke it directly.
    pub fn propagate_full(&mut self, world: &mut World) {
        crate::profile_scope!("transform_propagation_full");
        self.propagate_full_inner(world);
        self.needs_full = false;
        clear_dirty(world, dirty_entities(world));
    }

    fn propagate_full_inner(&mut self, world: &World) {
        self.world_cache.clear();

        // Seed with all root entities (no Parent component).
        let mut queue: Vec<(Entity, Mat4)> = Vec::new();

        // Collect entities with parents for the root-detection pass.
        let entities_with_parents: HashSet<Entity> =
            world.query::<&Parent>().iter().map(|(e, _)| e).collect();

        for (entity, _) in world.query::<()>().iter() {
            if !entities_with_parents.contains(&entity) {
                let local = world
                    .get::<&Transform>(entity)
                    .map(|t| t.local_matrix())
                    .unwrap_or(Mat4::IDENTITY);
                self.world_cache.insert(entity, local);
                queue.push((entity, local));
            }
        }

        // BFS: propagate down through Children.
        let mut head = 0;
        while head < queue.len() {
            let (parent_entity, parent_world) = queue[head];
            head += 1;

            let children: Vec<Entity> = world
                .get::<&Children>(parent_entity)
                .map(|c| c.0.clone())
                .unwrap_or_default();

            for child in children {
                let local = world
                    .get::<&Transform>(child)
                    .map(|t| t.local_matrix())
                    .unwrap_or(Mat4::IDENTITY);
                let child_world = parent_world * local;
                self.world_cache.insert(child, child_world);
                queue.push((child, child_world));
            }
        }
    }

    /// Incremental propagation — only re-computes subtrees rooted at dirty entities.
    ///
    /// 1. Find "dirty roots" — dirty entities whose ancestors are all clean.
    /// 2. BFS-repropagate from each dirty root downward.
    fn propagate_incremental(&mut self, world: &World, dirty_entities: &[Entity]) {
        if dirty_entities.is_empty() {
            return; // nothing changed — skip entirely
        }

        let dirty_set: HashSet<Entity> = dirty_entities.iter().copied().collect();

        // Find dirty roots: dirty entities with no dirty ancestor.
        let mut dirty_roots: Vec<Entity> = Vec::new();
        for &entity in dirty_entities {
            let mut is_root = true;
            let mut current = entity;
            while let Ok(parent) = world.get::<&Parent>(current) {
                let parent_entity = parent.0;
                drop(parent);
                if dirty_set.contains(&parent_entity) {
                    is_root = false;
                    break;
                }
                current = parent_entity;
            }
            if is_root {
                dirty_roots.push(entity);
            }
        }

        // BFS from each dirty root, re-computing world matrices for the subtree.
        for &root in &dirty_roots {
            // Compute parent_world for this root from its (clean) parent's cached matrix.
            let parent_world = if let Ok(parent) = world.get::<&Parent>(root) {
                let parent_entity = parent.0;
                drop(parent);
                self.world_cache
                    .get(&parent_entity)
                    .copied()
                    .unwrap_or(Mat4::IDENTITY)
            } else {
                Mat4::IDENTITY
            };

            let local = world
                .get::<&Transform>(root)
                .map(|t| t.local_matrix())
                .unwrap_or(Mat4::IDENTITY);
            let root_world = parent_world * local;
            self.world_cache.insert(root, root_world);

            // BFS children
            let mut queue: Vec<(Entity, Mat4)> = vec![(root, root_world)];
            let mut head = 0;
            while head < queue.len() {
                let (parent_entity, pw) = queue[head];
                head += 1;

                let children: Vec<Entity> = world
                    .get::<&Children>(parent_entity)
                    .map(|c| c.0.clone())
                    .unwrap_or_default();

                for child in children {
                    let child_local = world
                        .get::<&Transform>(child)
                        .map(|t| t.local_matrix())
                        .unwrap_or(Mat4::IDENTITY);
                    let child_world = pw * child_local;
                    self.world_cache.insert(child, child_world);
                    queue.push((child, child_world));
                }
            }
        }
    }

    /// Get cached world transform.
    ///
    /// Returns identity if the entity was not seen during [`propagate`].
    pub fn get_world(&self, entity: Entity) -> Mat4 {
        self.world_cache
            .get(&entity)
            .copied()
            .unwrap_or(Mat4::IDENTITY)
    }
}

impl Default for TransformCache {
    fn default() -> Self {
        Self::new()
    }
}

fn dirty_entities(world: &World) -> Vec<Entity> {
    let mut query = world.query::<&TransformDirty>();
    query.iter().map(|(entity, _)| entity).collect()
}

fn clear_dirty(world: &mut World, entities: Vec<Entity>) {
    for entity in entities {
        let _ = world.remove_one::<TransformDirty>(entity);
    }
}

/// Resource flag set by `GameWorld` when structural hierarchy changes occur
/// (spawn, despawn, reparent). The `TransformPropagationSystem` reads and
/// clears this flag to trigger a full cache rebuild.
#[derive(Debug, Clone, Default)]
pub struct HierarchyChanged(pub bool);

/// Scheduled system that runs transform propagation from Resources.
///
/// Reads `HierarchyChanged` and clears it, then propagates via `TransformCache`.
pub struct TransformPropagationSystem;

impl TransformPropagationSystem {
    pub fn stage() -> super::schedule::Stage {
        super::schedule::Stage::PostUpdate
    }

    pub fn descriptor() -> super::access::SystemDescriptor {
        super::access::SystemDescriptor::new(super::system_names::TRANSFORM_PROPAGATION)
            .structural()
            .writes_resource::<TransformCache>()
            .writes_resource::<HierarchyChanged>()
            .reads::<Transform>()
            .reads::<Parent>()
            .reads::<Children>()
            .writes::<TransformDirty>()
    }
}

impl super::schedule::System for TransformPropagationSystem {
    fn run(
        &mut self,
        world: &World,
        resources: &mut super::resources::Resources,
        commands: &mut super::commands::CommandBuffer,
    ) {
        // Check if structural hierarchy changes occurred since last frame.
        let hierarchy_changed = resources
            .get_mut::<HierarchyChanged>()
            .map(|h| {
                let val = h.0;
                h.0 = false;
                val
            })
            .unwrap_or(false);

        if let Some(cache) = resources.get_mut::<TransformCache>() {
            if hierarchy_changed {
                cache.request_full_propagation();
            }
            let dirty = cache.propagate_marked(world);
            if !dirty.is_empty() {
                commands.custom(move |world, _| clear_dirty(world, dirty));
            }
        }
    }

    fn name(&self) -> &str {
        "TransformPropagationSystem"
    }
}

/// Convenience: mark a single entity as dirty so incremental propagation
/// picks it up next frame. Silently ignores dead entities.
pub fn mark_transform_dirty(world: &mut World, entity: Entity) {
    // Not redundant: for an entity that was reserved with a reused id and is not
    // in the world yet, `satisfies` answers with an error like for a dead one,
    // and its mark would be lost.
    if world.contains(entity) && !world.satisfies::<&TransformDirty>(entity).unwrap_or(false) {
        let _ = world.insert_one(entity, TransformDirty);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::components::Transform;
    use glam::{Mat4, Vec3, Vec4};

    /// Spawn a root entity with a transform at the given position.
    fn spawn_root(world: &mut World, x: f32, y: f32, z: f32) -> Entity {
        let t = Transform {
            position: Vec3::new(x, y, z),
            ..Default::default()
        };
        world.spawn((t,))
    }

    /// Spawn a child entity parented to `parent` with a local offset.
    fn spawn_child(world: &mut World, parent: Entity, x: f32, y: f32, z: f32) -> Entity {
        let t = Transform {
            position: Vec3::new(x, y, z),
            ..Default::default()
        };
        let child = world.spawn((t,));
        set_parent(world, child, parent);
        child
    }

    /// Also under parents that are turned, scaled and mirrored.
    #[test]
    fn an_entity_stands_where_its_matrix_has_it() {
        let turn = |x, y, z| Quat::from_xyzw(x, y, z, 0.8).normalize();
        let place = |x: f32, rotation, scale| Transform {
            position: Vec3::new(x, 2.0, -3.0),
            rotation,
            scale,
        };
        let sizes = [
            Vec3::ONE,
            Vec3::splat(2.0),
            Vec3::new(-1.0, 1.0, 1.0),
            Vec3::new(1.5, -1.5, -1.5),
            Vec3::splat(-0.5),
        ];
        // The length of a rotation says nothing about how a body is turned.
        let long = |turn: Quat, length: f32| turn * length;
        for (above, middle) in sizes.iter().flat_map(|a| sizes.iter().map(move |b| (a, b))) {
            let mut world = World::new();
            let chain = [
                place(1.0, turn(0.1, 0.5, 0.2), *above),
                place(4.0, long(turn(0.3, -0.2, 0.6), 1.3), *middle),
                place(0.5, turn(-0.4, 0.1, 0.3), Vec3::ONE),
            ];
            let [top, mid, low] = chain.map(|it| world.spawn((it,)));
            set_parent(&mut world, mid, top);
            set_parent(&mut world, low, mid);

            let root = WorldPlace::of(&world, top);
            assert_eq!(root.position, chain[0].position);
            assert_eq!(root.rotation, chain[0].rotation);

            let stands = WorldPlace::of(&world, low);
            let matrix = get_world_transform(&world, low);
            assert_eq!(stands.position, matrix.w_axis.truncate());
            for (axis, drawn) in [
                (Vec3::X, matrix.x_axis),
                (Vec3::Y, matrix.y_axis),
                (Vec3::Z, matrix.z_axis),
            ] {
                let is = exact_rot::rotate(stands.rotation, axis);
                let drawn = drawn.truncate().normalize();
                // A mirror image of a body is the same body.
                assert!(
                    is.dot(drawn).abs() > 0.9999,
                    "{above} {middle}: {is} {drawn}"
                );
            }

            let above = WorldPlace::above(&world, low);
            let (position, rotation) = above
                .to_local(stands.position, stands.rotation)
                .expect("there is a way back");
            assert!((position - chain[2].position).length() < 1e-4);
            assert!(rotation.dot(chain[2].rotation).abs() > 0.9999);
        }
    }

    /// Different in each direction, with a turn in between: then no rotation has all axes
    /// where they are drawn, but a point still has one place.
    #[test]
    fn a_point_below_a_sheared_parent_has_a_way_back() {
        let turn = Quat::from_rotation_z(30f32.to_radians());
        let chain = |scale| {
            let mut world = World::new();
            let mut top = Transform::new(Vec3::new(3.0, 1.0, 2.0));
            (top.rotation, top.scale) = (turn, scale);
            let mut mid = Transform::new(Vec3::X);
            mid.rotation = turn;
            let [top, mid, low] = [top, mid, Transform::new(Vec3::Y)].map(|it| world.spawn((it,)));
            set_parent(&mut world, mid, top);
            set_parent(&mut world, low, mid);
            (WorldPlace::above(&world, low), WorldPlace::of(&world, low))
        };
        let (above, place) = chain(Vec3::new(2.0, 1.0, -3.0));
        let back = above.to_local(place.position, place.rotation);
        let (position, rotation) = back.expect("there is a way back");
        assert!((position - Vec3::Y).length() < 1e-5, "{position}");
        assert!(rotation.dot(Quat::IDENTITY).abs() > 0.9999);

        let (flat, _) = chain(Vec3::new(1.0, 0.0, 1.0));
        assert!(flat.to_local(Vec3::Y, Quat::IDENTITY).is_none());
    }

    #[test]
    fn a_rotation_that_is_none_turns_nothing() {
        let mut world = World::new();
        let mut top = Transform::new(Vec3::X);
        top.rotation = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
        let top = world.spawn((top,));
        let below = world.spawn((Transform::new(Vec3::Y),));
        set_parent(&mut world, below, top);
        assert_eq!(WorldPlace::of(&world, below).rotation, Quat::IDENTITY);
    }

    // ── Full propagation ───────────────────────────────────────────

    #[test]
    fn full_propagation_computes_world_matrices() {
        let mut world = World::new();
        let root = spawn_root(&mut world, 10.0, 0.0, 0.0);
        let child = spawn_child(&mut world, root, 0.0, 5.0, 0.0);

        let mut cache = TransformCache::new();
        cache.propagate(&mut world);

        let root_world = cache.get_world(root);
        let child_world = cache.get_world(child);

        // Root should be translated by (10, 0, 0)
        let root_pos = (root_world * Vec4::W).truncate();
        assert!((root_pos.x - 10.0).abs() < 1e-5);
        assert!(root_pos.y.abs() < 1e-5);

        // Child should be at (10, 5, 0) in world space
        let child_pos = (child_world * Vec4::W).truncate();
        assert!((child_pos.x - 10.0).abs() < 1e-5);
        assert!((child_pos.y - 5.0).abs() < 1e-5);
    }

    // ── Dirty leaf updates subtree ─────────────────────────────────

    #[test]
    fn dirty_leaf_updates_subtree() {
        let mut world = World::new();
        let root = spawn_root(&mut world, 0.0, 0.0, 0.0);
        let child = spawn_child(&mut world, root, 0.0, 0.0, 0.0);
        let grandchild = spawn_child(&mut world, child, 0.0, 0.0, 5.0);

        let mut cache = TransformCache::new();
        // Initial full propagation.
        cache.propagate(&mut world);

        // Verify grandchild is at (0, 0, 5).
        let gc_world = cache.get_world(grandchild);
        let gc_pos = (gc_world * Vec4::W).truncate();
        assert!((gc_pos.z - 5.0).abs() < 1e-5);

        // Move the child entity — mark it dirty.
        {
            let mut t = world.get::<&mut Transform>(child).unwrap();
            t.position = Vec3::new(0.0, 10.0, 0.0);
        }
        mark_transform_dirty(&mut world, child);

        // Incremental propagation.
        cache.propagate(&mut world);

        // Grandchild should now be at (0, 10, 5).
        let gc_world = cache.get_world(grandchild);
        let gc_pos = (gc_world * Vec4::W).truncate();
        assert!((gc_pos.y - 10.0).abs() < 1e-5);
        assert!((gc_pos.z - 5.0).abs() < 1e-5);

        // Child should be at (0, 10, 0).
        let child_world = cache.get_world(child);
        let child_pos = (child_world * Vec4::W).truncate();
        assert!((child_pos.y - 10.0).abs() < 1e-5);
    }

    // ── Clean scene is a no-op ─────────────────────────────────────

    #[test]
    fn clean_scene_skips_propagation() {
        let mut world = World::new();
        let root = spawn_root(&mut world, 1.0, 2.0, 3.0);

        let mut cache = TransformCache::new();
        cache.propagate(&mut world);

        // Capture the cached matrix.
        let before = cache.get_world(root);

        // Propagate again without marking anything dirty — should be a no-op.
        cache.propagate(&mut world);

        let after = cache.get_world(root);
        assert_eq!(before, after);
    }

    // ── Full fallback after spawn ──────────────────────────────────

    #[test]
    fn full_fallback_after_spawn() {
        let mut world = World::new();
        let root = spawn_root(&mut world, 0.0, 0.0, 0.0);

        let mut cache = TransformCache::new();
        cache.propagate(&mut world);

        // Spawn a new entity — entity count changes → triggers full rebuild.
        let new_entity = spawn_root(&mut world, 42.0, 0.0, 0.0);

        cache.propagate(&mut world);

        // New entity should be in the cache.
        let new_world = cache.get_world(new_entity);
        let new_pos = (new_world * Vec4::W).truncate();
        assert!((new_pos.x - 42.0).abs() < 1e-5);

        // Old entity should still be correct.
        let root_world = cache.get_world(root);
        let root_pos = (root_world * Vec4::W).truncate();
        assert!(root_pos.x.abs() < 1e-5);
    }

    // ── Full fallback after despawn ────────────────────────────────

    #[test]
    fn full_fallback_after_despawn() {
        let mut world = World::new();
        let a = spawn_root(&mut world, 1.0, 0.0, 0.0);
        let b = spawn_root(&mut world, 2.0, 0.0, 0.0);

        let mut cache = TransformCache::new();
        cache.propagate(&mut world);

        // Despawn one entity — entity count changes → triggers full rebuild.
        let _ = world.despawn(b);

        cache.propagate(&mut world);

        // Remaining entity should still be correct.
        let a_world = cache.get_world(a);
        let a_pos = (a_world * Vec4::W).truncate();
        assert!((a_pos.x - 1.0).abs() < 1e-5);

        // Despawned entity should return identity.
        let b_world = cache.get_world(b);
        assert_eq!(b_world, Mat4::IDENTITY);
    }

    // ── request_full_propagation forces full rebuild ───────────────

    #[test]
    fn request_full_forces_rebuild() {
        let mut world = World::new();
        let root = spawn_root(&mut world, 0.0, 0.0, 0.0);
        let child = spawn_child(&mut world, root, 5.0, 0.0, 0.0);

        let mut cache = TransformCache::new();
        cache.propagate(&mut world);

        // Mutate transform without marking dirty.
        {
            let mut t = world.get::<&mut Transform>(child).unwrap();
            t.position = Vec3::new(99.0, 0.0, 0.0);
        }

        // Incremental propagation would miss this (no dirty flag).
        cache.propagate(&mut world);
        let child_world = cache.get_world(child);
        let child_pos = (child_world * Vec4::W).truncate();
        // Still at the old position because no dirty flag was set.
        assert!((child_pos.x - 5.0).abs() < 1e-5);

        // But request_full_propagation forces a full rebuild.
        cache.request_full_propagation();
        cache.propagate(&mut world);
        let child_world = cache.get_world(child);
        let child_pos = (child_world * Vec4::W).truncate();
        assert!((child_pos.x - 99.0).abs() < 1e-5);
    }

    // ── Dirty flags are cleared after propagation ──────────────────

    #[test]
    fn dirty_flags_cleared_after_propagation() {
        let mut world = World::new();
        let root = spawn_root(&mut world, 0.0, 0.0, 0.0);

        let mut cache = TransformCache::new();
        cache.propagate(&mut world);

        mark_transform_dirty(&mut world, root);
        assert!(world.get::<&TransformDirty>(root).is_ok());

        cache.propagate(&mut world);

        // Dirty flag should be removed.
        assert!(world.get::<&TransformDirty>(root).is_err());
    }
}
