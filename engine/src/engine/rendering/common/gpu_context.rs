//! Shared GPU context for cross-thread Vulkan resource access.
//!
//! `GpuContext` holds the core Vulkan objects that are needed by both
//! the main thread and the render thread. The device, queue and allocators
//! are `Arc`-wrapped and `caps` is plain data, so the struct is `Send + Sync`.

use crate::engine::assets::texture::TextureUploads;
use crate::engine::core::{DeviceCaps, LogicalDeviceContext};
use crate::engine::rendering::common::GpuAllocator;
use crate::engine::rendering::rendering_3d::GeometryStore;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use vulkano::command_buffer::allocator::StandardCommandBufferAllocator;
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::device::{Device, Queue};
use vulkano::swapchain::{PresentFuture, SwapchainPresentInfo};
use vulkano::sync::future::{FenceSignalFuture, SemaphoreSignalFuture, SubmitAnyBuilder};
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

/// The semaphores of a window's presents, by the swapchain image presented. One
/// may signal again only once its present is over, and nothing says that before
/// its image is acquired once more: it is kept until the image's next present.
#[derive(Default)]
pub struct Presents(HashMap<u32, SubmitAnyBuilder>);

impl Presents {
    /// Presents after `future` and returns the fence to wait on. `_submit` is the
    /// guard from [`lock_queue_submit`]: this submits to the queue three times.
    ///
    /// The present waits for a semaphore, which signals once all that was
    /// submitted before it is done. Without one, which is what vulkano 0.35 does
    /// if not told, the screen may read an image that is still being drawn.
    ///
    /// The present is flushed before the fence is attached. With
    /// `then_swapchain_present(..).then_signal_fence_and_flush()`, vulkano 0.35
    /// does not record that a present was sent when the driver rejects it, and
    /// sends it again from each of the two futures it then drops. The image is no
    /// longer acquired by then, which is a validation error.
    ///
    /// `crusty-gui` does not depend on the engine: `WindowRenderer::present` in
    /// `crates/crusty-gui/src/window/mod.rs` does the same, both the semaphore
    /// and the flush. Change both together.
    pub fn present(
        &mut self,
        _submit: &MutexGuard<'static, ()>,
        future: Box<dyn GpuFuture>,
        queue: Arc<Queue>,
        info: SwapchainPresentInfo,
    ) -> Result<PresentFence, Validated<VulkanError>> {
        let future = future.then_signal_semaphore_and_flush()?;
        // SAFETY: flushed, so this submits nothing and gives the semaphore.
        let semaphore = unsafe { future.build_submission() }?;
        self.0.insert(info.image_index, semaphore);
        let present = future.then_swapchain_present(queue, info);
        present.flush()?;
        present.then_signal_fence_and_flush()
    }
}

/// Signals when a frame is drawn and its present was carried out.
pub type PresentFence = FenceSignalFuture<PresentFuture<SemaphoreSignalFuture<Box<dyn GpuFuture>>>>;

/// A presented frame the GPU may still be drawing, and what must stay alive
/// until then: vulkano keeps the buffers of a command buffer alive, but it does
/// not know our meshes. Dropped without a wait, the fence goes first and waits
/// itself.
pub struct InFlight<T> {
    fence: PresentFence,
    held: T,
}

impl<T> InFlight<T> {
    /// `fence` is what [`Presents::present`] returned.
    pub fn new(fence: PresentFence, held: T) -> Self {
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
    /// The textures of the materials on their way there, in the same way.
    pub textures: Arc<TextureUploads>,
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
            textures: Arc::new(TextureUploads::new(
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

    /// Submits the copies of the meshes and the textures that wait. The render thread calls
    /// it before it submits a frame, which may then draw all that its packet holds.
    pub fn upload(&self) -> Result<(), Box<dyn std::error::Error>> {
        self.geometry.upload().map_err(|e| format!("meshes: {e}"))?;
        self.textures
            .upload()
            .map_err(|e| format!("textures: {e}"))?;
        Ok(())
    }
}

/// Whether a test that needs a device must run: the local gate and CI set
/// `CRUSTY_REQUIRE_GPU_TESTS`. For the tests of this workspace.
#[doc(hidden)]
pub fn device_tests_required() -> bool {
    std::env::var_os("CRUSTY_REQUIRE_GPU_TESTS").is_some()
}

/// Says why a test that needs a device does not run. Where device tests are
/// required (`device_tests_required`) it fails instead. For the tests of this
/// workspace: `crusty-gui` cannot depend on the engine and has its own copy.
#[doc(hidden)]
pub fn skip_device_test(why: impl std::fmt::Display) {
    assert!(
        !device_tests_required(),
        "CRUSTY_REQUIRE_GPU_TESTS is set, but: {why}"
    );
    eprintln!("skipping: {why}");
}

#[cfg(test)]
impl GpuContext {
    /// A device with no surface and no swapchain, as a headless run has.
    /// `None` on a host that cannot make one (`skip_device_test`).
    pub(crate) fn for_tests() -> Option<Arc<Self>> {
        Self::try_for_tests()
            .inspect_err(|e| skip_device_test(e))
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
