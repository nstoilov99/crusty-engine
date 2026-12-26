//! Every mesh on the GPU: its place in the shared blocks, and the way there.
//!
//! The blocks are memory that only the GPU sees. A new mesh waits in a staging
//! buffer until the render thread draws its next frame ([`GeometryStore::upload`]).
//! The queue is here and not in a frame packet, so a packet that is dropped
//! takes no upload with it.

use super::geometry_pool::{BlockSource, GeometryPool, PoolRange};
use super::Vertex3D;
use crate::engine::rendering::common::gpu_context::lock_queue_submit;
use crate::engine::rendering::common::GpuAllocator;
use std::error::Error;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use vulkano::buffer::{Buffer, BufferContents, BufferCreateInfo, BufferUsage, Subbuffer};
use vulkano::command_buffer::allocator::CommandBufferAllocator;
use vulkano::command_buffer::{
    AutoCommandBufferBuilder, CommandBuffer, CommandBufferBeginInfo, CommandBufferLevel,
    CommandBufferUsage, CopyBufferInfoTyped, PrimaryAutoCommandBuffer, RecordingCommandBuffer,
};
use vulkano::device::{DeviceOwned, Queue};
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::sync::fence::{Fence, FenceCreateInfo};
use vulkano::sync::{AccessFlags, DependencyInfo, MemoryBarrier, PipelineStages};
use vulkano::{DeviceSize, VulkanError, VulkanObject};

/// Vertices and indices of a block: 20 and 4 MiB.
const BLOCK_SIZE: [u32; 2] = [1 << 18, 1 << 20];

pub struct GpuBlocks(Arc<GpuAllocator>);

#[derive(Clone)]
pub struct GeometryBlock {
    vertices: Subbuffer<[Vertex3D]>,
    indices: Subbuffer<[u32]>,
}

impl BlockSource for GpuBlocks {
    type Block = GeometryBlock;
    type Error = Box<dyn Error>;

    fn create(&self, vertices: u32, indices: u32) -> Result<GeometryBlock, Box<dyn Error>> {
        Ok(GeometryBlock {
            vertices: self.buffer(BufferUsage::VERTEX_BUFFER, vertices)?,
            indices: self.buffer(BufferUsage::INDEX_BUFFER, indices)?,
        })
    }
}

impl GpuBlocks {
    fn buffer<T: BufferContents>(
        &self,
        usage: BufferUsage,
        len: u32,
    ) -> Result<Subbuffer<[T]>, Box<dyn Error>> {
        let usage = usage | BufferUsage::TRANSFER_DST;
        // The tests read the blocks back.
        let usage = usage | BufferUsage::TRANSFER_SRC;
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

/// The triangles of a mesh on the GPU.
///
/// Whoever may still read them holds the `Arc`: the mesh's slot, a frame packet
/// until its frame is done on the GPU, and a preview pass. Their memory is free
/// for another mesh when the last one lets go, and not before.
pub struct MeshGeometry {
    range: PoolRange<GpuBlocks>,
    uploaded: AtomicBool,
}

impl MeshGeometry {
    pub fn index_count(&self) -> u32 {
        self.range.index_count
    }

    /// The GPU has the mesh. A preview asks, because it may be submitted before
    /// the frame that uploads it; a frame uploads what it draws.
    pub fn is_uploaded(&self) -> bool {
        self.uploaded.load(Ordering::Acquire)
    }

    /// Records the draw. `bound` is the block that `builder` has bound, `None`
    /// at the start of a pass.
    pub fn draw(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        bound: &mut Option<u32>,
        instance_count: u32,
        first_instance: u32,
    ) -> Result<(), Box<dyn Error>> {
        let range = &self.range;
        if bound.replace(range.block_number) != Some(range.block_number) {
            builder
                .bind_vertex_buffers(0, range.block.vertices.clone())?
                .bind_index_buffer(range.block.indices.clone())?;
        }
        // SAFETY: the range is inside the bound buffers, and a mesh's indices
        // count from its own first vertex.
        unsafe {
            builder.draw_indexed(
                range.index_count,
                instance_count,
                range.first_index,
                range.first_vertex as i32,
                first_instance,
            )?;
        }
        Ok(())
    }
}

/// A mesh that waits to be copied. `mesh` is weak: one that is gone by then is
/// not copied, so it cannot overwrite the mesh that got its place.
struct Waiting {
    mesh: Weak<MeshGeometry>,
    vertices: Subbuffer<[Vertex3D]>,
    indices: Subbuffer<[u32]>,
}

/// Copies the GPU may still be making. Holds what they read and write.
struct Running {
    done: Fence,
    copies: Vec<(Arc<MeshGeometry>, Waiting)>,
    _commands: CommandBuffer,
}

#[derive(Default)]
struct Uploads {
    waiting: Vec<Waiting>,
    running: Vec<Running>,
}

pub struct GeometryStore {
    allocator: Arc<GpuAllocator>,
    pool: Arc<GeometryPool<GpuBlocks>>,
    uploads: Mutex<Uploads>,
}

impl GeometryStore {
    pub fn new(allocator: Arc<GpuAllocator>) -> Self {
        Self {
            pool: GeometryPool::new(GpuBlocks(allocator.clone()), BLOCK_SIZE),
            allocator,
            uploads: Mutex::default(),
        }
    }

    /// Gives a mesh its place. The next frame that is drawn copies it there.
    pub fn add(
        &self,
        vertices: &[Vertex3D],
        indices: &[u32],
    ) -> Result<Arc<MeshGeometry>, Box<dyn Error>> {
        if vertices.is_empty() || indices.is_empty() {
            return Err("a mesh without triangles".into());
        }
        let vertex_count = u32::try_from(vertices.len())?;
        let index_count = u32::try_from(indices.len())?;
        let staged_vertices = self.stage(vertices)?;
        let staged_indices = self.stage(indices)?;
        let mesh = Arc::new(MeshGeometry {
            range: self.pool.allocate(vertex_count, index_count)?,
            uploaded: AtomicBool::new(false),
        });
        self.lock().waiting.push(Waiting {
            mesh: Arc::downgrade(&mesh),
            vertices: staged_vertices,
            indices: staged_indices,
        });
        Ok(mesh)
    }

    fn stage<T: BufferContents + Copy>(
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

    /// Copies the meshes that wait. The render thread calls it before it
    /// submits a frame, which may then draw every mesh its packet holds. After
    /// an error they still wait.
    pub fn upload(
        &self,
        queue: &Arc<Queue>,
        commands: Arc<dyn CommandBufferAllocator>,
    ) -> Result<(), Box<dyn Error>> {
        self.finish_uploads()?;
        let mut uploads = self.lock();
        let copies: Vec<(Arc<MeshGeometry>, Waiting)> = std::mem::take(&mut uploads.waiting)
            .into_iter()
            .filter_map(|waiting| Some((waiting.mesh.upgrade()?, waiting)))
            .collect();
        if copies.is_empty() {
            return Ok(());
        }
        match submit(&copies, queue, commands) {
            Ok((done, commands)) => {
                uploads.running.push(Running {
                    done,
                    copies,
                    _commands: commands,
                });
                Ok(())
            }
            Err(e) => {
                uploads
                    .waiting
                    .extend(copies.into_iter().map(|(_, waiting)| waiting));
                Err(e)
            }
        }
    }

    /// Lets go of the staging memory of the copies the GPU has finished.
    pub fn finish_uploads(&self) -> Result<(), Box<dyn Error>> {
        let mut uploads = self.lock();
        let mut still_running = Vec::new();
        for running in std::mem::take(&mut uploads.running) {
            if running.done.is_signaled()? {
                for (mesh, _) in &running.copies {
                    mesh.uploaded.store(true, Ordering::Release);
                }
            } else {
                still_running.push(running);
            }
        }
        uploads.running = still_running;
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, Uploads> {
        self.uploads.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Records and submits the copies.
///
/// Not through vulkano's `AutoCommandBufferBuilder`: it would make a mesh
/// visible only to draws in the same command buffer. A mesh that is culled in
/// the frame that uploads it is first drawn by a later one, and vulkano does
/// not connect the two, because the render thread declares each frame finished
/// right after its flush. The barrier here covers everything submitted later.
fn submit(
    copies: &[(Arc<MeshGeometry>, Waiting)],
    queue: &Arc<Queue>,
    allocator: Arc<dyn CommandBufferAllocator>,
) -> Result<(Fence, CommandBuffer), Box<dyn Error>> {
    let mut commands = RecordingCommandBuffer::new(
        allocator,
        queue.queue_family_index(),
        CommandBufferLevel::Primary,
        CommandBufferBeginInfo {
            usage: CommandBufferUsage::OneTimeSubmit,
            ..Default::default()
        },
    )?;
    for (mesh, waiting) in copies {
        let range = &mesh.range;
        let vertices = range
            .block
            .vertices
            .clone()
            .slice(part(range.first_vertex, range.vertex_count));
        let indices = range
            .block
            .indices
            .clone()
            .slice(part(range.first_index, range.index_count));
        // SAFETY: nobody reads the range before the barrier below, because the
        // last reader of the mesh that had it before let go of it; the ranges
        // of two meshes do not overlap.
        unsafe {
            commands.copy_buffer(
                &CopyBufferInfoTyped::buffers(waiting.vertices.clone(), vertices).into(),
            )?;
            commands.copy_buffer(
                &CopyBufferInfoTyped::buffers(waiting.indices.clone(), indices).into(),
            )?;
        }
    }
    let written = MemoryBarrier {
        src_stages: PipelineStages::ALL_TRANSFER,
        src_access: AccessFlags::TRANSFER_WRITE,
        dst_stages: PipelineStages::VERTEX_INPUT,
        dst_access: AccessFlags::VERTEX_ATTRIBUTE_READ | AccessFlags::INDEX_READ,
        ..Default::default()
    };
    // SAFETY: a barrier has no requirement beyond what vulkano checks here.
    let commands = unsafe {
        commands.pipeline_barrier(&DependencyInfo {
            memory_barriers: [written].into_iter().collect(),
            ..Default::default()
        })?;
        commands.end()?
    };
    let done = Fence::new(queue.device().clone(), FenceCreateInfo::default())?;
    let handles = [commands.handle()];
    let info = ash::vk::SubmitInfo::default().command_buffers(&handles);
    let fns = queue.device().fns();
    let _submit_guard = lock_queue_submit();
    // vulkano submits only what its builder made. SAFETY: `with` locks the
    // queue, and `Running` keeps the command buffer, the staging memory and the
    // ranges until the fence signals.
    queue
        .with(|_locked| unsafe { (fns.v1_0.queue_submit)(queue.handle(), 1, &info, done.handle()) })
        .result()
        .map_err(VulkanError::from)?;
    Ok((done, commands))
}

fn part(first: u32, count: u32) -> std::ops::Range<DeviceSize> {
    DeviceSize::from(first)..DeviceSize::from(first) + DeviceSize::from(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rendering::common::gpu_context::GpuContext;
    use std::time::Duration;

    /// A mesh whose vertices and indices say whose they are.
    fn data(id: u32, vertices: u32, indices: u32) -> (Vec<Vertex3D>, Vec<u32>) {
        let vertex = |i| Vertex3D {
            position: [id as f32, i as f32, 0.0],
            ..Default::default()
        };
        let index = |i| id * 1000 + i;
        (
            (0..vertices).map(vertex).collect(),
            (0..indices).map(index).collect(),
        )
    }

    fn add(gpu: &GpuContext, id: u32, vertices: u32, indices: u32) -> Arc<MeshGeometry> {
        let (vertices, indices) = data(id, vertices, indices);
        gpu.geometry.add(&vertices, &indices).expect("a mesh")
    }

    /// Uploads what waits, and waits for the GPU.
    fn upload(gpu: &GpuContext) {
        gpu.geometry
            .upload(&gpu.queue, gpu.command_buffer_allocator.clone())
            .expect("upload");
        for running in &gpu.geometry.lock().running {
            running
                .done
                .wait(Some(Duration::from_secs(60)))
                .expect("done");
        }
        gpu.geometry.finish_uploads().expect("finished");
    }

    /// The mesh's part of its block, read back from the GPU.
    fn read_back(gpu: &GpuContext, mesh: &MeshGeometry) -> (Vec<[f32; 3]>, Vec<u32>) {
        use vulkano::command_buffer::PrimaryCommandBufferAbstract;
        use vulkano::sync::GpuFuture;

        fn target<T: BufferContents>(gpu: &GpuContext, len: u32) -> Subbuffer<[T]> {
            Buffer::new_slice(
                gpu.memory_allocator.clone(),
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
        let vertices = target::<Vertex3D>(gpu, range.vertex_count);
        let indices = target::<u32>(gpu, range.index_count);
        let mut commands = AutoCommandBufferBuilder::primary(
            gpu.command_buffer_allocator.clone(),
            gpu.queue.queue_family_index(),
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
                    .slice(part(range.first_index, range.index_count)),
                indices.clone(),
            ))
            .expect("copy");
        let fence = {
            let _submit_guard = lock_queue_submit();
            commands
                .build()
                .expect("built")
                .execute(gpu.queue.clone())
                .expect("executed")
                .then_signal_fence_and_flush()
                .expect("submitted")
        };
        fence.wait(None).expect("done");
        let positions = vertices.read().expect("vertices");
        let indices = indices.read().expect("indices").to_vec();
        (positions.iter().map(|v| v.position).collect(), indices)
    }

    fn assert_holds(gpu: &GpuContext, mesh: &MeshGeometry, id: u32) {
        let (vertices, indices) = data(id, mesh.range.vertex_count, mesh.range.index_count);
        let positions: Vec<_> = vertices.iter().map(|v| v.position).collect();
        assert!(read_back(gpu, mesh) == (positions, indices), "mesh {id}");
    }

    #[test]
    fn meshes_arrive_side_by_side_in_one_block() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let meshes = [add(&gpu, 1, 30, 90), add(&gpu, 2, 500, 700)];
        assert!(!meshes[0].is_uploaded());
        upload(&gpu);
        let late = add(&gpu, 3, 7, 9);
        upload(&gpu);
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
        upload(&gpu);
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
        gpu.geometry
            .upload(&gpu.queue, gpu.command_buffer_allocator.clone())
            .expect("upload");
        drop(mesh);
        assert_eq!(gpu.geometry.pool.block_count(), 1);
        upload(&gpu);
        assert_eq!(gpu.geometry.pool.block_count(), 0);
        assert_eq!(gpu.memory_allocator.live_bytes(), before);
    }
}
