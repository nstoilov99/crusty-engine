//! Grid pass - renders infinite grid on XY plane (Z=0 in Z-up game space)
//!
//! A quad around the camera. It is drawn over the finished picture, so it reads the scene's
//! depth itself (`scene_depth.glsl`).

use std::sync::Arc;
use vulkano::device::Device;
use vulkano::pipeline::graphics::{
    color_blend::AttachmentBlend, input_assembly::PrimitiveTopology,
};
use vulkano::pipeline::{GraphicsPipeline, PipelineLayout};
use vulkano::render_pass::RenderPass;

use super::pass_pipeline::PassPipelineBuilder;

// Grid shaders
pub mod grid_vs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/grid.vert.spv",
    }
}

pub mod grid_fs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/grid.frag.spv",
    }
}

/// Grid rendering pass
pub struct GridPass {
    pipeline: Arc<GraphicsPipeline>,
    layout: Arc<PipelineLayout>,
}

impl GridPass {
    pub fn new(
        device: Arc<Device>,
        render_pass: Arc<RenderPass>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let (pipeline, layout) = PassPipelineBuilder::new(
            device.clone(),
            render_pass,
            grid_vs::load(device.clone())?.entry_point("main").unwrap(),
            grid_fs::load(device)?.entry_point("main").unwrap(),
        )
        .topology(PrimitiveTopology::TriangleStrip) // 4 vertices as triangle strip
        .blend(AttachmentBlend::alpha())
        .build()?;

        Ok(Self { pipeline, layout })
    }

    pub fn pipeline(&self) -> Arc<GraphicsPipeline> {
        self.pipeline.clone()
    }

    pub fn layout(&self) -> Arc<PipelineLayout> {
        self.layout.clone()
    }
}

impl super::pass::DeferredPass for GridPass {
    fn name(&self) -> &'static str {
        "grid"
    }
    // No resize/rebind: draws into renderer-cached target framebuffers,
    // which are invalidated by `DeferredRenderer::resize`.
}
