//! Copies of what the GPU wrote, for a check or a capture: a command buffer of copies
//! ([`commands`], [`copy_to_host`], [`copy_image_to_host`]), submitted and waited for
//! with [`submit_and_wait`].

use super::gpu_context::{lock_queue_submit, GpuContext};
use std::error::Error;
use std::sync::Arc;
use vulkano::buffer::{Buffer, BufferContents, BufferCreateInfo, BufferUsage, Subbuffer};
use vulkano::command_buffer::{
    AutoCommandBufferBuilder, CommandBufferUsage, CopyBufferInfo, CopyImageToBufferInfo,
    PrimaryAutoCommandBuffer, PrimaryCommandBufferAbstract,
};
use vulkano::image::Image;
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::sync::GpuFuture;

type Commands = AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>;

/// A command buffer to record copies into, submitted once.
pub fn commands(gpu: &GpuContext) -> Result<Commands, Box<dyn Error>> {
    Ok(AutoCommandBufferBuilder::primary(
        gpu.command_buffer_allocator.clone(),
        gpu.queue.queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )?)
}

/// A buffer of `len` elements that the CPU reads.
fn host_buffer<T: BufferContents>(
    gpu: &GpuContext,
    len: u64,
) -> Result<Subbuffer<[T]>, Box<dyn Error>> {
    Ok(Buffer::new_slice(
        gpu.memory_allocator.clone(),
        BufferCreateInfo {
            usage: BufferUsage::TRANSFER_DST,
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_HOST
                | MemoryTypeFilter::HOST_RANDOM_ACCESS,
            ..Default::default()
        },
        len,
    )?)
}

/// Records a copy of `from`, to read once the commands are done.
pub fn copy_to_host<T: BufferContents>(
    gpu: &GpuContext,
    commands: &mut Commands,
    from: &Subbuffer<[T]>,
) -> Result<Subbuffer<[T]>, Box<dyn Error>> {
    let to = host_buffer(gpu, from.len())?;
    commands.copy_buffer(CopyBufferInfo::buffers(from.clone(), to.clone()))?;
    Ok(to)
}

/// The same for an image: its bytes, row by row.
pub fn copy_image_to_host(
    gpu: &GpuContext,
    commands: &mut Commands,
    from: &Arc<Image>,
) -> Result<Subbuffer<[u8]>, Box<dyn Error>> {
    let [width, height, _] = from.extent();
    let bytes = u64::from(width) * u64::from(height) * from.format().block_size();
    let to = host_buffer(gpu, bytes)?;
    commands.copy_image_to_buffer(CopyImageToBufferInfo::image_buffer(
        from.clone(),
        to.clone(),
    ))?;
    Ok(to)
}

/// Submits the commands and waits until the GPU is done with them.
pub fn submit_and_wait(gpu: &GpuContext, commands: Commands) -> Result<(), Box<dyn Error>> {
    let done = commands.build()?.execute(gpu.queue.clone())?;
    let fence = {
        let _submit_guard = lock_queue_submit();
        done.then_signal_fence_and_flush()?
    };
    fence.wait(None)?;
    Ok(())
}

/// The bytes of a finished image.
pub fn read_back(gpu: &GpuContext, target: &Arc<Image>) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut commands = commands(gpu)?;
    let bytes = copy_image_to_host(gpu, &mut commands, target)?;
    submit_and_wait(gpu, commands)?;
    let bytes = bytes.read()?.to_vec();
    Ok(bytes)
}
