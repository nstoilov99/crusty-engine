//! Shared vertex and index buffers: which part of which one a mesh has.
//!
//! A pool hands out ranges of a few large blocks, so that one draw can reach
//! many meshes. Everything that may still read a range holds the
//! `Arc<MeshGeometry>` it is in; the last one to let go gives it back. There is
//! no time-out and no frame counting, so a dropped packet needs no special case.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// How many elements a block has room for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockSize {
    pub vertices: u32,
    pub indices: u32,
}

/// Where the pool gets the memory of a block: buffers on the GPU, or nothing
/// at all in a test.
pub trait BlockSource: Send + Sync + 'static {
    type Block: Clone + Send + Sync;
    type Error;
    fn create(&self, size: BlockSize) -> Result<Self::Block, Self::Error>;
}

/// The free parts of one buffer, by offset. Neighbours are always joined.
#[derive(Clone, Debug)]
pub(crate) struct FreeList {
    size: u32,
    free: BTreeMap<u32, u32>,
}

impl FreeList {
    pub(crate) fn new(size: u32) -> Self {
        Self {
            size,
            free: BTreeMap::from([(0, size)]),
        }
    }

    /// The first gap that is large enough, so that a block fills from its
    /// start and its end stays free for something large.
    pub(crate) fn find(&self, count: u32) -> Option<u32> {
        let (&offset, _) = self.free.iter().find(|(_, &free)| free >= count)?;
        Some(offset)
    }

    pub(crate) fn take(&mut self, offset: u32, count: u32) {
        let free = self.free.remove(&offset).expect("the start of a gap");
        if free > count {
            self.free.insert(offset + count, free - count);
        }
    }

    pub(crate) fn give_back(&mut self, mut offset: u32, mut count: u32) {
        if let Some((&before, &free)) = self.free.range(..offset).next_back() {
            debug_assert!(before + free <= offset, "given back twice");
            if before + free == offset {
                self.free.remove(&before);
                offset = before;
                count += free;
            }
        }
        if let Some(free) = self.free.remove(&(offset + count)) {
            count += free;
        }
        self.free.insert(offset, count);
    }

    pub(crate) fn is_unused(&self) -> bool {
        self.free.get(&0) == Some(&self.size)
    }
}

struct Entry<B> {
    block: B,
    vertices: FreeList,
    indices: FreeList,
}

/// Blocks of a fixed size, made when they are needed.
pub struct GeometryPool<S: BlockSource> {
    source: S,
    /// Of a normal block.
    block_size: BlockSize,
    /// By number. A number is not used again while the pool lives.
    blocks: Mutex<(u32, BTreeMap<u32, Entry<S::Block>>)>,
}

/// A mesh's part of a block. Dropping it gives the part back, so only this
/// module and its neighbours may read where it is, and none may change it.
pub struct PoolRange<S: BlockSource> {
    pool: Arc<GeometryPool<S>>,
    pub(super) block: S::Block,
    pub(super) block_number: u32,
    pub(super) first_vertex: u32,
    pub(super) vertex_count: u32,
    pub(super) first_index: u32,
    /// All that are its own: more than the mesh draws at once, if it has coarse levels.
    pub(super) allocated_indices: u32,
}

impl<S: BlockSource> GeometryPool<S> {
    pub fn new(source: S, block_size: BlockSize) -> Arc<Self> {
        Arc::new(Self {
            source,
            block_size,
            blocks: Mutex::new((0, BTreeMap::new())),
        })
    }

    /// Room for a mesh with triangles, in the oldest block that has it. A mesh
    /// larger than a block gets one of its own, of its own size.
    pub fn allocate(
        self: &Arc<Self>,
        vertex_count: u32,
        index_count: u32,
    ) -> Result<PoolRange<S>, S::Error> {
        let mut guard = self.lock();
        let (next, blocks) = &mut *guard;
        let found = blocks.iter().find_map(|(&number, entry)| {
            Some((
                number,
                entry.vertices.find(vertex_count)?,
                entry.indices.find(index_count)?,
            ))
        });
        let (block_number, first_vertex, first_index) = match found {
            Some(found) => found,
            None => {
                let normal = self.block_size;
                let fits = vertex_count <= normal.vertices && index_count <= normal.indices;
                let size = if fits {
                    normal
                } else {
                    BlockSize {
                        vertices: vertex_count,
                        indices: index_count,
                    }
                };
                let entry = Entry {
                    block: self.source.create(size)?,
                    vertices: FreeList::new(size.vertices),
                    indices: FreeList::new(size.indices),
                };
                let number = *next;
                *next += 1;
                blocks.insert(number, entry);
                (number, 0, 0)
            }
        };
        let entry = blocks.get_mut(&block_number).expect("found above");
        entry.vertices.take(first_vertex, vertex_count);
        entry.indices.take(first_index, index_count);
        Ok(PoolRange {
            pool: self.clone(),
            block: entry.block.clone(),
            block_number,
            first_vertex,
            vertex_count,
            first_index,
            allocated_indices: index_count,
        })
    }

    pub fn block_count(&self) -> usize {
        self.lock().1.len()
    }

    fn lock(&self) -> MutexGuard<'_, (u32, BTreeMap<u32, Entry<S::Block>>)> {
        self.blocks.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<S: BlockSource> Drop for PoolRange<S> {
    fn drop(&mut self) {
        let mut guard = self.pool.lock();
        let blocks = &mut guard.1;
        let Some(entry) = blocks.get_mut(&self.block_number) else {
            return;
        };
        entry
            .vertices
            .give_back(self.first_vertex, self.vertex_count);
        entry
            .indices
            .give_back(self.first_index, self.allocated_indices);
        if entry.vertices.is_unused() && entry.indices.is_unused() {
            blocks.remove(&self.block_number);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::utils::run_seed::splitmix64;

    struct NoMemory;

    impl BlockSource for NoMemory {
        type Block = BlockSize;
        type Error = std::convert::Infallible;
        fn create(&self, size: BlockSize) -> Result<BlockSize, Self::Error> {
            Ok(size)
        }
    }

    type Range = Arc<PoolRange<NoMemory>>;

    fn pool() -> Arc<GeometryPool<NoMemory>> {
        let size = BlockSize {
            vertices: 100,
            indices: 300,
        };
        GeometryPool::new(NoMemory, size)
    }

    fn allocate(pool: &Arc<GeometryPool<NoMemory>>, vertices: u32, indices: u32) -> Range {
        let Ok(range) = pool.allocate(vertices, indices);
        Arc::new(range)
    }

    fn place(range: &Range) -> (u32, u32, u32) {
        (range.block_number, range.first_vertex, range.first_index)
    }

    /// The reuse rule: the mesh's slot lets go first, and the range stays taken
    /// for as long as a packet, a preview or a frame on the GPU holds it.
    #[test]
    fn a_range_is_not_reused_while_anyone_holds_it() {
        let pool = pool();
        let slot = allocate(&pool, 40, 60);
        let _other = allocate(&pool, 10, 10);
        let old = place(&slot);
        let packet = slot.clone();
        let on_the_gpu = packet.clone();

        drop(slot);
        assert_ne!(place(&allocate(&pool, 40, 60)), old, "a packet holds it");
        drop(packet);
        assert_ne!(place(&allocate(&pool, 40, 60)), old, "a frame holds it");
        drop(on_the_gpu);
        assert_eq!(place(&allocate(&pool, 40, 60)), old);
    }

    #[test]
    fn a_full_pool_gets_another_block_and_gives_an_empty_one_back() {
        let pool = pool();
        let first = allocate(&pool, 80, 10);
        let second = allocate(&pool, 80, 10);
        assert_eq!([first.block_number, second.block_number], [0, 1]);
        // Vertices would fit, indices would not.
        let third = allocate(&pool, 20, 295);
        assert_eq!(third.block_number, 2);

        drop(first);
        assert_eq!(pool.block_count(), 2);
        // The block that is gone does not lend its number to a new one.
        drop((second, third));
        assert_eq!(pool.block_count(), 0);
        assert_eq!(allocate(&pool, 1, 1).block_number, 3);
    }

    #[test]
    fn a_mesh_larger_than_a_block_gets_its_own() {
        let pool = pool();
        let small = allocate(&pool, 1, 1);
        let large = allocate(&pool, 250, 30);
        assert_ne!(large.block_number, small.block_number);
        assert_eq!((large.block.vertices, large.block.indices), (250, 30));
        drop(large);
        assert_eq!(pool.block_count(), 1);
    }

    /// Thousands of meshes come and go in a random order. No two that live
    /// share an element, and in the end nothing is left over.
    #[test]
    fn ranges_never_overlap() {
        let pool = pool();
        let mut live: Vec<Range> = Vec::new();
        let mut seed = 1;
        let mut random = |below: u64| {
            seed = splitmix64(seed);
            (seed % below) as u32
        };
        for _ in 0..20_000 {
            if !live.is_empty() && random(100) < 48 {
                live.swap_remove(random(live.len() as u64) as usize);
                continue;
            }
            let new = allocate(&pool, 1 + random(40), 1 + random(120));
            let apart = |a: u32, n: u32, b: u32, m: u32| a + n <= b || b + m <= a;
            for old in live.iter().filter(|r| r.block_number == new.block_number) {
                assert!(apart(
                    new.first_vertex,
                    new.vertex_count,
                    old.first_vertex,
                    old.vertex_count
                ));
                assert!(apart(
                    new.first_index,
                    new.allocated_indices,
                    old.first_index,
                    old.allocated_indices
                ));
            }
            assert!(new.first_vertex + new.vertex_count <= new.block.vertices);
            assert!(new.first_index + new.allocated_indices <= new.block.indices);
            live.push(new);
        }
        assert!(live.len() > 100, "the run reached many meshes at once");
        live.clear();
        assert_eq!(pool.block_count(), 0);
    }
}
