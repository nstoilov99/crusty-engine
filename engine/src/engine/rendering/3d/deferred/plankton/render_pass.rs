use super::super::pass_pipeline::PassPipelineBuilder;
use super::pool::PlanktonPool;
use crate::engine::rendering::common::GpuAllocator;
use std::collections::HashMap;
use std::sync::Arc;
use vulkano::command_buffer::AutoCommandBufferBuilder;
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::device::Device;
use vulkano::format::Format;
use vulkano::image::sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo};
use vulkano::image::view::ImageView;
use vulkano::image::{Image, ImageCreateInfo, ImageType, ImageUsage};
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::pipeline::graphics::color_blend::{AttachmentBlend, BlendFactor, BlendOp};
use vulkano::pipeline::graphics::input_assembly::PrimitiveTopology;
use vulkano::pipeline::{GraphicsPipeline, PipelineBindPoint, PipelineLayout};
use vulkano::render_pass::RenderPass;

mod plankton_vs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/plankton_render.vert.spv",
    }
}

mod plankton_fs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/plankton_render.frag.spv",
    }
}

/// Push constants for the plankton billboard render pass.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PlanktonRenderPushConstants {
    pub camera_right: [f32; 4], // .xyz = right, .w = 0
    pub screen_down: [f32; 4],  // .xyz = down on the screen, .w = soft_fade_distance
    pub emitter: [f32; 4],      // .xyz = from the camera, .w = 0
    pub light: [f32; 4], // .rgb = what the colour is multiplied by, .w = 1 if `outside` is too
    pub outside: [f32; 4], // .rgb = the light where nothing is around, .w = 0
}

unsafe impl bytemuck::Pod for PlanktonRenderPushConstants {}
unsafe impl bytemuck::Zeroable for PlanktonRenderPushConstants {}

pub struct PlanktonRenderPass {
    pipeline: Arc<GraphicsPipeline>,
    layout: Arc<PipelineLayout>,
    render_pass: Arc<RenderPass>,
    /// Per-emitter descriptor sets (Set 0: particle buffer + texture)
    emitter_descriptor_sets: HashMap<uuid::Uuid, Arc<DescriptorSet>>,
    /// Shared descriptor set (Set 1: gbuffer depth)
    depth_descriptor_set: Option<Arc<DescriptorSet>>,
    /// 1x1 white fallback texture for emitters without a texture
    fallback_texture: Arc<ImageView>,
    texture_sampler: Arc<Sampler>,
    depth_sampler: Arc<Sampler>,
}

impl PlanktonRenderPass {
    pub fn new(
        device: Arc<Device>,
        allocator: Arc<GpuAllocator>,
        command_buffer_allocator: Arc<
            vulkano::command_buffer::allocator::StandardCommandBufferAllocator,
        >,
        queue: Arc<vulkano::device::Queue>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        // HDR render pass with load_op: Load (preserves lighting output)
        let render_pass = vulkano::single_pass_renderpass!(
            device.clone(),
            attachments: {
                color: {
                    format: Format::R16G16B16A16_SFLOAT,
                    samples: 1,
                    load_op: Load,
                    store_op: Store,
                }
            },
            pass: {
                color: [color],
                depth_stencil: {}
            }
        )?;

        let vs = plankton_vs::load(device.clone())?
            .entry_point("main")
            .ok_or("missing main entry point in plankton_render.vert")?;
        let fs = plankton_fs::load(device.clone())?
            .entry_point("main")
            .ok_or("missing main entry point in plankton_render.frag")?;

        // Billboard quads, additive blend (src * ONE + dst * ONE), no depth
        // buffer in the HDR-only pass.
        let (pipeline, layout) =
            PassPipelineBuilder::new(device.clone(), render_pass.clone(), vs, fs)
                .topology(PrimitiveTopology::TriangleStrip)
                .blend(AttachmentBlend {
                    src_color_blend_factor: BlendFactor::One,
                    dst_color_blend_factor: BlendFactor::One,
                    color_blend_op: BlendOp::Add,
                    src_alpha_blend_factor: BlendFactor::One,
                    dst_alpha_blend_factor: BlendFactor::One,
                    alpha_blend_op: BlendOp::Add,
                })
                .build()?;

        // Create 1x1 white fallback texture (with actual white pixel data uploaded)
        let fallback_texture =
            Self::create_fallback_texture(allocator, command_buffer_allocator, queue)?;

        let texture_sampler = Sampler::new(
            device.clone(),
            SamplerCreateInfo {
                mag_filter: Filter::Linear,
                min_filter: Filter::Linear,
                address_mode: [SamplerAddressMode::ClampToEdge; 3],
                ..Default::default()
            },
        )?;

        let depth_sampler = Sampler::new(
            device,
            SamplerCreateInfo {
                mag_filter: Filter::Nearest,
                min_filter: Filter::Nearest,
                address_mode: [SamplerAddressMode::ClampToEdge; 3],
                ..Default::default()
            },
        )?;

        Ok(Self {
            pipeline,
            layout,
            render_pass,
            emitter_descriptor_sets: HashMap::new(),
            depth_descriptor_set: None,
            fallback_texture,
            texture_sampler,
            depth_sampler,
        })
    }

    fn create_fallback_texture(
        allocator: Arc<GpuAllocator>,
        command_buffer_allocator: Arc<
            vulkano::command_buffer::allocator::StandardCommandBufferAllocator,
        >,
        queue: Arc<vulkano::device::Queue>,
    ) -> Result<Arc<ImageView>, Box<dyn std::error::Error>> {
        use vulkano::buffer::{Buffer, BufferCreateInfo, BufferUsage};
        use vulkano::command_buffer::{
            AutoCommandBufferBuilder, CommandBufferUsage, CopyBufferToImageInfo,
        };
        use vulkano::sync::GpuFuture;

        let image = Image::new(
            allocator.clone(),
            ImageCreateInfo {
                image_type: ImageType::Dim2d,
                format: Format::R8G8B8A8_UNORM,
                extent: [1, 1, 1],
                usage: ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST,
                ..Default::default()
            },
            AllocationCreateInfo {
                memory_type_filter: MemoryTypeFilter::PREFER_DEVICE,
                ..Default::default()
            },
        )?;

        // Upload a single white pixel (RGBA = 255,255,255,255)
        let pixel_data: [u8; 4] = [255, 255, 255, 255];
        let staging_buffer = Buffer::from_iter(
            allocator,
            BufferCreateInfo {
                usage: BufferUsage::TRANSFER_SRC,
                ..Default::default()
            },
            AllocationCreateInfo {
                memory_type_filter: MemoryTypeFilter::PREFER_HOST
                    | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
                ..Default::default()
            },
            pixel_data,
        )?;

        let mut builder = AutoCommandBufferBuilder::primary(
            command_buffer_allocator,
            queue.queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )?;

        builder.copy_buffer_to_image(CopyBufferToImageInfo::buffer_image(
            staging_buffer,
            image.clone(),
        ))?;

        let command_buffer = builder.build()?;
        let future = vulkano::sync::now(queue.device().clone())
            .then_execute(queue, command_buffer)?
            .then_signal_fence_and_flush()?;
        future.wait(None)?;

        ImageView::new_default(image).map_err(|e| e.into())
    }

    pub fn layout(&self) -> &Arc<PipelineLayout> {
        &self.layout
    }

    pub fn render_pass(&self) -> Arc<RenderPass> {
        self.render_pass.clone()
    }

    /// Set or update the gbuffer depth descriptor set (Set 1).
    /// Called at construction and on resize.
    pub fn set_gbuffer_depth(
        &mut self,
        descriptor_set_allocator: Arc<StandardDescriptorSetAllocator>,
        depth_view: Arc<ImageView>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let set_layout = self
            .layout
            .set_layouts()
            .get(1)
            .ok_or("missing set 1 layout in plankton render pass")?
            .clone();

        let set = DescriptorSet::new(
            descriptor_set_allocator,
            set_layout,
            [WriteDescriptorSet::image_view_sampler(
                0,
                depth_view,
                self.depth_sampler.clone(),
            )],
            [],
        )?;

        self.depth_descriptor_set = Some(set);
        Ok(())
    }

    /// Cache a per-emitter descriptor set (Set 0: particle buffer + texture).
    pub fn prepare_pool(
        &mut self,
        descriptor_set_allocator: Arc<StandardDescriptorSetAllocator>,
        pool_guid: uuid::Uuid,
        pool: &PlanktonPool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let set_layout = self
            .layout
            .set_layouts()
            .first()
            .ok_or("missing set 0 layout in plankton render pass")?
            .clone();

        let set = DescriptorSet::new(
            descriptor_set_allocator,
            set_layout,
            [
                WriteDescriptorSet::buffer(0, pool.particle_buffer.clone()),
                WriteDescriptorSet::image_view_sampler(
                    1,
                    self.fallback_texture.clone(),
                    self.texture_sampler.clone(),
                ),
            ],
            [],
        )?;

        self.emitter_descriptor_sets.insert(pool_guid, set);
        Ok(())
    }

    /// Draw all emitters' particles as billboards into the HDR framebuffer.
    /// `frame_set` is set 2 of [`layout`](Self::layout).
    pub fn draw<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        frame_set: &Arc<DescriptorSet>,
        emitter_guids_and_capacities: &[(uuid::Uuid, u32, PlanktonRenderPushConstants)],
    ) -> Result<(), Box<dyn std::error::Error>> {
        let depth_set = self
            .depth_descriptor_set
            .as_ref()
            .ok_or("plankton render: depth descriptor set not initialized")?;

        for (guid, capacity, push) in emitter_guids_and_capacities {
            let emitter_set = match self.emitter_descriptor_sets.get(guid) {
                Some(s) => s,
                None => continue,
            };

            builder
                .bind_pipeline_graphics(self.pipeline.clone())?
                .bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    self.layout.clone(),
                    0,
                    emitter_set.clone(),
                )?
                .bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    self.layout.clone(),
                    1,
                    (depth_set.clone(), frame_set.clone()),
                )?
                .push_constants(self.layout.clone(), 0, *push)?;

            // 4 vertices (triangle strip quad) x capacity instances
            unsafe {
                builder.draw(4, *capacity, 0, 0)?;
            }
        }

        Ok(())
    }

    pub fn remove_pool(&mut self, pool_guid: &uuid::Uuid) {
        self.emitter_descriptor_sets.remove(pool_guid);
    }
}
