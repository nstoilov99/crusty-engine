//! Every mesh on the GPU: its place in the shared blocks, and the way there.
//!
//! The blocks are memory that only the GPU sees. A new mesh waits in a staging
//! buffer until the render thread draws its next frame ([`GeometryStore::upload`]).
//! The queue is here and not in a frame packet, so a packet that is dropped
//! takes no upload with it.

use super::geometry_pool::{BlockSize, BlockSource, GeometryPool, PoolRange};
use super::gpu_cull::GROUND_PIXELS;
use super::ground_paint::PaintPage;
use super::props::PropData;
use super::shadow_mesh::LEVELS;
use super::Vertex3D;
use crate::engine::rendering::common::gpu_context::lock_queue_submit;
use crate::engine::rendering::common::GpuAllocator;
use game_shared::paint::Texel;
use std::borrow::Cow;
use std::error::Error;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use vulkano::buffer::{Buffer, BufferContents, BufferCreateInfo, BufferUsage, Subbuffer};
use vulkano::command_buffer::allocator::StandardCommandBufferAllocator;
use vulkano::command_buffer::{
    AutoCommandBufferBuilder, CommandBufferExecFuture, CommandBufferUsage, CopyBufferInfoTyped,
    PrimaryAutoCommandBuffer, PrimaryCommandBufferAbstract,
};
use vulkano::device::{DeviceOwned, Queue};
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::sync::future::{FenceSignalFuture, NowFuture};
use vulkano::sync::GpuFuture;
use vulkano::DeviceSize;

/// Vertices and indices of a block: 20 and 8 MiB, as many of each as ground with its levels has.
const BLOCK_SIZE: BlockSize = BlockSize {
    vertices: 1 << 18,
    indices: 1 << 21,
};

pub(super) struct GpuBlocks(Arc<GpuAllocator>);

#[derive(Clone)]
pub(super) struct GeometryBlock {
    vertices: Subbuffer<[Vertex3D]>,
    indices: Subbuffer<[u32]>,
}

impl BlockSource for GpuBlocks {
    type Block = GeometryBlock;
    type Error = Box<dyn Error>;

    fn create(&self, size: BlockSize) -> Result<GeometryBlock, Box<dyn Error>> {
        Ok(GeometryBlock {
            vertices: self.buffer(BufferUsage::VERTEX_BUFFER, size.vertices)?,
            indices: self.buffer(BufferUsage::INDEX_BUFFER, size.indices)?,
        })
    }
}

impl GpuBlocks {
    fn buffer<T: BufferContents>(
        &self,
        usage: BufferUsage,
        len: u32,
    ) -> Result<Subbuffer<[T]>, Box<dyn Error>> {
        let mut usage = usage | BufferUsage::TRANSFER_DST;
        if cfg!(test) {
            // The tests read the blocks back.
            usage |= BufferUsage::TRANSFER_SRC;
        }
        Ok(Buffer::new_slice(
            self.0.clone(),
            BufferCreateInfo {
                usage,
                ..Default::default()
            },
            AllocationCreateInfo {
                memory_type_filter: MemoryTypeFilter::PREFER_DEVICE,
                ..Default::default()
            },
            DeviceSize::from(len),
        )?)
    }
}

/// By what a view chooses the level of a mesh that it draws: the coarsest that is not farther
/// off than it allows, or none for what is too small.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detail {
    /// How far each level is off the whole mesh, in its own metres. Infinite for one that does
    /// not exist.
    pub errors: [f32; LEVELS],
    pub camera: Limits,
    pub cascade: Limits,
}

/// In pixels of the camera, or in texels of a shadow cascade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// How far off a level may be.
    pub off: f32,
    /// What is smaller is not drawn.
    pub least: f32,
}

impl Detail {
    /// Of a mesh that does not bend.
    pub fn of(errors: [f32; LEVELS]) -> Self {
        Self {
            errors,
            camera: Limits {
                off: 1.0,
                least: 2.0,
            },
            cascade: Limits {
                off: 1.0,
                least: 4.0,
            },
        }
    }

    /// Of ground, which the camera draws no farther off than [`GROUND_PIXELS`].
    pub fn of_ground(errors: [f32; LEVELS]) -> Self {
        let mut detail = Self::of(errors);
        detail.camera.off = GROUND_PIXELS;
        detail
    }

    /// With this level wherever it is, or the next finer one that exists, to compare pictures.
    /// A mesh that the camera may only draw whole stays as it is.
    pub fn forced(self, forced: usize) -> Self {
        if self.camera.off == 0.0 {
            return self;
        }
        let error = |level: usize| match level <= forced && self.errors[level].is_finite() {
            true => 0.0,
            false => f32::INFINITY,
        };
        let any_size = |limits: Limits| Limits {
            least: 0.0,
            ..limits
        };
        Self {
            errors: std::array::from_fn(error),
            camera: any_size(self.camera),
            cascade: any_size(self.cascade),
        }
    }
}

/// The triangles of a mesh on the GPU.
///
/// Whoever may still read them holds the `Arc`: the mesh's slot, a frame packet
/// until its frame is done on the GPU, and a preview pass. Their memory is free
/// for another mesh when the last one lets go, and not before.
pub struct MeshGeometry {
    /// The indices of the whole mesh, and after them those of its coarse levels.
    range: PoolRange<GpuBlocks>,
    /// Where each level ends among them. The first is the whole mesh; one that ends
    /// where it begins does not exist.
    level_ends: [u32; LEVELS],
    detail: Detail,
    uploaded: AtomicBool,
}

impl MeshGeometry {
    /// Of the whole mesh.
    pub fn index_count(&self) -> u32 {
        self.level_ends[0]
    }

    pub(crate) fn level_ends(&self) -> [u32; LEVELS] {
        self.level_ends
    }

    /// Which of the block's indices are those of a level. None for one that does not exist.
    pub(super) fn indices(&self, level: usize) -> Range<u32> {
        let first = self.range.first_index;
        let start = if level == 0 {
            0
        } else {
            self.level_ends[level - 1]
        };
        first + start..first + self.level_ends[level]
    }

    pub(crate) fn detail(&self) -> Detail {
        self.detail
    }

    /// The GPU has the mesh. A frame uploads what it draws, so only a pass
    /// submitted outside the render thread, a preview, has to ask
    /// (`MeshPreviewRenderer::render` does).
    pub fn is_uploaded(&self) -> bool {
        self.uploaded.load(Ordering::Acquire)
    }

    pub(super) fn range(&self) -> &PoolRange<GpuBlocks> {
        &self.range
    }

    pub(super) fn bind(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    ) -> Result<(), Box<dyn Error>> {
        let block = &self.range.block;
        builder
            .bind_vertex_buffers(0, block.vertices.clone())?
            .bind_index_buffer(block.indices.clone())?;
        Ok(())
    }

    /// Records a draw of its own, for a preview: a frame draws all meshes of a
    /// block at once (`gpu_cull`).
    pub fn draw(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    ) -> Result<(), Box<dyn Error>> {
        self.bind(builder)?;
        self.draw_bound(builder, 0, 0..1)
    }

    /// The same for a level of a mesh of the block that is bound, once for each instance.
    pub(super) fn draw_bound(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        level: usize,
        instances: Range<u32>,
    ) -> Result<(), Box<dyn Error>> {
        let indices = self.indices(level);
        // SAFETY: the range is inside the bound buffers, and a mesh's indices
        // count from its own first vertex.
        unsafe {
            builder.draw_indexed(
                indices.end - indices.start,
                instances.end - instances.start,
                indices.start,
                self.range.first_vertex as i32,
                instances.start,
            )?;
        }
        Ok(())
    }
}

/// A mesh whose bytes the GPU can already copy, and that has no place in the blocks yet.
/// What takes long is done, so it can be made on any thread, while places are given in an
/// order that does not depend on the threads ([`GeometryStore::place`]).
pub struct StagedMesh {
    vertices: Subbuffer<[Vertex3D]>,
    indices: Subbuffer<[u32]>,
    level_ends: [u32; LEVELS],
    detail: Detail,
}

/// A mesh that waits to be copied. `mesh` is weak: one that is gone by then is
/// not copied, so it cannot overwrite the mesh that got its place.
struct Waiting {
    mesh: Weak<MeshGeometry>,
    vertices: Subbuffer<[Vertex3D]>,
    indices: Subbuffer<[u32]>,
}

/// The same for a page of weights.
struct WaitingPaint {
    page: Weak<PaintPage>,
    copy: CopyBufferInfoTyped<Texel>,
}

type Done = FenceSignalFuture<CommandBufferExecFuture<NowFuture>>;

/// Copies the GPU may still be making, and the meshes whose place they fill.
struct Running {
    done: Done,
    copies: Vec<(Arc<MeshGeometry>, Waiting)>,
    #[allow(dead_code, reason = "nobody else gets the pages before it is done")]
    paint: Vec<Arc<PaintPage>>,
}

#[derive(Default)]
struct Uploads {
    waiting: Vec<Waiting>,
    pages: Vec<CopyBufferInfoTyped<PropData>>,
    paint: Vec<WaitingPaint>,
    running: Vec<Running>,
}

/// The copies go to one queue: the fences, and the rule that later submissions
/// see them ([`submit`]), hold on that queue alone.
pub struct GeometryStore {
    allocator: Arc<GpuAllocator>,
    queue: Arc<Queue>,
    commands: Arc<StandardCommandBufferAllocator>,
    pool: Arc<GeometryPool<GpuBlocks>>,
    uploads: Mutex<Uploads>,
    /// Held by whoever copies, so that another who does finds nothing left that is not on its
    /// way. `uploads` is free meanwhile, or a mesh could get no place for so long.
    copying: Mutex<()>,
}

impl GeometryStore {
    pub(crate) fn new(
        allocator: Arc<GpuAllocator>,
        queue: Arc<Queue>,
        commands: Arc<StandardCommandBufferAllocator>,
    ) -> Self {
        Self {
            pool: GeometryPool::new(GpuBlocks(allocator.clone()), BLOCK_SIZE),
            allocator,
            queue,
            commands,
            uploads: Mutex::default(),
            copying: Mutex::default(),
        }
    }

    /// [`stage`](Self::stage) and [`place`](Self::place) in one, for a mesh without levels.
    pub fn add(
        &self,
        vertices: &[Vertex3D],
        indices: &[u32],
    ) -> Result<Arc<MeshGeometry>, Box<dyn Error>> {
        self.place(self.stage(
            vertices,
            indices,
            &Default::default(),
            Detail::of([0.0; LEVELS]),
        )?)
    }

    /// Readies a mesh, with the triangles of its coarse levels over the same vertices. One
    /// without any does not exist.
    pub fn stage(
        &self,
        vertices: &[Vertex3D],
        indices: &[u32],
        coarse: &[Vec<u32>; LEVELS - 1],
        mut detail: Detail,
    ) -> Result<StagedMesh, Box<dyn Error>> {
        if vertices.is_empty() || indices.is_empty() {
            return Err("a mesh without triangles".into());
        }
        let mut all = indices.iter().chain(coarse.iter().flatten());
        if all.any(|&i| i as usize >= vertices.len()) {
            return Err("a mesh whose triangles name vertices that it does not have".into());
        }
        let mut level_ends = [u32::try_from(indices.len())?; LEVELS];
        for (i, level) in coarse.iter().enumerate() {
            level_ends[i + 1] = level_ends[i] + u32::try_from(level.len())?;
            if level.is_empty() {
                detail.errors[i + 1] = f32::INFINITY;
            }
        }
        let mut indices = Cow::Borrowed(indices);
        if coarse.iter().any(|level| !level.is_empty()) {
            indices.to_mut().extend(coarse.iter().flatten());
        }
        Ok(StagedMesh {
            vertices: self.buffer(vertices)?,
            indices: self.buffer(&indices)?,
            level_ends,
            detail,
        })
    }

    /// Gives a mesh its place. The next frame that is drawn copies it there.
    pub fn place(&self, staged: StagedMesh) -> Result<Arc<MeshGeometry>, Box<dyn Error>> {
        let StagedMesh {
            vertices,
            indices,
            level_ends,
            detail,
        } = staged;
        let vertex_count = u32::try_from(vertices.len())?;
        let mesh = Arc::new(MeshGeometry {
            range: self.pool.allocate(vertex_count, level_ends[LEVELS - 1])?,
            level_ends,
            detail,
            uploaded: AtomicBool::new(false),
        });
        self.lock().waiting.push(Waiting {
            mesh: Arc::downgrade(&mesh),
            vertices,
            indices,
        });
        Ok(mesh)
    }

    pub(super) fn prop_buffer(&self, len: u32) -> Result<Subbuffer<[PropData]>, Box<dyn Error>> {
        self.storage_buffer(len, "the world's props")
    }

    pub(super) fn paint_buffer(&self, len: u32) -> Result<Subbuffer<[Texel]>, Box<dyn Error>> {
        self.storage_buffer(len, "the paint of the ground")
    }

    fn storage_buffer<T: BufferContents>(
        &self,
        len: u32,
        what: &str,
    ) -> Result<Subbuffer<[T]>, Box<dyn Error>> {
        let limit = self
            .queue
            .device()
            .physical_device()
            .properties()
            .max_storage_buffer_range;
        if u64::from(len) * size_of::<T>() as u64 > u64::from(limit) {
            return Err(format!("{what} exceeds the GPU's storage buffer range").into());
        }
        GpuBlocks(self.allocator.clone()).buffer(BufferUsage::STORAGE_BUFFER, len)
    }

    pub(super) fn queue_props(&self, copy: CopyBufferInfoTyped<PropData>) {
        self.lock().pages.push(copy);
    }

    pub(super) fn queue_paint(&self, page: &Arc<PaintPage>, copy: CopyBufferInfoTyped<Texel>) {
        let page = Arc::downgrade(page);
        self.lock().paint.push(WaitingPaint { page, copy });
    }

    pub(super) fn buffer<T: BufferContents + Copy>(
        &self,
        data: &[T],
    ) -> Result<Subbuffer<[T]>, Box<dyn Error>> {
        Ok(Buffer::from_iter(
            self.allocator.clone(),
            BufferCreateInfo {
                usage: BufferUsage::TRANSFER_SRC,
                ..Default::default()
            },
            AllocationCreateInfo {
                memory_type_filter: MemoryTypeFilter::PREFER_HOST
                    | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
                ..Default::default()
            },
            data.iter().copied(),
        )?)
    }

    /// Copies the meshes and pages that wait. The render thread calls it before it
    /// submits a frame, which may then draw every mesh its packet holds. After
    /// an error they still wait.
    pub fn upload(&self) -> Result<(), Box<dyn Error>> {
        let _copying = self.copying.lock().unwrap_or_else(PoisonError::into_inner);
        self.finish_uploads();
        let (waiting, pages, paint) = {
            let mut uploads = self.lock();
            (
                std::mem::take(&mut uploads.waiting),
                std::mem::take(&mut uploads.pages),
                std::mem::take(&mut uploads.paint),
            )
        };
        let copies: Vec<(Arc<MeshGeometry>, Waiting)> = waiting
            .into_iter()
            .filter_map(|waiting| Some((waiting.mesh.upgrade()?, waiting)))
            .collect();
        let paint = paint.into_iter();
        let paint: Vec<(Arc<PaintPage>, WaitingPaint)> = paint
            .filter_map(|waiting| Some((waiting.page.upgrade()?, waiting)))
            .collect();
        if copies.is_empty() && pages.is_empty() && paint.is_empty() {
            return Ok(());
        }
        match submit(&copies, &pages, &paint, &self.queue, self.commands.clone()) {
            Ok(done) => {
                let paint = paint.into_iter().map(|(page, _)| page).collect();
                let running = Running {
                    done,
                    copies,
                    paint,
                };
                self.lock().running.push(running);
                Ok(())
            }
            Err(e) => {
                let mut uploads = self.lock();
                uploads.pages.extend(pages);
                let paint = paint.into_iter().map(|(_, waiting)| waiting);
                uploads.paint.extend(paint);
                uploads
                    .waiting
                    .extend(copies.into_iter().map(|(_, waiting)| waiting));
                Err(e)
            }
        }
    }

    /// Lets go of the staging memory of the copies the GPU has finished.
    fn finish_uploads(&self) {
        self.lock().running.retain(|running| {
            // One that cannot be asked may still be running.
            let done = matches!(running.done.is_signaled(), Ok(true));
            if done {
                for (mesh, _) in &running.copies {
                    mesh.uploaded.store(true, Ordering::Release);
                }
            }
            !done
        });
    }

    fn lock(&self) -> MutexGuard<'_, Uploads> {
        self.uploads.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Records and submits the copies. Frames and previews that are submitted later
/// see them: the first use of a buffer range in a primary command buffer gets
/// a barrier from all stages and accesses to all stages and accesses, recorded
/// before the first command (vulkano 0.35.2, `command_buffer/auto/builder.rs`,
/// `AutoSyncState::add_buffer`, the `resource_uses.is_empty()` arm; a draw
/// reports its vertex and index buffers there through `add_resources`). That
/// is a memory dependency on this submission, not only submission order.
fn submit(
    copies: &[(Arc<MeshGeometry>, Waiting)],
    pages: &[CopyBufferInfoTyped<PropData>],
    paint: &[(Arc<PaintPage>, WaitingPaint)],
    queue: &Arc<Queue>,
    allocator: Arc<StandardCommandBufferAllocator>,
) -> Result<Done, Box<dyn Error>> {
    let mut commands = AutoCommandBufferBuilder::primary(
        allocator,
        queue.queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )?;
    for (mesh, waiting) in copies {
        let range = &mesh.range;
        commands
            .copy_buffer(CopyBufferInfoTyped::buffers(
                waiting.vertices.clone(),
                range
                    .block
                    .vertices
                    .clone()
                    .slice(part(range.first_vertex, range.vertex_count)),
            ))?
            .copy_buffer(CopyBufferInfoTyped::buffers(
                waiting.indices.clone(),
                range
                    .block
                    .indices
                    .clone()
                    .slice(part(range.first_index, range.allocated_indices)),
            ))?;
    }
    // The command buffer holds both buffers until its fence signals.
    for page in pages {
        commands.copy_buffer(page.clone())?;
    }
    for (_, waiting) in paint {
        commands.copy_buffer(waiting.copy.clone())?;
    }
    let commands = commands.build()?;
    let _submit_guard = lock_queue_submit();
    let done = commands
        .execute(queue.clone())?
        .then_signal_fence_and_flush()?;
    // SAFETY: flushed above. As after every frame's flush, vulkano is to let
    // later submissions use the blocks while this one runs.
    unsafe { done.signal_finished() };
    Ok(done)
}

fn part(first: u32, count: u32) -> std::ops::Range<DeviceSize> {
    DeviceSize::from(first)..DeviceSize::from(first) + DeviceSize::from(count)
}

#[cfg(test)]
impl GeometryStore {
    /// Uploads what waits, and waits for the GPU.
    pub(crate) fn upload_all(&self) {
        self.upload().expect("upload");
        for running in &self.lock().running {
            let time = std::time::Duration::from_secs(60);
            running.done.wait(Some(time)).expect("done");
        }
        self.finish_uploads();
    }

    /// The mesh's part of its block, read back from the GPU.
    pub(crate) fn read_back(&self, mesh: &MeshGeometry) -> (Vec<Vertex3D>, Vec<u32>) {
        fn target<T: BufferContents>(store: &GeometryStore, len: u32) -> Subbuffer<[T]> {
            Buffer::new_slice(
                store.allocator.clone(),
                BufferCreateInfo {
                    usage: BufferUsage::TRANSFER_DST,
                    ..Default::default()
                },
                AllocationCreateInfo {
                    memory_type_filter: MemoryTypeFilter::HOST_RANDOM_ACCESS,
                    ..Default::default()
                },
                DeviceSize::from(len),
            )
            .expect("buffer")
        }
        let range = &mesh.range;
        let vertices = target::<Vertex3D>(self, range.vertex_count);
        let indices = target::<u32>(self, range.allocated_indices);
        let mut commands = AutoCommandBufferBuilder::primary(
            self.commands.clone(),
            self.queue.queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )
        .expect("commands");
        let from = &range.block;
        commands
            .copy_buffer(CopyBufferInfoTyped::buffers(
                from.vertices
                    .clone()
                    .slice(part(range.first_vertex, range.vertex_count)),
                vertices.clone(),
            ))
            .expect("copy")
            .copy_buffer(CopyBufferInfoTyped::buffers(
                from.indices
                    .clone()
                    .slice(part(range.first_index, range.allocated_indices)),
                indices.clone(),
            ))
            .expect("copy");
        let fence = {
            let _submit_guard = lock_queue_submit();
            commands
                .build()
                .expect("built")
                .execute(self.queue.clone())
                .expect("executed")
                .then_signal_fence_and_flush()
                .expect("submitted")
        };
        fence.wait(None).expect("done");
        let vertices = vertices.read().expect("vertices").to_vec();
        let indices = indices.read().expect("indices").to_vec();
        (vertices, indices)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rendering::common::gpu_context::GpuContext;

    /// A mesh whose vertices and indices say whose they are.
    fn data(id: u32, vertices: u32, indices: u32) -> (Vec<Vertex3D>, Vec<u32>) {
        let vertex = |i| Vertex3D {
            position: [id as f32, i as f32, 0.0],
            ..Default::default()
        };
        let index = |i| (id * 3 + i) % vertices;
        (
            (0..vertices).map(vertex).collect(),
            (0..indices).map(index).collect(),
        )
    }

    fn add(gpu: &GpuContext, id: u32, vertices: u32, indices: u32) -> Arc<MeshGeometry> {
        let (vertices, indices) = data(id, vertices, indices);
        gpu.geometry.add(&vertices, &indices).expect("a mesh")
    }

    fn assert_holds(gpu: &GpuContext, mesh: &MeshGeometry, id: u32) {
        let expected = data(id, mesh.range.vertex_count, mesh.range.allocated_indices);
        let is = gpu.geometry.read_back(mesh);
        let positions = |it: &[Vertex3D]| it.iter().map(|v| v.position).collect::<Vec<_>>();
        let same = positions(&is.0) == positions(&expected.0) && is.1 == expected.1;
        assert!(same, "mesh {id}");
    }

    #[test]
    fn a_triangle_without_its_vertices_is_refused() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let add = |indices: &[u32]| gpu.geometry.add(&[Vertex3D::default(); 3], indices);
        assert!(add(&[0, 1, 2]).is_ok());
        assert!(add(&[0, 1, 3]).is_err());
    }

    #[test]
    fn meshes_arrive_side_by_side_in_one_block() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let meshes = [add(&gpu, 1, 30, 90), add(&gpu, 2, 500, 700)];
        assert!(!meshes[0].is_uploaded());
        gpu.geometry.upload_all();
        let late = add(&gpu, 3, 7, 9);
        gpu.geometry.upload_all();
        for (mesh, id) in meshes.iter().chain([&late]).zip(1..) {
            assert!(mesh.is_uploaded());
            assert_eq!(mesh.range.block_number, 0);
            assert_holds(&gpu, mesh, id);
        }
    }

    /// A mesh is unloaded before a frame uploaded it, and another one gets its
    /// place: only the second one is copied.
    #[test]
    fn a_mesh_that_is_gone_is_not_copied_over_the_next_one() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let keep = add(&gpu, 1, 10, 10);
        let gone = add(&gpu, 2, 200, 300);
        let place = gone.range.first_vertex;
        drop(gone);
        let next = add(&gpu, 3, 20, 30);
        assert_eq!(next.range.first_vertex, place);
        gpu.geometry.upload_all();
        assert_holds(&gpu, &keep, 1);
        assert_holds(&gpu, &next, 3);
    }

    /// Staging memory, and the place of a mesh that is dropped while the GPU
    /// still copies it, are held until the copy is done.
    #[test]
    fn a_running_copy_holds_what_it_uses() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let before = gpu.memory_allocator.live_bytes();
        let mesh = add(&gpu, 1, 100, 100);
        gpu.geometry.upload().expect("upload");
        drop(mesh);
        assert_eq!(gpu.geometry.pool.block_count(), 1);
        gpu.geometry.upload_all();
        assert_eq!(gpu.geometry.pool.block_count(), 0);
        assert_eq!(gpu.memory_allocator.live_bytes(), before);
    }
}
