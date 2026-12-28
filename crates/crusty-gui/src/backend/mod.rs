//! Render backends. Phase 0 reserves the module; the vulkano backend lands
//! in Phase 1 once paint commands and the tessellator exist.

#[cfg(feature = "vulkano-renderer")]
pub mod alloc;
#[cfg(feature = "vulkano-renderer")]
mod library;
#[cfg(feature = "vulkano-renderer")]
pub mod target;
#[cfg(feature = "vulkano-renderer")]
pub mod vulkano;

#[cfg(feature = "vulkano-renderer")]
pub use alloc::{SharedAllocator, default_allocator};
#[cfg(feature = "vulkano-renderer")]
pub use library::load_vulkan_library;
#[cfg(feature = "vulkano-renderer")]
pub use target::TargetRenderer;
