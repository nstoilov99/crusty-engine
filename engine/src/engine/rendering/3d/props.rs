//! A world's props have fixed places, both in the arena and among those of each kind.
//! Only the list of pages to draw changes as the camera moves.

use super::{DrawnMesh, GeometryStore, GpuMesh, MaterialStore};
use crate::engine::math::Aabb;
use game_shared::props::Prop;
use glam::Vec3;
use std::error::Error;
use std::sync::{Arc, Weak};
use vulkano::buffer::{BufferContents, Subbuffer};
use vulkano::command_buffer::CopyBufferInfoTyped;

/// These three are in props.glsl too, with the same names.
pub(super) const PROP: u32 = 1 << 31;
/// A page that the last frame did not draw.
pub(super) const NEW_PAGE: u32 = 1 << 30;
pub(super) const PROP_INDEX: u32 = NEW_PAGE - 1;
pub(super) const GROUP: u32 = 64;

/// `PropData` in props.glsl.
#[derive(Clone, Copy, BufferContents)]
#[repr(C)]
pub(super) struct PropData {
    place_size: [f32; 4],
    heading: [f32; 2],
    kind: u32,
    rank: u32,
}

const _: () = assert!(size_of::<PropData>() == 32);

struct Layout {
    first: u32,
    ranks: Vec<u32>,
    counts: Vec<u32>,
}

struct World {
    store: Arc<GeometryStore>,
    buffer: Subbuffer<[PropData]>,
    kinds: Vec<DrawnMesh>,
    offset: Vec3,
    layouts: Vec<Layout>,
}

/// Send a clone to a worker to prepare a page.
#[derive(Clone)]
pub struct PropStager(Arc<World>);

pub struct StagedProps {
    world: Arc<World>,
    page: Page,
    copy: Option<CopyBufferInfoTyped<PropData>>,
}

pub(super) struct Page {
    id: usize,
    pub first: u32,
    /// The GPU has its own. These are for the CPU's check, and stay once the page has come.
    pub props: Vec<Prop>,
    /// One for each group of 64, for the CPU's check.
    pub bounds: Vec<Aabb>,
}

impl PropStager {
    /// `id` counts from zero in the lists given to [`PropArena::new`].
    pub fn stage(&self, id: usize, mut props: Vec<Prop>) -> Result<StagedProps, Box<dyn Error>> {
        let world = &self.0;
        let layout = world.layouts.get(id).ok_or("unknown prop page")?;
        if props.len() != layout.counts.iter().sum::<u32>() as usize {
            return Err("wrong number of props on a page".into());
        }
        let mut counts = vec![0; world.kinds.len()];
        let mut data = Vec::with_capacity(props.len());
        let mut bounds = Vec::new();
        for group in props.chunks_mut(GROUP as usize) {
            let mut min = Vec3::splat(f32::INFINITY);
            let mut max = -min;
            for prop in group {
                let kind = prop.kind as usize;
                let count = counts.get_mut(kind).ok_or("unknown kind of prop")?;
                prop.place += world.offset;
                data.push(PropData {
                    place_size: prop.place.extend(prop.size).into(),
                    heading: prop.heading.into(),
                    kind: prop.kind,
                    rank: layout.ranks[kind] + *count,
                });
                *count += 1;
                let b = world.kinds[kind].bounds.transformed(&prop.matrix());
                min = min.min(b.min);
                max = max.max(b.max);
            }
            bounds.push(Aabb::new(min, max));
        }
        if counts != layout.counts {
            return Err("wrong number of props of a kind".into());
        }
        let first = layout.first;
        let copy = if data.is_empty() {
            None
        } else {
            let start = u64::from(first);
            let to = world.buffer.clone().slice(start..start + data.len() as u64);
            Some(CopyBufferInfoTyped::buffers(world.store.buffer(&data)?, to))
        };
        Ok(StagedProps {
            world: world.clone(),
            page: Page {
                id,
                first,
                props,
                bounds,
            },
            copy,
        })
    }
}

/// A new one for every load, even of the same world.
pub struct PropArena {
    loaded: Vec<Option<Arc<Page>>>,
    snapshot: Arc<Snapshot>,
}

#[derive(Clone)]
pub(super) struct Snapshot {
    world: Arc<World>,
    pub pages: Vec<Arc<Page>>,
    pub count: u32,
    pub groups: u32,
}

impl Snapshot {
    pub fn kinds(&self) -> &[DrawnMesh] {
        &self.world.kinds
    }

    pub fn buffer(&self) -> &Subbuffer<[PropData]> {
        &self.world.buffer
    }

    fn find(&self, id: usize) -> Result<usize, usize> {
        self.pages.binary_search_by_key(&id, |page| page.id)
    }
}

/// The pages a packet draws, and the materials of their kinds in this frame's table.
pub struct FrameProps {
    pub(super) snapshot: Arc<Snapshot>,
    pub(super) materials: Vec<u32>,
    pub(super) forced_level: Option<usize>,
}

impl FrameProps {
    /// Whether it draws this page, with all that the materials of its props have.
    pub fn is_whole(&self, id: usize, materials: &MaterialStore) -> bool {
        let counts = || self.snapshot.world.layouts[id].counts.iter();
        let mut used = counts().zip(&self.materials).filter(|(n, _)| **n > 0);
        self.snapshot.find(id).is_ok() && used.all(|(_, index)| materials.is_whole(*index))
    }

    /// Which world it is of. No other one gets this id while a descriptor set has its buffer:
    /// that of the buffer, since the rest of the world can go earlier.
    pub(super) fn world_id(&self) -> usize {
        Arc::as_ptr(self.snapshot.buffer().buffer()) as usize
    }
}

impl PropArena {
    /// Mesh index and mesh in kind order, then each list's counts in that same order.
    /// The caller keeps the kinds' materials wanted in the material store.
    pub fn new<'a>(
        store: Arc<GeometryStore>,
        meshes: &[(usize, &GpuMesh)],
        lists: impl IntoIterator<Item = &'a [u32]>,
        offset: Vec3,
    ) -> Result<Self, Box<dyn Error>> {
        let mut kinds: Vec<_> = meshes
            .iter()
            .map(|&(index, mesh)| {
                DrawnMesh::new(
                    mesh.geometry.clone(),
                    index,
                    Aabb::new(mesh.aabb_min, mesh.aabb_max),
                )
            })
            .collect();
        let mut layouts = Vec::new();
        let mut end = 0u32;
        for counts in lists {
            if counts.len() != kinds.len() {
                return Err("the list and the world have different kinds of props".into());
            }
            let first = end.next_multiple_of(GROUP);
            let mut ranks = Vec::with_capacity(kinds.len());
            end = first;
            for (kind, &count) in kinds.iter_mut().zip(counts) {
                end = end
                    .checked_add(count)
                    .filter(|&n| n < NEW_PAGE)
                    .ok_or("too many props")?;
                ranks.push(kind.instance_count);
                kind.instance_count += count;
            }
            layouts.push(Layout {
                first,
                ranks,
                counts: counts.to_vec(),
            });
        }
        let loaded = vec![None; layouts.len()];
        let buffer = store.prop_buffer(end.max(1))?;
        let world = Arc::new(World {
            store,
            buffer,
            kinds,
            offset,
            layouts,
        });
        let snapshot = Arc::new(Snapshot {
            world,
            pages: Vec::new(),
            count: 0,
            groups: 0,
        });
        Ok(Self { loaded, snapshot })
    }

    pub fn stager(&self) -> PropStager {
        PropStager(self.snapshot.world.clone())
    }

    /// Queues the copy once and makes the page part of the next frame.
    pub fn add(&mut self, staged: StagedProps) -> Result<(), Box<dyn Error>> {
        let id = staged.page.id;
        if !Arc::ptr_eq(&staged.world, &self.snapshot.world) {
            return Err("prop page of another world".into());
        }
        if self.loaded[id].is_some() {
            return Err("prop page already loaded".into());
        }
        if let Some(copy) = staged.copy {
            staged.world.store.queue_props(copy);
        }
        self.loaded[id] = Some(Arc::new(staged.page));
        self.show(id)
    }

    /// A page that has arrived once needs only [`Self::show`] when it comes back.
    pub fn is_loaded(&self, id: usize) -> bool {
        self.loaded.get(id).is_some_and(Option::is_some)
    }

    /// Whether the next frame draws it.
    pub fn is_shown(&self, id: usize) -> bool {
        self.snapshot.find(id).is_ok()
    }

    /// How many props are on the pages that show.
    pub fn count(&self) -> u32 {
        self.snapshot.count
    }

    pub fn show(&mut self, id: usize) -> Result<(), Box<dyn Error>> {
        let page = self
            .loaded
            .get(id)
            .and_then(Option::as_ref)
            .ok_or("prop page not loaded")?;
        let at = self
            .snapshot
            .find(id)
            .err()
            .ok_or("prop page already shown")?;
        let snapshot = Arc::make_mut(&mut self.snapshot);
        snapshot.count += page.props.len() as u32;
        snapshot.groups += page.bounds.len() as u32;
        snapshot.pages.insert(at, page.clone());
        Ok(())
    }

    pub fn hide(&mut self, id: usize) -> Result<(), Box<dyn Error>> {
        let at = self.snapshot.find(id).map_err(|_| "prop page not shown")?;
        let snapshot = Arc::make_mut(&mut self.snapshot);
        let page = snapshot.pages.remove(at);
        snapshot.count -= page.props.len() as u32;
        snapshot.groups -= page.bounds.len() as u32;
        Ok(())
    }

    /// For `FramePacket::props`. Give the material indices in kind order, after
    /// updating the store for this frame.
    pub fn frame(
        &self,
        forced_level: Option<usize>,
        materials: Vec<u32>,
    ) -> Result<FrameProps, Box<dyn Error>> {
        if materials.len() != self.snapshot.kinds().len() {
            return Err("expected one material for each kind of prop".into());
        }
        Ok(FrameProps {
            snapshot: self.snapshot.clone(),
            materials,
            forced_level,
        })
    }
}

/// Only the render thread knows which frame was drawn. Keep no arena alive for this.
#[derive(Default)]
pub(super) struct LastPages {
    world: Weak<World>,
    ids: Vec<usize>,
}

impl LastPages {
    /// `groups` in cull.glsl: the first visible id (including flags), and how many.
    pub fn write(&mut self, snapshot: &Snapshot, groups: &mut [[u32; 2]]) {
        let world = Arc::downgrade(&snapshot.world);
        let same = self.world.ptr_eq(&world);
        let mut at = 0;
        for page in &snapshot.pages {
            let known = same && self.ids.binary_search(&page.id).is_ok();
            let flags = if known { PROP } else { PROP | NEW_PAGE };
            for (i, group) in page.props.chunks(GROUP as usize).enumerate() {
                let first = page.first + GROUP * i as u32;
                groups[at] = [flags | first, group.len() as u32];
                at += 1;
            }
        }
        self.world = world;
        self.ids.clear();
        self.ids.extend(snapshot.pages.iter().map(|page| page.id));
    }
}
