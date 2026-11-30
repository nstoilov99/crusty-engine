//! The allocator behind the library's GPU resources (glyph atlas, UI
//! vertex streams, blur targets).
//!
//! By default each renderer makes its own. A host that accounts for GPU
//! memory passes its allocator to the `with_allocator` constructors instead,
//! so the library's buffers and images are counted with the host's own.

use std::sync::Arc;
use vulkano::DeviceSize;
use vulkano::device::{Device, DeviceOwned};
use vulkano::memory::allocator::{
    AllocationCreateInfo, AllocationType, DeviceLayout, MemoryAlloc, MemoryAllocator,
    MemoryAllocatorError, MemoryTypeFilter, StandardMemoryAllocator,
};
use vulkano::memory::{DedicatedAllocation, ExternalMemoryHandleTypes, MemoryRequirements};

/// Any allocator, shared. `Buffer` and `Image` constructors take this type.
pub type SharedAllocator = Arc<dyn MemoryAllocator>;

/// The allocator a renderer uses when the host does not pass one.
pub fn default_allocator(device: Arc<Device>) -> SharedAllocator {
    Arc::new(StandardMemoryAllocator::new_default(device))
}

/// A [`SharedAllocator`] behind a sized type, which `SubbufferAllocator`
/// needs.
pub(crate) struct DynAllocator(pub SharedAllocator);

// Safety: every method forwards to the wrapped allocator unchanged.
unsafe impl MemoryAllocator for DynAllocator {
    fn find_memory_type_index(
        &self,
        memory_type_bits: u32,
        filter: MemoryTypeFilter,
    ) -> Option<u32> {
        self.0.find_memory_type_index(memory_type_bits, filter)
    }

    fn allocate_from_type(
        &self,
        memory_type_index: u32,
        layout: DeviceLayout,
        allocation_type: AllocationType,
        never_allocate: bool,
    ) -> Result<MemoryAlloc, MemoryAllocatorError> {
        self.0
            .allocate_from_type(memory_type_index, layout, allocation_type, never_allocate)
    }

    fn allocate(
        &self,
        requirements: MemoryRequirements,
        allocation_type: AllocationType,
        create_info: AllocationCreateInfo,
        dedicated_allocation: Option<DedicatedAllocation<'_>>,
    ) -> Result<MemoryAlloc, MemoryAllocatorError> {
        self.0.allocate(
            requirements,
            allocation_type,
            create_info,
            dedicated_allocation,
        )
    }

    fn allocate_dedicated(
        &self,
        memory_type_index: u32,
        allocation_size: DeviceSize,
        dedicated_allocation: Option<DedicatedAllocation<'_>>,
        export_handle_types: ExternalMemoryHandleTypes,
    ) -> Result<MemoryAlloc, MemoryAllocatorError> {
        self.0.allocate_dedicated(
            memory_type_index,
            allocation_size,
            dedicated_allocation,
            export_handle_types,
        )
    }

    unsafe fn deallocate(&self, allocation: MemoryAlloc) {
        // Safety: the caller's contract is the wrapped allocator's contract.
        unsafe { self.0.deallocate(allocation) }
    }
}

unsafe impl DeviceOwned for DynAllocator {
    fn device(&self) -> &Arc<Device> {
        self.0.device()
    }
}
