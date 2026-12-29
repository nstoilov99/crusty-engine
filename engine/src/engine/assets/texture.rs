use crate::engine::rendering::common::GpuAllocator;
use std::sync::Arc;
use vulkano::buffer::{Buffer, BufferCreateInfo, BufferUsage};
use vulkano::command_buffer::allocator::StandardCommandBufferAllocator;
use vulkano::command_buffer::{
    AutoCommandBufferBuilder, BufferImageCopy, CommandBufferUsage, CopyBufferToImageInfo,
    PrimaryCommandBufferAbstract,
};
use vulkano::device::{Device, Queue};
use vulkano::format::Format;
use vulkano::image::sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo};
use vulkano::image::view::ImageView;
use vulkano::image::{
    mip_level_extent, Image, ImageAspects, ImageCreateInfo, ImageSubresourceLayers, ImageType,
    ImageUsage,
};
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::sync::GpuFuture;

/// Reads and decodes an image by its content-relative path. Its extension says
/// what it is, like `image::open`: not every format can be told by its bytes. If
/// that is wrong, the bytes do.
pub(super) fn read_image(
    relative: &str,
) -> Result<image::DynamicImage, Box<dyn std::error::Error>> {
    let bytes = super::asset_source::read_bytes(relative)?;
    Ok(match image::ImageFormat::from_path(relative) {
        Ok(format) => image::load_from_memory_with_format(&bytes, format)
            .or_else(|e| image::load_from_memory(&bytes).map_err(|_| e))?,
        Err(_) => image::load_from_memory(&bytes)?,
    })
}

/// Loads image by content-relative path (e.g. `"textures/idle_animation.png"`),
/// uploads to GPU, and returns ImageView + Sampler.
/// Reads through the global asset source (pak or filesystem).
pub fn load_texture(
    device: Arc<Device>,
    queue: Arc<Queue>,
    command_buffer_allocator: Arc<StandardCommandBufferAllocator>,
    memory_allocator: Arc<GpuAllocator>,
    relative: &str,
) -> Result<(Arc<ImageView>, Arc<Sampler>), Box<dyn std::error::Error>> {
    let image_data = read_image(relative)?.to_rgba8();
    let (width, height) = image_data.dimensions();
    let image_bytes = image_data.into_raw();

    // Create Vulkan image
    let image = Image::new(
        memory_allocator.clone(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: Format::R8G8B8A8_SRGB, // RGBA, 8 bits per channel
            extent: [width, height, 1],
            usage: ImageUsage::TRANSFER_DST | ImageUsage::SAMPLED, // Can upload data + sample in shader
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_DEVICE,
            ..Default::default()
        },
    )?;

    // Upload image data to GPU
    upload_texture_data(
        command_buffer_allocator,
        queue.clone(),
        memory_allocator.clone(),
        image.clone(),
        &image_bytes,
    )?;

    // Create image view (how shaders access the image)
    let image_view = ImageView::new_default(image)?;

    // Create sampler (texture filtering settings)
    let sampler = create_sampler(device)?;

    Ok((image_view, sampler))
}

/// Uploads the data of an uncompressed 2D image from CPU to GPU. `data` holds
/// every mip level of the image, one after the other, the largest first.
pub fn upload_texture_data(
    command_buffer_allocator: Arc<StandardCommandBufferAllocator>,
    queue: Arc<Queue>,
    memory_allocator: Arc<GpuAllocator>,
    image: Arc<Image>,
    data: &[u8],
) -> Result<(), Box<dyn std::error::Error>> {
    // Create staging buffer (CPU-accessible)
    let staging_buffer = Buffer::from_iter(
        memory_allocator,
        BufferCreateInfo {
            usage: BufferUsage::TRANSFER_SRC, // Source for transfer
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_HOST
                | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
            ..Default::default()
        },
        data.iter().copied(),
    )?;

    // Create command buffer to copy data
    let mut builder = AutoCommandBufferBuilder::primary(
        command_buffer_allocator,
        queue.queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )?;

    // One region per mip level, packed one after the other.
    let mut offset = 0;
    let regions = (0..image.mip_levels())
        .filter_map(|mip_level| {
            let extent = mip_level_extent(image.extent(), mip_level)?;
            let region = BufferImageCopy {
                buffer_offset: offset,
                image_subresource: ImageSubresourceLayers {
                    aspects: ImageAspects::COLOR,
                    mip_level,
                    array_layers: 0..1,
                },
                image_extent: extent,
                ..Default::default()
            };
            offset += u64::from(extent[0]) * u64::from(extent[1]) * image.format().block_size();
            Some(region)
        })
        .collect();
    if offset != data.len() as u64 {
        return Err(format!(
            "texture data is {} bytes, the image's {} mip level(s) need {offset}",
            data.len(),
            image.mip_levels()
        )
        .into());
    }
    builder.copy_buffer_to_image(CopyBufferToImageInfo {
        regions,
        ..CopyBufferToImageInfo::buffer_image(staging_buffer, image)
    })?;

    let command_buffer = builder.build()?;

    // Execute and wait for completion
    command_buffer
        .execute(queue.clone())?
        .then_signal_fence_and_flush()?
        .wait(None)?;

    Ok(())
}

/// Creates sampler with pixel-art friendly settings
pub fn create_sampler(device: Arc<Device>) -> Result<Arc<Sampler>, Box<dyn std::error::Error>> {
    let sampler = Sampler::new(
        device,
        SamplerCreateInfo {
            mag_filter: Filter::Nearest,
            min_filter: Filter::Nearest,
            address_mode: [SamplerAddressMode::Repeat; 3],
            ..Default::default()
        },
    )?;

    Ok(sampler)
}
