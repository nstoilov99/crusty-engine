//! Deferred structural operations for the ECS world.
//!
//! A system queues what adds or removes entities and components. The schedule
//! applies it when the system is done, so the next one sees the result.

use hecs::Entity;

use super::resources::Resources;

/// A deferred command to be applied to the hecs world.
///
/// Named `EcsCommand` to avoid collision with the editor's undo/redo `Command`.
pub enum EcsCommand {
    /// Spawn an entity using a closure that calls world.spawn(...).
    Spawn(Box<dyn FnOnce(&mut hecs::World) -> Entity + Send + Sync>),

    /// Despawn an entity and all its children (via hierarchy::despawn_recursive).
    Despawn(Entity),

    /// Insert a component on an existing entity.
    InsertComponent {
        entity: Entity,
        insert_fn: Box<dyn FnOnce(&mut hecs::World) + Send + Sync>,
    },

    /// Remove a component from an entity.
    RemoveComponent {
        entity: Entity,
        remove_fn: Box<dyn FnOnce(&mut hecs::World) + Send + Sync>,
    },

    /// Mark whoever moved for transform propagation: `CommandBuffer::moved`,
    /// from where the last such command ended up to here.
    MarkMoved { until: usize },

    /// Execute an arbitrary closure against the world and the resources.
    Custom(Box<dyn FnOnce(&mut hecs::World, &mut Resources) + Send + Sync>),
}

/// Buffer for deferred ECS commands.
///
/// Lives in `GameWorld`; a system gets it as an argument, see
/// [`System::run`](super::schedule::System::run).
// The order matters: with `moved` first, a loop that marks needs one register
// for the buffer and for the list. Without, a small one took 10% longer.
#[repr(C)]
pub struct CommandBuffer {
    /// The bits of whoever moved. Apart from the other commands, because there
    /// is one per moved entity and frame: 8 bytes each instead of 32.
    moved: Vec<u64>,
    commands: Vec<EcsCommand>,
    /// How many of `moved` have a command that marks them. The rest come after
    /// every command.
    placed: usize,
    /// How many commands are `MarkMoved`.
    marks: usize,
}

impl CommandBuffer {
    pub fn new() -> Self {
        Self {
            commands: Vec::new(),
            moved: Vec::new(),
            placed: 0,
            marks: 0,
        }
    }

    /// Whoever moved before this call is marked before `command` runs.
    fn queue(&mut self, command: EcsCommand) {
        let until = self.moved.len();
        if self.placed != until {
            self.placed = until;
            self.marks += 1;
            self.commands.push(EcsCommand::MarkMoved { until });
        }
        self.commands.push(command);
    }

    /// Queue spawning an entity from a component bundle closure.
    pub fn spawn<F>(&mut self, spawn_fn: F)
    where
        F: FnOnce(&mut hecs::World) -> Entity + Send + Sync + 'static,
    {
        self.queue(EcsCommand::Spawn(Box::new(spawn_fn)));
    }

    /// Queue despawning an entity (and its children via despawn_recursive).
    pub fn despawn(&mut self, entity: Entity) {
        self.queue(EcsCommand::Despawn(entity));
    }

    /// Queue inserting a component on an entity.
    pub fn insert<T: Send + Sync + 'static>(&mut self, entity: Entity, component: T) {
        self.queue(EcsCommand::InsertComponent {
            entity,
            insert_fn: Box::new(move |world: &mut hecs::World| {
                let _ = world.insert_one(entity, component);
            }),
        });
    }

    /// Queue removing a component from an entity.
    pub fn remove<T: Send + Sync + 'static>(&mut self, entity: Entity) {
        self.queue(EcsCommand::RemoveComponent {
            entity,
            remove_fn: Box::new(move |world: &mut hecs::World| {
                let _ = world.remove_one::<T>(entity);
            }),
        });
    }

    /// Queue marking an entity whose `Transform` changed. Dropped when the
    /// entity is gone by then.
    #[inline]
    pub fn mark_transform_dirty(&mut self, entity: Entity) {
        // Not `push`, which was slower here (rustc 1.100.1). Run the
        // `claw_bench` example before changing this.
        self.moved.extend(Some(entity.to_bits().get()));
    }

    /// [`Self::mark_transform_dirty`] for each, given as [`Entity::to_bits`].
    /// Bits that are no entity are dropped. Faster if the iterator knows its
    /// length, as one over a slice does.
    #[cfg(any(test, feature = "claw"))]
    pub(crate) fn mark_transforms_dirty_bits(&mut self, entities: impl Iterator<Item = u64>) {
        self.moved.extend(entities);
    }

    /// Queue a custom operation.
    pub fn custom<F>(&mut self, op: F)
    where
        F: FnOnce(&mut hecs::World, &mut Resources) + Send + Sync + 'static,
    {
        self.queue(EcsCommand::Custom(Box::new(op)));
    }

    /// Apply all buffered commands in the order of the calls, then clear the
    /// buffer.
    pub fn apply(&mut self, world: &mut hecs::World, resources: &mut Resources) {
        // Taken out, so that a command that panics leaves no marks behind.
        let mut moved = std::mem::take(&mut self.moved);
        (self.placed, self.marks) = (0, 0);
        let mut marked = 0;
        for command in self.commands.drain(..) {
            match command {
                EcsCommand::Spawn(spawn_fn) => {
                    spawn_fn(world);
                }
                EcsCommand::Despawn(entity) => {
                    super::hierarchy::despawn_recursive(world, entity);
                }
                EcsCommand::InsertComponent { insert_fn, .. } => {
                    insert_fn(world);
                }
                EcsCommand::RemoveComponent { remove_fn, .. } => {
                    remove_fn(world);
                }
                EcsCommand::MarkMoved { until } => {
                    mark(world, &moved[marked..until]);
                    marked = until;
                }
                EcsCommand::Custom(op) => {
                    op(world, resources);
                }
            }
        }
        mark(world, &moved[marked..]);
        // Its memory serves the next frame.
        moved.clear();
        self.moved = moved;
    }

    /// Number of pending commands.
    pub fn len(&self) -> usize {
        self.commands.len() - self.marks + self.moved.len()
    }

    /// Whether the buffer is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Clear without applying.
    pub fn clear(&mut self) {
        self.commands.clear();
        self.moved.clear();
        (self.placed, self.marks) = (0, 0);
    }
}

fn mark(world: &mut hecs::World, moved: &[u64]) {
    for entity in moved.iter().filter_map(|bits| Entity::from_bits(*bits)) {
        super::hierarchy::mark_transform_dirty(world, entity);
    }
}

impl Default for CommandBuffer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hecs::World;

    #[test]
    fn spawn_via_command_buffer() {
        let mut world = World::new();
        let mut buf = CommandBuffer::new();

        buf.spawn(|w: &mut World| w.spawn((42_i32,)));
        assert_eq!(buf.len(), 1);

        buf.apply(&mut world, &mut Resources::new());
        assert_eq!(world.len(), 1);
        assert!(buf.is_empty());
    }

    #[test]
    fn despawn_via_command_buffer() {
        let mut world = World::new();
        let entity = world.spawn((100_i32,));
        assert_eq!(world.len(), 1);

        let mut buf = CommandBuffer::new();
        buf.despawn(entity);
        buf.apply(&mut world, &mut Resources::new());

        assert_eq!(world.len(), 0);
    }

    #[test]
    fn insert_component_via_command_buffer() {
        let mut world = World::new();
        let entity = world.spawn((42_i32,));

        let mut buf = CommandBuffer::new();
        buf.insert(entity, 2.72_f32);
        buf.apply(&mut world, &mut Resources::new());

        let val = world
            .get::<&f32>(entity)
            .expect("f32 component should exist");
        assert!((*val - 2.72).abs() < f32::EPSILON);
    }

    #[test]
    fn remove_component_via_command_buffer() {
        let mut world = World::new();
        let entity = world.spawn((42_i32, 2.72_f32));

        let mut buf = CommandBuffer::new();
        buf.remove::<f32>(entity);
        buf.apply(&mut world, &mut Resources::new());

        assert!(world.get::<&f32>(entity).is_err());
        assert!(world.get::<&i32>(entity).is_ok());
    }

    #[test]
    fn custom_command() {
        let mut world = World::new();
        let entity = world.spawn((0_i32,));

        let mut buf = CommandBuffer::new();
        buf.custom(move |w: &mut World, _: &mut Resources| {
            if let Ok(mut val) = w.get::<&mut i32>(entity) {
                *val = 999;
            }
        });
        buf.apply(&mut world, &mut Resources::new());

        let val = world.get::<&i32>(entity).expect("i32 should exist");
        assert_eq!(*val, 999);
    }

    #[test]
    fn commands_applied_in_order() {
        let mut world = World::new();
        let entity = world.spawn((0_i32,));

        let mut buf = CommandBuffer::new();
        // First set to 10
        buf.custom(move |w: &mut World, _: &mut Resources| {
            if let Ok(mut val) = w.get::<&mut i32>(entity) {
                *val = 10;
            }
        });
        // Then multiply by 2
        buf.custom(move |w: &mut World, _: &mut Resources| {
            if let Ok(mut val) = w.get::<&mut i32>(entity) {
                *val *= 2;
            }
        });
        buf.apply(&mut world, &mut Resources::new());

        let val = world.get::<&i32>(entity).expect("i32 should exist");
        assert_eq!(*val, 20);
    }

    #[test]
    fn marks_keep_their_place_between_other_commands() {
        use crate::engine::ecs::components::TransformDirty;
        let mut world = World::new();
        let [a, b, c] = [1, 2, 3].map(|n: i32| world.spawn((n,)));
        // Says who is marked at this point.
        let look = |buf: &mut CommandBuffer| {
            buf.custom(move |w: &mut World, r: &mut Resources| {
                let is = |e| w.satisfies::<&TransformDirty>(e).unwrap_or(false);
                let seen = [is(a), is(b), is(c)];
                r.get_mut::<Vec<[bool; 3]>>().expect("a list").push(seen);
            });
        };
        let mut resources = Resources::new();
        resources.insert(Vec::<[bool; 3]>::new());

        let mut buf = CommandBuffer::new();
        look(&mut buf);
        buf.mark_transform_dirty(a);
        // The second is no entity.
        buf.mark_transforms_dirty_bits([b.to_bits().get(), 0].into_iter());
        look(&mut buf);
        look(&mut buf);
        buf.remove::<TransformDirty>(a);
        buf.despawn(b);
        buf.mark_transform_dirty(b);
        buf.mark_transform_dirty(c);
        assert_eq!(buf.len(), 10);
        buf.apply(&mut world, &mut resources);
        assert!(buf.is_empty());

        let seen = resources.get::<Vec<[bool; 3]>>().expect("a list");
        let ab = [true, true, false];
        assert_eq!(seen[..], [[false; 3], ab, ab]);
        let dirty = |w: &World, e| w.satisfies::<&TransformDirty>(e).unwrap_or(false);
        assert_eq!([a, b, c].map(|e| dirty(&world, e)), [false, false, true]);

        // Nothing is left over for the next round.
        buf.mark_transform_dirty(a);
        buf.clear();
        look(&mut buf);
        assert_eq!(buf.len(), 1);
        buf.apply(&mut world, &mut resources);
        assert!(!dirty(&world, a));
    }

    #[test]
    fn a_command_that_panics_leaves_nothing_behind() {
        use crate::engine::ecs::components::TransformDirty;
        use std::panic::{catch_unwind, AssertUnwindSafe};
        let mut world = World::new();
        let [a, b] = [1, 2].map(|n: i32| world.spawn((n,)));
        let mut resources = Resources::new();
        let mut buf = CommandBuffer::new();
        buf.mark_transform_dirty(a);
        buf.custom(|_: &mut World, _: &mut Resources| panic!("on purpose"));
        buf.mark_transform_dirty(b);
        let run = catch_unwind(AssertUnwindSafe(|| buf.apply(&mut world, &mut resources)));
        assert!(run.is_err());
        assert!(buf.is_empty());
        buf.apply(&mut world, &mut resources);
        let dirty = [a, b].map(|e| world.satisfies::<&TransformDirty>(e).unwrap_or(false));
        assert_eq!(dirty, [true, false]);
    }

    #[test]
    fn empty_buffer_apply_is_noop() {
        let mut world = World::new();
        let _entity = world.spawn((42_i32,));

        let mut buf = CommandBuffer::new();
        assert!(buf.is_empty());
        buf.apply(&mut world, &mut Resources::new());

        assert_eq!(world.len(), 1);
    }

    #[test]
    fn clear_discards_commands() {
        let mut buf = CommandBuffer::new();
        buf.spawn(|w: &mut World| w.spawn((1_i32,)));
        buf.spawn(|w: &mut World| w.spawn((2_i32,)));
        assert_eq!(buf.len(), 2);

        buf.clear();
        assert!(buf.is_empty());

        let mut world = World::new();
        buf.apply(&mut world, &mut Resources::new());
        assert_eq!(world.len(), 0);
    }
}
