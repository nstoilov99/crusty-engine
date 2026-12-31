//! The reference that anti-aliasing is held to: one frame drawn [`SAMPLES`]
//! times, each time moved by another part of a pixel, and their mean before
//! bloom, exposure and tone mapping. For pictures of a headless run alone.

use super::pass_pipeline::PassPipelineBuilder;
use crate::engine::rendering::common::GpuAllocator;
use glam::Vec2;
use std::error::Error;
use std::sync::Arc;
use vulkano::command_buffer::{
    AutoCommandBufferBuilder, ClearColorImageInfo, RenderPassBeginInfo, SubpassBeginInfo,
    SubpassEndInfo,
};
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::device::Device;
use vulkano::format::Format;
use vulkano::image::sampler::{Sampler, SamplerCreateInfo};
use vulkano::image::view::ImageView;
use vulkano::image::{Image, ImageCreateInfo, ImageUsage};
use vulkano::memory::allocator::AllocationCreateInfo;
use vulkano::pipeline::graphics::color_blend::{AttachmentBlend, BlendFactor, BlendOp};
use vulkano::pipeline::graphics::viewport::Viewport;
use vulkano::pipeline::{GraphicsPipeline, Pipeline, PipelineBindPoint};
use vulkano::render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass};

mod vs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/composite.vert.spv",
    }
}

mod fs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/accumulate.frag.spv",
    }
}

const SIDE: u32 = 4;
pub const SAMPLES: u32 = SIDE * SIDE;

/// The jitter of a sample, in pixels: the centres of a grid of 4 x 4 in the pixel.
pub fn jitter(sample: u32) -> Vec2 {
    let place = Vec2::new((sample % SIDE) as f32, (sample / SIDE) as f32);
    (place + 0.5) / SIDE as f32 - 0.5
}

/// Reads one image and writes another of the same size, pixel by pixel.
struct Transfer {
    pipeline: Arc<GraphicsPipeline>,
    source: Arc<DescriptorSet>,
    target: Arc<Framebuffer>,
}

pub struct Supersample {
    sum: Arc<ImageView>,
    add: Transfer,
    write_back: Transfer,
}

impl Supersample {
    pub fn new(
        device: &Arc<Device>,
        allocator: Arc<GpuAllocator>,
        sets: &Arc<StandardDescriptorSetAllocator>,
        hdr: &Arc<ImageView>,
    ) -> Result<Self, Box<dyn Error>> {
        let sum = ImageView::new_default(Image::new(
            allocator,
            ImageCreateInfo {
                format: Format::R32G32B32A32_SFLOAT,
                extent: hdr.image().extent(),
                usage: ImageUsage::COLOR_ATTACHMENT
                    | ImageUsage::SAMPLED
                    | ImageUsage::TRANSFER_DST,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )?)?;
        let add = AttachmentBlend {
            src_color_blend_factor: BlendFactor::One,
            dst_color_blend_factor: BlendFactor::One,
            color_blend_op: BlendOp::Add,
            src_alpha_blend_factor: BlendFactor::One,
            dst_alpha_blend_factor: BlendFactor::One,
            alpha_blend_op: BlendOp::Add,
        };
        Ok(Self {
            add: transfer(device, sets, hdr, &sum, Some(add))?,
            write_back: transfer(device, sets, &sum, hdr, None)?,
            sum,
        })
    }

    /// Adds the HDR picture of `sample`, and after the last one puts the mean in its place.
    pub fn record<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        sample: u32,
    ) -> Result<(), Box<dyn Error>> {
        if sample == 0 {
            builder.clear_color_image(ClearColorImageInfo::image(self.sum.image().clone()))?;
        }
        self.add.record(builder, 1.0 / SAMPLES as f32)?;
        if sample + 1 == SAMPLES {
            self.write_back.record(builder, 1.0)?;
        }
        Ok(())
    }
}

fn transfer(
    device: &Arc<Device>,
    sets: &Arc<StandardDescriptorSetAllocator>,
    source: &Arc<ImageView>,
    target: &Arc<ImageView>,
    blend: Option<AttachmentBlend>,
) -> Result<Transfer, Box<dyn Error>> {
    let render_pass: Arc<RenderPass> = vulkano::single_pass_renderpass!(
        device.clone(),
        attachments: {
            color: {
                format: target.format(),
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
    let main = |module: Arc<vulkano::shader::ShaderModule>| {
        module.entry_point("main").ok_or("a shader has no main")
    };
    let pipeline = PassPipelineBuilder::new(
        device.clone(),
        render_pass.clone(),
        main(vs::load(device.clone())?)?,
        main(fs::load(device.clone())?)?,
    );
    let pipeline = match blend {
        Some(blend) => pipeline.blend(blend),
        None => pipeline,
    };
    let (pipeline, layout) = pipeline.build()?;
    let sampler = Sampler::new(device.clone(), SamplerCreateInfo::default())?;
    let source = DescriptorSet::new(
        sets.clone(),
        layout.set_layouts()[0].clone(),
        [WriteDescriptorSet::image_view_sampler(
            0,
            source.clone(),
            sampler,
        )],
        [],
    )?;
    let target = Framebuffer::new(
        render_pass,
        FramebufferCreateInfo {
            attachments: vec![target.clone()],
            ..Default::default()
        },
    )?;
    Ok(Transfer {
        pipeline,
        source,
        target,
    })
}

impl Transfer {
    fn record<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        share: f32,
    ) -> Result<(), Box<dyn Error>> {
        let layout = self.pipeline.layout().clone();
        let viewport = Viewport {
            extent: self.target.extent().map(|side| side as f32),
            ..Default::default()
        };
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![None],
                    ..RenderPassBeginInfo::framebuffer(self.target.clone())
                },
                SubpassBeginInfo::default(),
            )?
            .bind_pipeline_graphics(self.pipeline.clone())?
            .set_viewport(0, [viewport].into_iter().collect())?
            .set_scissor(0, [Default::default()].into_iter().collect())?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                layout.clone(),
                0,
                self.source.clone(),
            )?
            .push_constants(layout, 0, fs::Share { share })?;
        // Safety: the shader reads one image, which is bound, and no buffer.
        unsafe { builder.draw(3, 1, 0, 0)? };
        builder.end_render_pass(SubpassEndInfo::default())?;
        Ok(())
    }
}
