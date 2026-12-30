//! Copies textures to the GPU.

use super::gpu_context::lock_queue_submit;
use super::GpuAllocator;
use crate::engine::assets::texture::{Form, Texels};
use std::error::Error;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use vulkano::buffer::{Buffer, BufferCreateInfo, BufferUsage, Subbuffer};
use vulkano::command_buffer::allocator::StandardCommandBufferAllocator;
use vulkano::command_buffer::{
    AutoCommandBufferBuilder, BufferImageCopy, CommandBufferExecFuture, CommandBufferUsage,
    CopyBufferToImageInfo, PrimaryAutoCommandBuffer, PrimaryCommandBufferAbstract,
};
use vulkano::device::Queue;
use vulkano::image::sampler::{ComponentMapping, ComponentSwizzle};
use vulkano::image::view::{ImageView, ImageViewCreateInfo};
use vulkano::image::{
    mip_level_extent, Image, ImageAspects, ImageCreateInfo, ImageSubresourceLayers, ImageType,
    ImageUsage,
};
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::sync::future::{FenceSignalFuture, NowFuture};
use vulkano::sync::GpuFuture;

/// A texture and its texels, in memory that the GPU can copy from.
struct Copy {
    image: Arc<Image>,
    texels: Subbuffer<[u8]>,
}

type Done = FenceSignalFuture<CommandBufferExecFuture<NowFuture>>;

#[derive(Default)]
struct Queued {
    waiting: Vec<Copy>,
    /// Copies the GPU may still be making.
    running: Vec<(Done, Vec<Copy>)>,
}

/// The textures of the materials that wait to be copied. The main thread adds them, and
/// the render thread copies them before the frame that may draw them, on the same queue:
/// the geometry pass waits for what was submitted there before it (`gbuffer.rs`), since
/// vulkano does not see that it reads them.
pub struct TextureUploads {
    allocator: Arc<GpuAllocator>,
    queue: Arc<Queue>,
    commands: Arc<StandardCommandBufferAllocator>,
    queued: Mutex<Queued>,
}

impl TextureUploads {
    pub(crate) fn new(
        allocator: Arc<GpuAllocator>,
        queue: Arc<Queue>,
        commands: Arc<StandardCommandBufferAllocator>,
    ) -> Self {
        Self {
            allocator,
            queue,
            commands,
            queued: Mutex::default(),
        }
    }

    /// Gives a texture its place. The next frame that is drawn copies it there.
    pub fn add(&self, texels: &Texels) -> Result<Arc<ImageView>, Box<dyn Error>> {
        // What waits has to be right: no frame is drawn before it is copied.
        texels.check()?;
        let [width, height] = texels.size;
        let image = Image::new(
            self.allocator.clone(),
            ImageCreateInfo {
                image_type: ImageType::Dim2d,
                format: texels.form.format(),
                extent: [width, height, 1],
                mip_levels: texels.levels(),
                usage: ImageUsage::TRANSFER_DST | ImageUsage::SAMPLED,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )
        .map_err(|e| format!("a texture of {width}x{height}: {e}"))?;
        let mut view = ImageViewCreateInfo::from_image(&image);
        if texels.form == Form::Grey {
            view.component_mapping = ComponentMapping {
                g: ComponentSwizzle::Red,
                b: ComponentSwizzle::Red,
                ..Default::default()
            };
        }
        let view = ImageView::new(image.clone(), view)?;
        let texels = stage(&self.allocator, &texels.bytes)?;
        self.lock().waiting.push(Copy { image, texels });
        Ok(view)
    }

    /// Submits the copies that wait. After an error they still do.
    pub fn upload(&self) -> Result<(), Box<dyn Error>> {
        let mut queued = self.lock();
        // One that cannot be asked may still be running.
        let is_done = |done: &Done| matches!(done.is_signaled(), Ok(true));
        queued.running.retain(|(done, _)| !is_done(done));
        if queued.waiting.is_empty() {
            return Ok(());
        }
        let mut commands = AutoCommandBufferBuilder::primary(
            self.commands.clone(),
            self.queue.queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )?;
        for copy in &queued.waiting {
            record(&mut commands, copy)?;
        }
        let commands = commands.build()?;
        let done = {
            let _submit_guard = lock_queue_submit();
            commands
                .execute(self.queue.clone())?
                .then_signal_fence_and_flush()?
        };
        let copies = std::mem::take(&mut queued.waiting);
        queued.running.push((done, copies));
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, Queued> {
        self.queued.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Copies `texels`, every level of this image with the largest first, and waits for the
/// GPU. For what vulkano sees the draws of, such as the icons of the editor.
pub fn upload_picture(
    commands: Arc<StandardCommandBufferAllocator>,
    queue: Arc<Queue>,
    allocator: Arc<GpuAllocator>,
    image: Arc<Image>,
    texels: &[u8],
) -> Result<(), Box<dyn Error>> {
    let mut builder = AutoCommandBufferBuilder::primary(
        commands,
        queue.queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )?;
    let texels = stage(&allocator, texels)?;
    record(&mut builder, &Copy { image, texels })?;
    builder
        .build()?
        .execute(queue)?
        .then_signal_fence_and_flush()?
        .wait(None)?;
    Ok(())
}

fn stage(allocator: &Arc<GpuAllocator>, bytes: &[u8]) -> Result<Subbuffer<[u8]>, Box<dyn Error>> {
    let buffer = Buffer::new_slice::<u8>(
        allocator.clone(),
        BufferCreateInfo {
            usage: BufferUsage::TRANSFER_SRC,
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_HOST
                | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
            ..Default::default()
        },
        bytes.len() as u64,
    )?;
    buffer.write()?.copy_from_slice(bytes);
    Ok(buffer)
}

fn record(
    commands: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    Copy { image, texels }: &Copy,
) -> Result<(), Box<dyn Error>> {
    let [width, height, _] = image.extent();
    let mut buffer_offset = 0;
    let levels = 0..image.mip_levels();
    let regions = levels.filter_map(|mip_level| {
        let region = BufferImageCopy {
            buffer_offset,
            image_subresource: ImageSubresourceLayers {
                aspects: ImageAspects::COLOR,
                mip_level,
                array_layers: 0..1,
            },
            image_extent: mip_level_extent(image.extent(), mip_level)?,
            ..Default::default()
        };
        buffer_offset += Texels::level_len(image.format(), [width, height], mip_level);
        Some(region)
    });
    let regions = regions.collect();
    if buffer_offset != texels.len() {
        let (found, levels) = (texels.len(), image.mip_levels());
        return Err(format!(
            "{found} bytes of texels, and the image's {levels} level(s) need {buffer_offset}"
        )
        .into());
    }
    commands.copy_buffer_to_image(CopyBufferToImageInfo {
        regions,
        ..CopyBufferToImageInfo::buffer_image(texels.clone(), image.clone())
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::GpuContext;
    use super::*;

    #[test]
    fn texels_that_do_not_fit_are_refused_and_keep_no_frame() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let wrong = Texels {
            form: Form::Color,
            size: [8, 8],
            bytes: vec![0; 16],
        };
        let error = gpu.textures.add(&wrong).expect_err("too few bytes");
        assert_eq!(error.to_string(), "its levels are 16 bytes, not 112");
        gpu.upload().expect("nothing waits");
    }
}
