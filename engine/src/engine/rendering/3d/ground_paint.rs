//! What the ground is painted with, on the GPU: one buffer with pages of weights, which the
//! ground's shader reads itself. The two finest levels of a sector have a page while the camera
//! is near, the coarser ones as long as the world is there.
//!
//! A page is never written while something may read it: weights that changed get another one, and
//! the one of before is free once the last frame that has it is done.

use super::{GeometryStore, MaterialStore};
use game_shared::paint::{Far, Texel, Weights, BASE, FAR_TEXELS, LAYERS, SIDE};
use glam::IVec2;
use std::collections::HashMap;
use std::error::Error;
use std::sync::{Arc, Mutex, PoisonError};
use vulkano::buffer::Subbuffer;
use vulkano::command_buffer::CopyBufferInfoTyped;

/// How many sectors can have their finest weights at a time.
pub const NEAR_PAGES: u32 = 48;
/// More of them, for what replaces a page that a frame still has.
const SPARE_NEAR_PAGES: u32 = 24;
/// The same for the coarser weights, of which any number of sectors can change at once.
pub const SPARE_FAR_PAGES: u32 = 128;
/// The levels with 1 and with 2 m between two texels.
const NEAR_TEXELS: usize = SIDE * SIDE + (SIDE / 2 + 1) * (SIDE / 2 + 1);

/// Of an instance that is no painted ground. These are in gbuffer.vert too, and the sizes above
/// in gbuffer.frag.
pub const NO_PAINT: [u32; 2] = [u32::MAX; 2];
/// Of a sector without its finest weights.
const NO_NEAR: u32 = 0xffff;

/// Pages of one size, one after the other.
struct Pages {
    first_texel: usize,
    texels: usize,
    free: Mutex<Vec<u32>>,
}

impl Pages {
    fn new(first_texel: usize, texels: usize, count: u32) -> Arc<Self> {
        Arc::new(Self {
            first_texel,
            texels,
            // The first one first.
            free: Mutex::new((0..count).rev().collect()),
        })
    }
}

/// The place of the weights of a sector, for as long as somebody has this.
pub struct PaintPage {
    pages: Arc<Pages>,
    index: u32,
}

impl Drop for PaintPage {
    fn drop(&mut self) {
        let free = self.pages.free.lock();
        free.unwrap_or_else(PoisonError::into_inner)
            .push(self.index);
    }
}

struct Shared {
    store: Arc<GeometryStore>,
    buffer: Subbuffer<[Texel]>,
    near: Arc<Pages>,
    far: Arc<Pages>,
}

/// Weights that the GPU can already copy, and that have no page yet. Made on any thread.
pub struct StagedPaint {
    texels: Subbuffer<[Texel]>,
    pages: Arc<Pages>,
}

/// Send a clone to a worker.
#[derive(Clone)]
pub struct PaintStager(Arc<Shared>);

impl PaintStager {
    /// The two finest levels.
    pub fn near(&self, weights: &Weights) -> Result<StagedPaint, Box<dyn Error>> {
        let mut texels = weights.texels().to_vec();
        texels.extend(weights.coarser().next().into_iter().flatten());
        self.stage(&texels, &self.0.near)
    }

    /// All others.
    pub fn far(&self, far: &Far) -> Result<StagedPaint, Box<dyn Error>> {
        self.stage(far.texels(), &self.0.far)
    }

    fn stage(&self, texels: &[Texel], pages: &Arc<Pages>) -> Result<StagedPaint, Box<dyn Error>> {
        debug_assert_eq!(texels.len(), pages.texels);
        Ok(StagedPaint {
            texels: self.0.store.buffer(texels)?,
            pages: pages.clone(),
        })
    }
}

#[derive(Clone)]
struct SectorPages {
    far: Arc<PaintPage>,
    near: Option<Arc<PaintPage>>,
}

/// The pages of a world. Each load of one has its own.
pub struct PaintArena {
    shared: Arc<Shared>,
    /// Of the sectors that are painted. A frame that is on its way keeps the one of its time.
    sectors: Arc<HashMap<IVec2, SectorPages>>,
    /// That of all others: nothing but the first material.
    base: Arc<PaintPage>,
}

impl PaintArena {
    /// For a world with so many sectors, painted or not.
    pub fn new(store: Arc<GeometryStore>, sectors: usize) -> Result<Self, Box<dyn Error>> {
        let near_count = NEAR_PAGES + SPARE_NEAR_PAGES;
        let far_count = u32::try_from(sectors)? + SPARE_FAR_PAGES + 1;
        let near = Pages::new(0, NEAR_TEXELS, near_count);
        let first_far = near_count as usize * NEAR_TEXELS;
        let far = Pages::new(first_far, FAR_TEXELS, far_count);
        let texels = first_far + far_count as usize * FAR_TEXELS;
        let shared = Arc::new(Shared {
            buffer: store.paint_buffer(u32::try_from(texels)?)?,
            store,
            near,
            far,
        });
        let base = PaintStager(shared.clone()).stage(&[BASE; FAR_TEXELS], &shared.far)?;
        let base = place(&shared, base).ok_or("no page for unpainted ground")?;
        Ok(Self {
            shared,
            sectors: Arc::default(),
            base,
        })
    }

    pub fn stager(&self) -> PaintStager {
        PaintStager(self.shared.clone())
    }

    /// Gives weights a page. The next frame that is drawn copies them there, if somebody still
    /// has the page then. `None` if all are taken, or if they were made for another world.
    pub fn place(&self, staged: StagedPaint) -> Option<Arc<PaintPage>> {
        place(&self.shared, staged)
    }

    /// How many pages nobody has: of the finest weights, and of the others.
    pub fn free_pages(&self) -> [usize; 2] {
        [&self.shared.near, &self.shared.far].map(|pages| {
            let free = pages.free.lock();
            free.unwrap_or_else(PoisonError::into_inner).len()
        })
    }

    /// The next frame draws a sector with these. It keeps its finest ones.
    pub fn set_far(&mut self, at: IVec2, far: Arc<PaintPage>) {
        debug_assert!(Arc::ptr_eq(&far.pages, &self.shared.far));
        let near = self.sectors.get(&at).and_then(|it| it.near.clone());
        Arc::make_mut(&mut self.sectors).insert(at, SectorPages { far, near });
    }

    /// Of a sector that has its coarse ones. Without its finest it is less sharp near the
    /// camera.
    pub fn set_near(&mut self, at: IVec2, near: Option<Arc<PaintPage>>) {
        let is_own = |it: &Arc<PaintPage>| Arc::ptr_eq(&it.pages, &self.shared.near);
        debug_assert!(near.iter().all(is_own));
        if let Some(sector) = Arc::make_mut(&mut self.sectors).get_mut(&at) {
            sector.near = near;
        }
    }

    /// Nothing is painted on it any more.
    pub fn remove(&mut self, at: IVec2) {
        Arc::make_mut(&mut self.sectors).remove(&at);
    }

    pub fn has(&self, at: IVec2) -> bool {
        self.sectors.contains_key(&at)
    }

    /// For `FramePacket::paint`: the materials in the order of the weights, by their place in this
    /// frame's table, and how wide a picture of each is on the ground.
    pub fn frame(&self, materials: [u32; LAYERS], metres: [f32; LAYERS]) -> FramePaint {
        FramePaint {
            buffer: self.shared.buffer.clone(),
            sectors: self.sectors.clone(),
            base: self.base.clone(),
            materials,
            metres,
        }
    }
}

fn place(shared: &Shared, staged: StagedPaint) -> Option<Arc<PaintPage>> {
    let StagedPaint { texels, pages } = staged;
    let own = [&shared.near, &shared.far];
    if !own.iter().any(|own| Arc::ptr_eq(own, &pages)) {
        return None;
    }
    let free = pages.free.lock();
    let index = free.unwrap_or_else(PoisonError::into_inner).pop()?;
    let first = (pages.first_texel + index as usize * pages.texels) as u64;
    let to = shared.buffer.clone();
    let to = to.slice(first..first + pages.texels as u64);
    let page = Arc::new(PaintPage { pages, index });
    let copy = CopyBufferInfoTyped::buffers(texels, to);
    shared.store.queue_paint(&page, copy);
    Some(page)
}

/// The pages that a packet draws, held until its frame is done.
pub struct FramePaint {
    pub(super) buffer: Subbuffer<[Texel]>,
    sectors: Arc<HashMap<IVec2, SectorPages>>,
    base: Arc<PaintPage>,
    pub(super) materials: [u32; LAYERS],
    pub(super) metres: [f32; LAYERS],
}

impl FramePaint {
    /// `InstanceData::paint` of ground whose corner is that of this cell in its sector.
    pub fn of(&self, sector: IVec2, cell: IVec2) -> [u32; 2] {
        debug_assert!(cell.min_element() >= 0 && cell.max_element() < 4);
        let pages = self.sectors.get(&sector);
        let far = pages.map_or(&self.base, |it| &it.far).index;
        let near = pages.and_then(|it| it.near.as_ref());
        let near = near.map_or(NO_NEAR, |page| page.index);
        [far, near | (cell.x as u32) << 16 | (cell.y as u32) << 24]
    }

    /// Whether its materials have all of their textures.
    pub fn is_whole(&self, materials: &MaterialStore) -> bool {
        let mut used = (self.materials.iter()).zip(self.metres);
        used.all(|(index, metres)| metres == 0.0 || materials.is_whole(*index))
    }

    /// As [`FrameProps::world_id`](super::FrameProps::world_id).
    pub(super) fn world_id(&self) -> usize {
        Arc::as_ptr(self.buffer.buffer()) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rendering::common::gpu_context::GpuContext;

    #[test]
    fn a_page_is_free_once_no_copy_can_write_it() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let store = &gpu.geometry;
        let arena = PaintArena::new(store.clone(), 1).expect("an arena");
        store.upload_all();
        let staged = || arena.stager().near(&Weights::default()).expect("staged");
        let free = || arena.free_pages()[0];
        let all = free();

        // Its copy has not begun, and never will.
        drop(arena.place(staged()));
        assert_eq!(free(), all);
        let page = arena.place(staged());
        store.upload().expect("submitted");
        drop(page);
        assert_eq!(free(), all - 1, "the copy may still be running");
        store.upload_all();
        assert_eq!(free(), all);

        // Two worlds have the same places in two buffers.
        let other = PaintArena::new(store.clone(), 1).expect("an arena");
        assert!(other.place(staged()).is_none());
        store.upload_all();
    }
}
