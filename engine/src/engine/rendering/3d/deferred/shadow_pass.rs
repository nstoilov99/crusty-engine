use crate::engine::rendering::common::GpuAllocator;
use std::sync::Arc;
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::device::Device;
use vulkano::image::sampler::Sampler;
use vulkano::image::view::{ImageView, ImageViewCreateInfo, ImageViewType};
use vulkano::image::ImageUsage;
use vulkano::pipeline::graphics::{
    depth_stencil::{CompareOp, DepthState},
    rasterization::{DepthBiasState, RasterizationState},
    vertex_input::{Vertex as VertexTrait, VertexDefinition},
};
use vulkano::pipeline::layout::PipelineLayout;
use vulkano::pipeline::GraphicsPipeline;
use vulkano::render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass};

use super::pass_pipeline::PassPipelineBuilder;
use crate::engine::rendering::rendering_3d::shadow;
use crate::engine::rendering::rendering_3d::Vertex3D;

pub mod shadow_vs {
    vulkano_shaders::shader! {
        ty: "vertex",
        path: "src/engine/rendering/shaders/3d/shadow_vs.glsl",
    }
}

pub mod shadow_fs {
    vulkano_shaders::shader! {
        ty: "fragment",
        path: "src/engine/rendering/shaders/3d/shadow_fs.glsl",
    }
}

pub struct ShadowPass {
    pipeline: Arc<GraphicsPipeline>,
    layout: Arc<PipelineLayout>,
    render_pass: Arc<RenderPass>,
    /// All the cascades, a layer each.
    shadow_map: Arc<ImageView>,
    shadow_sampler: Arc<Sampler>,
    /// One for each cascade.
    framebuffers: Vec<Arc<Framebuffer>>,
}

impl ShadowPass {
    pub fn new(
        device: Arc<Device>,
        allocator: Arc<GpuAllocator>,
        _descriptor_set_allocator: Arc<StandardDescriptorSetAllocator>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let render_pass = shadow::create_shadow_render_pass(device.clone())?;
        let image = shadow::create_shadow_map(allocator)?;
        let shadow_map = ImageView::new_default(image.clone())?;
        let shadow_sampler = shadow::create_shadow_sampler(device.clone())?;

        let framebuffer = |cascade| {
            let mut layer = ImageViewCreateInfo {
                view_type: ImageViewType::Dim2d,
                usage: ImageUsage::DEPTH_STENCIL_ATTACHMENT,
                ..ImageViewCreateInfo::from_image(&image)
            };
            layer.subresource_range.array_layers = cascade..cascade + 1;
            let info = FramebufferCreateInfo {
                attachments: vec![ImageView::new(image.clone(), layer)?],
                ..Default::default()
            };
            Ok::<_, Box<dyn std::error::Error>>(Framebuffer::new(render_pass.clone(), info)?)
        };
        let framebuffers = (0..shadow::CASCADES as u32)
            .map(framebuffer)
            .collect::<Result<_, _>>()?;

        let vs = shadow_vs::load(device.clone())?
            .entry_point("main")
            .unwrap();
        let fs = shadow_fs::load(device.clone())?
            .entry_point("main")
            .unwrap();

        let vertex_input_state = Vertex3D::per_vertex().definition(&vs)?;

        let (pipeline, layout) = PassPipelineBuilder::new(device, render_pass.clone(), vs, fs)
            .vertex_input(vertex_input_state)
            // Hardware depth bias to prevent shadow acne — slope_factor scales
            // with surface angle, constant_factor handles precision noise.
            .rasterization(RasterizationState {
                depth_bias: Some(DepthBiasState {
                    constant_factor: 2.0,
                    clamp: 0.0,
                    slope_factor: 2.5,
                }),
                ..Default::default()
            })
            .depth(DepthState {
                compare_op: CompareOp::LessOrEqual,
                write_enable: true,
            })
            .no_color_attachments()
            .build()?;

        Ok(Self {
            pipeline,
            layout,
            render_pass,
            shadow_map,
            shadow_sampler,
            framebuffers,
        })
    }

    pub fn shadow_map(&self) -> Arc<ImageView> {
        self.shadow_map.clone()
    }

    pub fn shadow_sampler(&self) -> Arc<Sampler> {
        self.shadow_sampler.clone()
    }

    pub fn pipeline(&self) -> Arc<GraphicsPipeline> {
        self.pipeline.clone()
    }

    pub fn layout(&self) -> Arc<PipelineLayout> {
        self.layout.clone()
    }

    pub fn framebuffer(&self, cascade: usize) -> Arc<Framebuffer> {
        self.framebuffers[cascade].clone()
    }

    pub fn render_pass(&self) -> Arc<RenderPass> {
        self.render_pass.clone()
    }
}

impl super::pass::DeferredPass for ShadowPass {
    fn name(&self) -> &'static str {
        "shadow"
    }
    // No resize/rebind: the shadow map is a fixed-size target independent of
    // the window/viewport extent.
}
