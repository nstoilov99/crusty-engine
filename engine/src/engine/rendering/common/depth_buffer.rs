use crate::engine::rendering::common::GpuAllocator;
use std::sync::Arc;
use vulkano::device::Device;
use vulkano::format::Format;
use vulkano::image::view::{ImageView, ImageViewCreateInfo};
use vulkano::image::{Image, ImageCreateInfo, ImageType, ImageUsage};
use vulkano::pipeline::graphics::depth_stencil::CompareOp;

/// The scene's depth is reversed, 1 at the near plane and 0 at the far one
/// ([`scene_projection`](crate::engine::camera::scene_projection)). Every pass
/// that tests against it takes its comparison from here. The shadow map, the
/// thumbnails and the asset previews have depth buffers of their own, which are
/// not reversed.
pub const SCENE_DEPTH_CLEAR: f32 = 0.0;
/// Passes what is nearer than the stored depth.
pub const SCENE_DEPTH_NEARER: CompareOp = CompareOp::Greater;
/// Passes what is nearer than the stored depth or on it.
pub const SCENE_DEPTH_NEARER_OR_EQUAL: CompareOp = CompareOp::GreaterOrEqual;

/// Creates a depth buffer image and view
pub fn create_depth_buffer(
    _device: Arc<Device>,
    memory_allocator: Arc<GpuAllocator>,
    width: u32,
    height: u32,
) -> Result<Arc<ImageView>, Box<dyn std::error::Error>> {
    // Create depth image
    let depth_image = Image::new(
        memory_allocator,
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: Format::D32_SFLOAT, // 32-bit float depth
            extent: [width, height, 1],
            usage: ImageUsage::DEPTH_STENCIL_ATTACHMENT,
            ..Default::default()
        },
        Default::default(),
    )?;

    // Create image view for rendering
    let depth_view = ImageView::new(
        depth_image.clone(),
        ImageViewCreateInfo::from_image(&depth_image),
    )?;

    Ok(depth_view)
}
