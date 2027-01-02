//! Keeps the probes of Hearth on the GPU and gives them their light (`hearth.glsl`). ADR 0009 has
//! the reasons.
//!
//! A frame brings the cells that it wants. What changed against the last frame that the GPU got is
//! copied first, and then a part of all probes is lit, in turn. So a frame that is lost leaves
//! nothing behind: the next one does its work again.

use super::frame_uniforms::{FrameSetRing, ProbeBuffers};
use super::pass_pipeline::compute_pipeline;
use crate::engine::rendering::common::GpuAllocator;
use crate::engine::rendering::rendering_3d::geometry_pool::FreeList;
use glam::{IVec2, IVec3};
use hearth::{directions, nearest, Packed, CELL, DIRECTIONS, NEAREST, RECORD};
use std::collections::HashMap;
use std::error::Error;
use std::sync::Arc;
use vulkano::buffer::{Buffer, BufferCreateInfo, BufferUsage, Subbuffer};
use vulkano::command_buffer::{AutoCommandBufferBuilder, CopyBufferInfo, PrimaryAutoCommandBuffer};
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::device::Device;
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::pipeline::{ComputePipeline, Pipeline, PipelineBindPoint};

mod hearth_light_cs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/hearth_light.comp.spv",
    }
}

/// So many probes have room. What they see is then just as large as the largest buffer that every
/// GPU can bind.
pub const PROBES: u32 = 262_144;
/// A frame lights so many, and one round after another where probes are new.
const TURN: u32 = PROBES / 16;
/// After so many the light of new probes stands.
const ROUNDS: usize = 16;
/// For the tables and records of the blocks.
const WORDS: u32 = 1 << 21;

/// `HEARTH_CELLS` and `HEARTH_LIGHT` of the shader, and how many words a probe's place and what
/// it sees have.
const GRID: i32 = 64;
const LIGHT: u32 = 16;
const PLACE: u32 = 2;
const SEEN: u32 = DIRECTIONS as u32 * 2;
/// What comes before the words of the blocks: the directions, the nearest ones and the grid.
const FIXED: usize = DIRECTIONS * 4 + NEAREST * NEAREST;
const HEAD: usize = FIXED + (GRID * GRID) as usize * 4;
/// In the place of a probe: there is none.
const NO_PROBE: u32 = u32::MAX;

type Words = Subbuffer<[u32]>;

/// Where a cell is.
#[derive(Clone)]
struct Place {
    of: Arc<Packed>,
    first_word: u32,
    first_probe: u32,
}

impl Place {
    fn probes(&self) -> u32 {
        self.of.places.len() as u32
    }
}

/// What is where after a frame.
#[derive(Clone)]
struct Pool {
    wanted: Vec<Arc<Packed>>,
    /// By the place in the grid.
    cells: HashMap<usize, Place>,
    words: FreeList,
    probes: FreeList,
    turn: u32,
    /// The GPU has the head, and knows where no probe is.
    is_begun: bool,
}

/// The number of the part of the grid that a cell has.
fn in_grid(cell: IVec2) -> usize {
    let at = cell.rem_euclid(IVec2::splat(GRID));
    (at.y * GRID + at.x) as usize
}

fn is_same(a: &[Arc<Packed>], b: &[Arc<Packed>]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b))
}

impl Pool {
    fn new() -> Self {
        Self {
            wanted: Vec::new(),
            cells: HashMap::new(),
            words: FreeList::new(WORDS),
            probes: FreeList::new(PROBES),
            turn: 0,
            is_begun: false,
        }
    }

    /// The same with other cells, and which of them came and went. What goes makes room first.
    fn with(&self, wanted: &[Arc<Packed>]) -> (Self, Vec<Place>, Vec<Place>) {
        let mut next = self.clone();
        next.wanted = wanted.to_vec();
        if is_same(&self.wanted, wanted) {
            return (next, Vec::new(), Vec::new());
        }
        let mut first = HashMap::new();
        for it in wanted.iter().filter(|it| !it.places.is_empty()) {
            first.entry(in_grid(it.cell)).or_insert(it);
        }
        let mut gone: Vec<Place> = Vec::new();
        next.cells.retain(|at, it| {
            let stays = first.get(at).is_some_and(|new| Arc::ptr_eq(new, &it.of));
            if !stays {
                gone.push(it.clone());
            }
            stays
        });
        for it in &gone {
            next.give_back(it);
        }
        let (mut come, all_fit) = next.add(wanted);
        if !all_fit && !next.cells.is_empty() {
            // There may be room once the gaps are gone.
            let begun = self.is_begun;
            gone = self.cells.values().cloned().collect();
            next = Self {
                wanted: next.wanted,
                is_begun: begun,
                ..Self::new()
            };
            come = next.add(wanted).0;
        }
        (next, come, gone)
    }

    fn give_back(&mut self, it: &Place) {
        self.words
            .give_back(it.first_word, it.of.words.len() as u32);
        self.probes.give_back(it.first_probe, it.probes());
    }

    /// Gives those a place that have none, as long as there is room, and says whether there was
    /// for all. Of two cells with the same place in the grid the first has it.
    fn add(&mut self, wanted: &[Arc<Packed>]) -> (Vec<Place>, bool) {
        let mut come = Vec::new();
        let mut all_fit = true;
        for of in wanted {
            let at = in_grid(of.cell);
            let (words, probes) = (of.words.len() as u32, of.places.len() as u32);
            if probes == 0 || self.cells.contains_key(&at) {
                continue;
            }
            let found = self.words.find(words).zip(self.probes.find(probes));
            let Some((first_word, first_probe)) = found else {
                all_fit = false;
                continue;
            };
            self.words.take(first_word, words);
            self.probes.take(first_probe, probes);
            let place = Place {
                of: of.clone(),
                first_word,
                first_probe,
            };
            self.cells.insert(at, place.clone());
            come.push(place);
        }
        (come, all_fit)
    }

    /// The parts of [`TURN`] probes that have some, or only those with one of these.
    fn turns<'a>(places: impl Iterator<Item = &'a Place>) -> Vec<u32> {
        let mut turns: Vec<u32> = places
            .flat_map(|it| it.first_probe / TURN..=(it.first_probe + it.probes() - 1) / TURN)
            .collect();
        turns.sort_unstable();
        turns.dedup();
        turns
    }

    /// The grid as the shader has it.
    fn grid(&self) -> Vec<[u32; 4]> {
        let mut grid = vec![[0; 4]; (GRID * GRID) as usize];
        for (at, it) in &self.cells {
            let cell = it.of.cell;
            let name = cell.x as u32 & 0xffff | (cell.y as u32) << 16;
            grid[*at] = [name, it.of.lowest as u32, it.of.layers, it.first_word];
        }
        grid
    }
}

/// What a frame has to do.
#[derive(Default)]
pub struct Work {
    /// To fill with a number, before what is copied.
    fills: Vec<(Words, u32)>,
    copies: Vec<[Words; 2]>,
    /// The parts of the pool to light, one after another.
    turns: Vec<u32>,
}

/// All of it, there while the scene has its light from probes.
pub struct HearthPass {
    allocator: Arc<GpuAllocator>,
    pipeline: Arc<ComputePipeline>,
    buffers: ProbeBuffers,
    places: Words,
    fresh: Words,
    /// The frame's for each slot, and what only this pass has.
    frame_sets: Vec<Arc<DescriptorSet>>,
    own_set: Arc<DescriptorSet>,
    /// After the last frame that the GPU got.
    pool: Pool,
    /// After the one that was recorded last.
    next: Option<Pool>,
    /// The one that was recorded last has no light from probes, and the GPU got it.
    is_left: bool,
    is_unused: bool,
}

impl HearthPass {
    /// Gives `frame` the buffers, whose sets are to be made anew after this.
    pub fn new(
        device: &Arc<Device>,
        allocator: &Arc<GpuAllocator>,
        descriptor_sets: &Arc<StandardDescriptorSetAllocator>,
        frame: &mut FrameSetRing,
    ) -> Result<Self, Box<dyn Error>> {
        let words = |count: u64| -> Result<Words, Box<dyn Error>> {
            let info = BufferCreateInfo {
                usage: BufferUsage::STORAGE_BUFFER
                    | BufferUsage::TRANSFER_DST
                    | BufferUsage::TRANSFER_SRC,
                ..Default::default()
            };
            Ok(Buffer::new_slice(
                allocator.clone(),
                info,
                AllocationCreateInfo::default(),
                count,
            )?)
        };
        let of_probes = |each: u32| words(u64::from(PROBES * each));
        let buffers = ProbeBuffers {
            blocks: words(HEAD as u64 + u64::from(WORDS))?,
            seen: of_probes(SEEN)?,
            light: of_probes(LIGHT)?,
        };
        let (places, fresh) = (of_probes(PLACE)?, words(u64::from(TURN * LIGHT))?);
        let pipeline = compute_pipeline(hearth_light_cs::load(device.clone())?)?;
        let layout = pipeline.layout().clone();
        frame.set_probes(Some(buffers.clone()));
        Ok(Self {
            allocator: allocator.clone(),
            frame_sets: frame.sets(descriptor_sets, &layout, 0)?,
            own_set: DescriptorSet::new(
                descriptor_sets.clone(),
                layout.set_layouts()[1].clone(),
                [
                    WriteDescriptorSet::buffer(0, places.clone()),
                    WriteDescriptorSet::buffer(1, fresh.clone()),
                ],
                [],
            )?,
            pipeline,
            buffers,
            places,
            fresh,
            pool: Pool::new(),
            next: None,
            is_left: false,
            is_unused: false,
        })
    }

    /// What the next frame has to do for these cells to have their light. The nearest come first,
    /// as the last ones get none when there is no room.
    pub fn plan(&mut self, wanted: &[Arc<Packed>]) -> Result<Work, Box<dyn Error>> {
        let (mut next, come, gone) = self.pool.with(wanted);
        let mut work = Work::default();
        let part = |of: &Words, each: u32, it: &Place| {
            let first = u64::from(it.first_probe * each);
            of.clone()
                .slice(first..first + u64::from(it.probes() * each))
        };
        if !next.is_begun {
            let fixed = directions().iter().flat_map(|it| it.extend(0.0).to_array());
            let fixed: Vec<u32> = fixed.map(f32::to_bits).chain(nearest()).collect();
            let to = self.buffers.blocks.clone().slice(..FIXED as u64);
            work.copies.push([self.staged(fixed.len(), fixed)?, to]);
            work.fills.push((self.places.clone(), NO_PROBE));
            next.is_begun = true;
        }
        if !(come.is_empty() && gone.is_empty() && self.pool.is_begun) {
            let grid = next.grid();
            let to = self.buffers.blocks.clone();
            let to = to.slice(FIXED as u64..HEAD as u64);
            let words = grid.len() * 4;
            let grid = self.staged(words, grid.into_iter().flatten())?;
            work.copies.push([grid, to]);
        }
        for it in &gone {
            work.fills.push((part(&self.places, PLACE, it), NO_PROBE));
        }
        for it in &come {
            // The first round reads it.
            work.fills.push((part(&self.buffers.light, LIGHT, it), 0));
            let of = &it.of;
            let (tables, records) = of.words.split_at(of.records());
            let tables = tables.iter().map(|at| match at {
                0 => 0,
                at => at + it.first_word,
            });
            let records = (0..).zip(records).map(|(i, word)| match i % RECORD {
                0 => word + it.first_probe,
                _ => *word,
            });
            let first = HEAD as u64 + u64::from(it.first_word);
            let to = self.buffers.blocks.clone();
            let to = to.slice(first..first + of.words.len() as u64);
            let words = self.staged(of.words.len(), tables.chain(records))?;
            work.copies.push([words, to]);

            let places = of.places.iter().flat_map(|at| packed_place(of.cell, *at));
            let places = self.staged(of.places.len() * PLACE as usize, places)?;
            work.copies.push([places, part(&self.places, PLACE, it)]);

            let seen = of.seen.iter().flatten().flatten().copied();
            let seen = self.staged(of.seen.len() * SEEN as usize, seen)?;
            work.copies.push([seen, part(&self.buffers.seen, SEEN, it)]);
        }

        let new = Pool::turns(come.iter());
        for _ in 0..ROUNDS {
            work.turns.extend(&new);
        }
        let all = Pool::turns(next.cells.values());
        if !all.is_empty() {
            work.turns.push(all[next.turn as usize % all.len()]);
            next.turn = (next.turn + 1) % all.len() as u32;
        }
        self.next = Some(next);
        self.is_left = false;
        Ok(work)
    }

    /// The next frame does nothing for them: what one before it had planned was lost with that.
    /// `is_left` if the scene has no light from them any more.
    pub fn skip(&mut self, is_left: bool) {
        self.next = None;
        self.is_left = is_left;
    }

    /// The last frame that the GPU got has no light from them, and is no debug view.
    pub fn is_unused(&self) -> bool {
        self.is_unused
    }

    /// The GPU got the last frame that was recorded.
    pub fn submitted(&mut self) {
        if let Some(next) = self.next.take() {
            self.pool = next;
        }
        self.is_unused = self.is_left;
    }

    /// The sky of the frame has to be there. `above` and `below` are the light without one.
    pub fn record(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        slot: usize,
        work: &Work,
        above: [f32; 3],
        below: [f32; 3],
    ) -> Result<(), Box<dyn Error>> {
        for (to, word) in &work.fills {
            builder.fill_buffer(to.clone(), *word)?;
        }
        for [from, to] in &work.copies {
            builder.copy_buffer(CopyBufferInfo::buffers(from.clone(), to.clone()))?;
        }
        let layout = self.pipeline.layout().clone();
        let sets = vec![self.frame_sets[slot].clone(), self.own_set.clone()];
        builder
            .bind_pipeline_compute(self.pipeline.clone())?
            .bind_descriptor_sets(PipelineBindPoint::Compute, layout.clone(), 0, sets)?;
        for turn in &work.turns {
            let round = hearth_light_cs::Round {
                above,
                first: turn * TURN,
                below,
            };
            builder.push_constants(layout.clone(), 0, round)?;
            // SAFETY: a turn starts in the pool, and `fresh` has room for all of it.
            unsafe { builder.dispatch([TURN, 1, 1]) }?;
            let first = u64::from(turn * TURN * LIGHT);
            let to = self.buffers.light.clone();
            let to = to.slice(first..first + u64::from(TURN * LIGHT));
            builder.copy_buffer(CopyBufferInfo::buffers(self.fresh.clone(), to))?;
        }
        Ok(())
    }

    fn staged(
        &self,
        count: usize,
        words: impl IntoIterator<Item = u32>,
    ) -> Result<Words, Box<dyn Error>> {
        let info = BufferCreateInfo {
            usage: BufferUsage::TRANSFER_SRC,
            ..Default::default()
        };
        let memory = AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_HOST
                | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
            ..Default::default()
        };
        let buffer: Words = Buffer::new_slice(self.allocator.clone(), info, memory, count as u64)?;
        for (to, word) in buffer.write()?.iter_mut().zip(words) {
            *to = word;
        }
        Ok(buffer)
    }
}

/// As `HearthPlaces` has it.
fn packed_place(cell: IVec2, at: IVec3) -> [u32; 2] {
    debug_assert!(at.truncate().cmpge(IVec2::ZERO).all() && at.truncate().max_element() < CELL);
    let side = at.truncate().as_uvec2();
    [
        in_grid(cell) as u32 | side.x << 12 | side.y << 18,
        at.z as u32,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shader_has_the_same_sizes() {
        let hearth = include_str!("../../shaders/deferred/hearth.glsl");
        let light = include_str!("../../shaders/deferred/hearth_light.comp");
        for line in [
            format!("const uint HEARTH_DIRECTIONS = {DIRECTIONS};"),
            format!("const int HEARTH_CELLS = {GRID}; "),
            format!("const int HEARTH_NEAREST = {NEAREST}; "),
            format!("const uint HEARTH_LIGHT = {LIGHT}; "),
            format!("const float HEARTH_FAR = {:.1};", hearth::FAR),
        ] {
            assert!(hearth.contains(&line), "{line}");
        }
        assert!(light.contains(&format!("const uint NO_PROBE = {NO_PROBE:#x}u;")));
        // The shader takes these apart by their bits.
        assert_eq!([CELL, hearth::BLOCK, GRID], [64, 4, 64]);
        assert_eq!(RECORD, 10);
    }

    /// `words` and `probes` of each are all it takes.
    fn cell(at: IVec2, words: usize, probes: usize) -> Arc<Packed> {
        Arc::new(Packed {
            cell: at,
            lowest: 0,
            layers: 1,
            words: vec![0; words],
            places: vec![IVec3::ZERO; probes],
            seen: Vec::new(),
        })
    }

    fn places(pool: &Pool) -> Vec<[u32; 2]> {
        let mut all: Vec<_> = pool.cells.values().collect();
        all.sort_by_key(|it| it.first_probe);
        let of = |it: &&Place| [it.first_probe, it.probes()];
        all.iter().map(of).collect()
    }

    #[test]
    fn what_goes_makes_room_for_what_comes() {
        let third = PROBES as usize / 3;
        let all: Vec<_> = (0..4).map(|x| cell(IVec2::new(x, 0), 300, third)).collect();
        let (pool, come, gone) = Pool::new().with(&all[..3]);
        assert_eq!((come.len(), gone.len()), (3, 0));
        // The same list changes nothing.
        let (pool, come, gone) = pool.with(&all[..3]);
        assert_eq!((come.len(), gone.len()), (0, 0));
        let (after, come, gone) = pool.with(&all[1..]);
        assert_eq!((come.len(), gone.len()), (1, 1));
        assert_eq!(come[0].first_probe, gone[0].first_probe);
        assert_eq!(places(&after), places(&pool));
        // A frame that is lost goes on from where it was.
        assert_eq!(pool.with(&all[..3]).1.len(), 0);

        let empty = after.with(&[]).0;
        assert!(empty.cells.is_empty() && empty.words.is_unused() && empty.probes.is_unused());
    }

    #[test]
    fn gaps_are_closed_when_nothing_fits_into_them() {
        let quarter = PROBES as usize / 4;
        let all: Vec<_> = (0..4)
            .map(|x| cell(IVec2::new(x, 0), 300, quarter))
            .collect();
        let pool = Pool::new().with(&all).0;
        let large = cell(IVec2::new(0, 9), 300, quarter * 2);
        // Half of the pool is free, in two parts.
        let wanted = [all[1].clone(), all[3].clone(), large.clone()];
        let (pool, come, gone) = pool.with(&wanted);
        assert_eq!((come.len(), gone.len()), (3, 4));
        assert_eq!(pool.cells.len(), 3);

        // What has no room at all is left out, once and for all.
        let wanted = [wanted.to_vec(), vec![cell(IVec2::ONE, 300, 1)]].concat();
        let (pool, ..) = pool.with(&wanted);
        assert_eq!(pool.cells.len(), 3);
        assert_eq!(pool.with(&wanted).1.len(), 0);
    }

    #[test]
    fn two_cells_cannot_have_the_same_place() {
        let (one, other) = (IVec2::new(-1, 3), IVec2::new(-1 - GRID, 3 + GRID));
        assert_eq!(in_grid(one), in_grid(other));
        let (pool, come, _) = Pool::new().with(&[cell(one, 256, 5), cell(other, 256, 5)]);
        assert_eq!(come.len(), 1);
        assert_eq!(pool.cells[&in_grid(one)].of.cell, one);
        // Whoever had it before.
        let all = [cell(other, 256, 5), pool.cells[&in_grid(one)].of.clone()];
        let (pool, come, gone) = pool.with(&all);
        assert_eq!((come.len(), gone.len()), (1, 1));
        assert_eq!(pool.cells[&in_grid(one)].of.cell, other);
    }

    #[test]
    fn a_turn_is_lit_if_it_has_a_probe() {
        let cells = [
            cell(IVec2::ZERO, 256, TURN as usize),
            cell(IVec2::ONE, 256, 1),
        ];
        let pool = Pool::new().with(&cells).0;
        assert_eq!(Pool::turns(pool.cells.values()), [0, 1]);
        assert!(Pool::turns([].into_iter()).is_empty());
    }
}
