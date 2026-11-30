//! The engine's GPU memory allocator: vulkano's standard allocator plus a
//! running total of what the engine asked it for.
//!
//! The total is in *logical* bytes: a buffer counts its size, an image its
//! texels (every mip level, layer and sample) times the bytes per texel.
//! Padding, alignment and pool blocks are left out on purpose, so the number
//! is the same on every driver for the same resources.
//! It is what `RenderCounters::gpu_memory_bytes` reports.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use vulkano::device::{Device, DeviceOwned};
use vulkano::memory::allocator::{
    AllocationCreateInfo, AllocationType, DeviceLayout, MemoryAlloc, MemoryAllocator,
    MemoryAllocatorError, MemoryTypeFilter, StandardMemoryAllocator,
};
use vulkano::memory::{DedicatedAllocation, ExternalMemoryHandleTypes, MemoryRequirements};
use vulkano::DeviceSize;

/// The allocator every engine buffer and image is created with.
pub type GpuAllocator = CountingAllocator;

pub struct CountingAllocator {
    inner: StandardMemoryAllocator,
    live_bytes: AtomicU64,
    /// Logical size of each live allocation, so a free subtracts what its
    /// allocation added. Keyed by memory block and offset within it.
    sizes: Mutex<HashMap<(usize, DeviceSize), DeviceSize>>,
}

impl CountingAllocator {
    pub fn new_default(device: Arc<Device>) -> Self {
        Self {
            inner: StandardMemoryAllocator::new_default(device),
            live_bytes: AtomicU64::new(0),
            sizes: Mutex::default(),
        }
    }

    /// Logical bytes of the buffers and images alive right now.
    pub fn live_bytes(&self) -> u64 {
        self.live_bytes.load(Ordering::Relaxed)
    }

    fn charge(&self, allocation: &MemoryAlloc, resource: Option<DedicatedAllocation<'_>>) {
        let bytes = resource.map_or(0, logical_bytes);
        self.live_bytes.fetch_add(bytes, Ordering::Relaxed);
        self.sizes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key(allocation), bytes);
    }
}

/// A dedicated allocation owns its whole block, hence offset 0.
fn key(allocation: &MemoryAlloc) -> (usize, DeviceSize) {
    (
        Arc::as_ptr(&allocation.device_memory) as usize,
        allocation.suballocation.as_ref().map_or(0, |s| s.offset),
    )
}

fn logical_bytes(resource: DedicatedAllocation<'_>) -> DeviceSize {
    match resource {
        DedicatedAllocation::Buffer(buffer) => buffer.size(),
        DedicatedAllocation::Image(image) => {
            let format = image.format();
            let block = format.block_extent();
            let [width, height, depth] = image.extent();
            let texels: DeviceSize = (0..image.mip_levels())
                .map(|level| {
                    let blocks = |size: u32, block: u32| {
                        DeviceSize::from((size >> level).max(1).div_ceil(block))
                    };
                    blocks(width, block[0]) * blocks(height, block[1]) * blocks(depth, block[2])
                })
                .sum();
            texels
                * format.block_size()
                * DeviceSize::from(image.array_layers())
                * DeviceSize::from(image.samples() as u32)
        }
    }
}

// Safety: every method forwards to the standard allocator unchanged, so its
// guarantees are this type's guarantees. The bookkeeping touches no memory.
unsafe impl MemoryAllocator for CountingAllocator {
    fn find_memory_type_index(
        &self,
        memory_type_bits: u32,
        filter: MemoryTypeFilter,
    ) -> Option<u32> {
        self.inner.find_memory_type_index(memory_type_bits, filter)
    }

    fn allocate_from_type(
        &self,
        memory_type_index: u32,
        layout: DeviceLayout,
        allocation_type: AllocationType,
        never_allocate: bool,
    ) -> Result<MemoryAlloc, MemoryAllocatorError> {
        let allocation = self.inner.allocate_from_type(
            memory_type_index,
            layout,
            allocation_type,
            never_allocate,
        )?;
        self.charge(&allocation, None);
        Ok(allocation)
    }

    fn allocate(
        &self,
        requirements: MemoryRequirements,
        allocation_type: AllocationType,
        create_info: AllocationCreateInfo,
        dedicated_allocation: Option<DedicatedAllocation<'_>>,
    ) -> Result<MemoryAlloc, MemoryAllocatorError> {
        let allocation = self.inner.allocate(
            requirements,
            allocation_type,
            create_info,
            dedicated_allocation,
        )?;
        self.charge(&allocation, dedicated_allocation);
        Ok(allocation)
    }

    fn allocate_dedicated(
        &self,
        memory_type_index: u32,
        allocation_size: DeviceSize,
        dedicated_allocation: Option<DedicatedAllocation<'_>>,
        export_handle_types: ExternalMemoryHandleTypes,
    ) -> Result<MemoryAlloc, MemoryAllocatorError> {
        let allocation = self.inner.allocate_dedicated(
            memory_type_index,
            allocation_size,
            dedicated_allocation,
            export_handle_types,
        )?;
        self.charge(&allocation, dedicated_allocation);
        Ok(allocation)
    }

    unsafe fn deallocate(&self, allocation: MemoryAlloc) {
        let bytes = self
            .sizes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&key(&allocation))
            .unwrap_or(0);
        self.live_bytes.fetch_sub(bytes, Ordering::Relaxed);
        // Safety: the caller's contract is the inner allocator's contract.
        unsafe { self.inner.deallocate(allocation) }
    }
}

unsafe impl DeviceOwned for CountingAllocator {
    fn device(&self) -> &Arc<Device> {
        self.inner.device()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vulkano::buffer::{Buffer, BufferCreateInfo, BufferUsage};
    use vulkano::format::Format;
    use vulkano::image::{Image, ImageCreateInfo, ImageType, ImageUsage};

    /// `None` when the host has no Vulkan driver (hosted Windows runners).
    fn try_allocator() -> Option<Arc<GpuAllocator>> {
        use vulkano::device::{DeviceCreateInfo, QueueCreateInfo, QueueFlags};
        use vulkano::instance::{Instance, InstanceCreateInfo};

        let library = vulkano::VulkanLibrary::new().ok()?;
        let instance = Instance::new(library, InstanceCreateInfo::default()).ok()?;
        let physical = instance.enumerate_physical_devices().ok()?.next()?;
        let queue_family_index = physical
            .queue_family_properties()
            .iter()
            .position(|q| q.queue_flags.intersects(QueueFlags::GRAPHICS))?
            as u32;
        let (device, _queues) = Device::new(
            physical,
            DeviceCreateInfo {
                queue_create_infos: vec![QueueCreateInfo {
                    queue_family_index,
                    ..Default::default()
                }],
                ..Default::default()
            },
        )
        .ok()?;
        Some(Arc::new(GpuAllocator::new_default(device)))
    }

    #[test]
    fn counts_what_was_asked_for_and_forgets_it_when_freed() {
        let Some(allocator) = try_allocator() else {
            eprintln!("skipping: no Vulkan driver available");
            return;
        };
        assert_eq!(allocator.live_bytes(), 0);

        // 1000 is not a size any driver rounds to: the count is the request.
        let buffer = Buffer::new_slice::<u8>(
            allocator.clone(),
            BufferCreateInfo {
                usage: BufferUsage::VERTEX_BUFFER,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
            1000,
        )
        .expect("buffer");
        assert_eq!(allocator.live_bytes(), 1000);

        // 16x8 RGBA8 with mips 16x8, 8x4, 4x2: (128 + 32 + 8) texels of 4 bytes.
        let image = Image::new(
            allocator.clone(),
            ImageCreateInfo {
                image_type: ImageType::Dim2d,
                format: Format::R8G8B8A8_UNORM,
                extent: [16, 8, 1],
                mip_levels: 3,
                usage: ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )
        .expect("image");
        assert_eq!(allocator.live_bytes(), 1000 + 168 * 4);

        drop(buffer);
        assert_eq!(allocator.live_bytes(), 168 * 4);
        drop(image);
        assert_eq!(allocator.live_bytes(), 0);
    }
}
