//! The scene's depth without the jitter, for what is drawn over a picture that had one
//! (`scene_depth.glsl`): the meshes once more, their depth alone.
//!
//! The scene's own depth cannot stand in. Where a surface ends, a jittered texel is of one
//! side in one frame and of the other in the next, and a line along that edge flickers.

use std::error::Error;
use std::sync::Arc;
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::descriptor_set::layout::DescriptorSetLayout;
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::device::Device;
use vulkano::format::Format;
use vulkano::image::sampler::Sampler;
use vulkano::image::view::ImageView;
use vulkano::image::{Image, ImageCreateInfo, ImageLayout, ImageUsage};
use vulkano::memory::allocator::AllocationCreateInfo;
use vulkano::pipeline::graphics::vertex_input::{Vertex as VertexTrait, VertexDefinition};
use vulkano::pipeline::{GraphicsPipeline, PipelineLayout};
use vulkano::render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass};
use vulkano::shader::SpecializationConstant;

use super::geometry_pass::gbuffer_vs;
use super::pass::{DeferredPass, PassResizeContext};
use super::pass_pipeline::PassPipelineBuilder;
use crate::engine::rendering::common::{GpuAllocator, SCENE_DEPTH_WRITE};
use crate::engine::rendering::error::RenderError;
use crate::engine::rendering::rendering_3d::Vertex3D;

pub struct StillDepthPass {
    pipeline: Arc<GraphicsPipeline>,
    render_pass: Arc<RenderPass>,
    /// `None` until a frame needs it.
    target: Option<StillDepth>,
}

pub struct StillDepth {
    pub framebuffer: Arc<Framebuffer>,
    /// Set 1 of what reads it, as the scene's depth is bound.
    pub set: Arc<DescriptorSet>,
}

impl StillDepthPass {
    /// `layout` is the geometry pass's: the same sets are bound for both.
    pub fn new(device: Arc<Device>, layout: Arc<PipelineLayout>) -> Result<Self, Box<dyn Error>> {
        let render_pass = vulkano::single_pass_renderpass!(
            device.clone(),
            attachments: {
                depth: {
                    format: Format::D32_SFLOAT,
                    samples: 1,
                    load_op: Clear,
                    store_op: Store,
                    final_layout: ImageLayout::DepthStencilReadOnlyOptimal,
                },
            },
            pass: {
                color: [],
                depth_stencil: {depth},
            },
        )?;

        const NO_MAIN: &str = "Missing entry point 'main'";
        // `STILL` of `gbuffer.vert`.
        let still = [(0, SpecializationConstant::Bool(true))]
            .into_iter()
            .collect();
        let vs = gbuffer_vs::load(device.clone())?.specialize(still)?;
        let vs = vs.entry_point("main").ok_or(NO_MAIN)?;

        let vertex_input = Vertex3D::per_vertex().definition(&vs)?;
        let (pipeline, _layout) = PassPipelineBuilder::depth_only(device, render_pass.clone(), vs)
            .layout(layout)
            .vertex_input(vertex_input)
            .depth(SCENE_DEPTH_WRITE)
            .build()?;

        Ok(Self {
            pipeline,
            render_pass,
            target: None,
        })
    }

    /// Makes the image, unless there is one.
    pub fn make_target(
        &mut self,
        allocator: &Arc<GpuAllocator>,
        descriptor_set_allocator: &Arc<StandardDescriptorSetAllocator>,
        set_layout: &Arc<DescriptorSetLayout>,
        sampler: &Arc<Sampler>,
        [width, height]: [u32; 2],
    ) -> Result<(), Box<dyn Error>> {
        if self.target.is_some() {
            return Ok(());
        }
        let image = Image::new(
            allocator.clone(),
            ImageCreateInfo {
                format: Format::D32_SFLOAT,
                extent: [width, height, 1],
                usage: ImageUsage::DEPTH_STENCIL_ATTACHMENT | ImageUsage::SAMPLED,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )?;
        let view = ImageView::new_default(image)?;
        let set = DescriptorSet::new(
            descriptor_set_allocator.clone(),
            set_layout.clone(),
            [WriteDescriptorSet::image_view_sampler(
                0,
                view.clone(),
                sampler.clone(),
            )],
            [],
        )?;
        let framebuffer = Framebuffer::new(
            self.render_pass.clone(),
            FramebufferCreateInfo {
                attachments: vec![view],
                ..Default::default()
            },
        )?;
        self.target = Some(StillDepth { framebuffer, set });
        Ok(())
    }

    pub fn pipeline(&self) -> Arc<GraphicsPipeline> {
        self.pipeline.clone()
    }

    pub fn target(&self) -> Option<&StillDepth> {
        self.target.as_ref()
    }

    /// After a frame that was recorded and not submitted, for the reason that
    /// `OutlinePass::forget_mask` gives.
    pub fn forget_target(&mut self) {
        self.target = None;
    }
}

impl DeferredPass for StillDepthPass {
    fn name(&self) -> &'static str {
        "still_depth"
    }

    /// The next frame that needs it makes one of the new size.
    fn resize(&mut self, _ctx: &PassResizeContext) -> Result<(), RenderError> {
        self.target = None;
        Ok(())
    }
}
