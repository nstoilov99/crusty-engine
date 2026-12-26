//! Shared GPU context for cross-thread Vulkan resource access.
//!
//! `GpuContext` holds the core Vulkan objects that are needed by both
//! the main thread and the render thread. The device, queue and allocators
//! are `Arc`-wrapped and `caps` is plain data, so the struct is `Send + Sync`.

use crate::engine::core::{DeviceCaps, LogicalDeviceContext};
use crate::engine::rendering::common::GpuAllocator;
use crate::engine::rendering::rendering_3d::GeometryStore;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use vulkano::command_buffer::allocator::StandardCommandBufferAllocator;
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::device::{Device, Queue};
use vulkano::swapchain::{PresentFuture, SwapchainPresentInfo};
use vulkano::sync::future::FenceSignalFuture;
use vulkano::sync::GpuFuture;
use vulkano::{Validated, VulkanError};

/// Serializes every queue-submitting call (`flush()` /
/// `then_signal_fence_and_flush()`) across threads.
///
/// vulkano 0.35's `queue_submit` locks per-resource state mutexes in
/// command-buffer iteration order (`States::from_submit_infos`). Two threads
/// flushing concurrently with overlapping resources (glyph atlas, mesh
/// buffers, viewport images) can acquire those mutexes in opposite orders and
/// deadlock permanently — observed between the render thread and a crusty
/// float window pumped from an OS modal resize loop. Hold this guard around
/// the whole flush/present expression; do NOT hold it across fence waits.
static QUEUE_SUBMIT_LOCK: Mutex<()> = Mutex::new(());

pub fn lock_queue_submit() -> MutexGuard<'static, ()> {
    QUEUE_SUBMIT_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Presents after `future` and returns the fence to wait on. `_submit` is the
/// guard from [`lock_queue_submit`]: this submits to the queue twice.
///
/// The present is flushed before the fence is attached. With
/// `then_swapchain_present(..).then_signal_fence_and_flush()`, vulkano 0.35
/// does not record that a present was sent when the driver rejects it, and
/// sends it again from each of the two futures it then drops. The image is no
/// longer acquired by then, which is a validation error. `crusty-gui`, which
/// does not depend on the engine, does the same in its `WindowRenderer`.
pub fn present<F: GpuFuture>(
    _submit: &MutexGuard<'static, ()>,
    future: F,
    queue: Arc<Queue>,
    info: SwapchainPresentInfo,
) -> Result<FenceSignalFuture<PresentFuture<F>>, Validated<VulkanError>> {
    let present = future.then_swapchain_present(queue, info);
    present.flush()?;
    present.then_signal_fence_and_flush()
}

/// A presented frame the GPU may still be drawing, and what must stay alive
/// until then: vulkano keeps the buffers of a command buffer alive, but it does
/// not know our meshes. Dropped without a wait, the fence goes first and waits
/// itself.
pub struct InFlight<T> {
    fence: FenceSignalFuture<PresentFuture<Box<dyn GpuFuture>>>,
    held: T,
}

impl<T> InFlight<T> {
    /// `fence` is what [`present`] returned.
    pub fn new(fence: FenceSignalFuture<PresentFuture<Box<dyn GpuFuture>>>, held: T) -> Self {
        Self { fence, held }
    }

    /// Blocks until the GPU is done. An error after `timeout`, but not before
    /// the queue is idle: vulkano gives the frame up and waits for that.
    pub fn wait(&self, timeout: Option<Duration>) -> Result<(), Validated<VulkanError>> {
        self.fence.wait(timeout)
    }

    /// Only to look at: it goes when this does.
    pub fn held(&self) -> &T {
        &self.held
    }
}

pub struct GpuContext {
    /// What the device offers beyond what the engine requires.
    pub caps: DeviceCaps,
    pub device: Arc<Device>,
    pub queue: Arc<Queue>,
    pub memory_allocator: Arc<GpuAllocator>,
    /// Every mesh on the GPU. The main thread adds them, the render thread
    /// uploads them.
    pub geometry: Arc<GeometryStore>,
    pub command_buffer_allocator: Arc<StandardCommandBufferAllocator>,
    pub descriptor_set_allocator: Arc<StandardDescriptorSetAllocator>,
}

impl GpuContext {
    /// The allocators and the geometry store of `context`'s device. The store
    /// gets the same queue and command buffer allocator as the frames: its
    /// ordering guarantee holds on that queue alone.
    pub fn new(context: LogicalDeviceContext) -> Self {
        let LogicalDeviceContext {
            device,
            queue,
            caps,
        } = context;
        let memory_allocator = Arc::new(GpuAllocator::new_default(device.clone()));
        let command_buffer_allocator = Arc::new(StandardCommandBufferAllocator::new(
            device.clone(),
            Default::default(),
        ));
        Self {
            caps,
            geometry: Arc::new(GeometryStore::new(
                memory_allocator.clone(),
                queue.clone(),
                command_buffer_allocator.clone(),
            )),
            queue,
            memory_allocator,
            command_buffer_allocator,
            descriptor_set_allocator: Arc::new(StandardDescriptorSetAllocator::new(
                device.clone(),
                Default::default(),
            )),
            device,
        }
    }
}

#[cfg(test)]
impl GpuContext {
    /// A device with no surface and no swapchain, as a headless run has.
    /// `None`, with the reason printed, on a host that cannot make one.
    pub(crate) fn for_tests() -> Option<Arc<Self>> {
        Self::try_for_tests()
            .inspect_err(|e| eprintln!("skipping: {e}"))
            .ok()
    }

    fn try_for_tests() -> Result<Arc<Self>, Box<dyn std::error::Error>> {
        use crate::engine::core::{
            create_logical_device, select_physical_device, InstanceOptions, VulkanContext,
        };

        let vulkan = VulkanContext::new(
            "engine test",
            InstanceOptions {
                headless: true,
                validate: false,
            },
        )?;
        let physical_device = select_physical_device(vulkan.instance.clone(), None)?;
        Ok(Arc::new(Self::new(create_logical_device(
            physical_device,
            None,
        )?)))
    }
}
