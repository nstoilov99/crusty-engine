//! Geometry pass - renders scene to G-Buffer

use std::sync::Arc;
use vulkano::device::Device;
use vulkano::pipeline::graphics::rasterization::{PolygonMode, RasterizationState};
use vulkano::pipeline::graphics::vertex_input::{Vertex as VertexTrait, VertexDefinition};
use vulkano::pipeline::layout::{PipelineDescriptorSetLayoutCreateInfo, PipelineLayout};
use vulkano::pipeline::{GraphicsPipeline, PipelineShaderStageCreateInfo};
use vulkano::render_pass::RenderPass;
use vulkano::shader::EntryPoint;

use super::pass_pipeline::PassPipelineBuilder;
use crate::engine::rendering::common::SCENE_DEPTH_WRITE;
use crate::engine::rendering::pipeline_registry::{PipelineId, PipelineRegistry};
use crate::engine::rendering::rendering_3d::material::{material_set_layout, MATERIAL_SET};
use crate::engine::rendering::rendering_3d::Vertex3D;

// G-Buffer shaders (compile-time SPIR-V for initial pipeline creation)
pub mod gbuffer_vs {
    vulkano_shaders::shader! {
        ty: "vertex",
        path: "src/engine/rendering/shaders/deferred/gbuffer.vert",
    }
}

pub mod gbuffer_fs {
    vulkano_shaders::shader! {
        ty: "fragment",
        path: "src/engine/rendering/shaders/deferred/gbuffer.frag",
    }
}

pub mod wireframe_fs {
    vulkano_shaders::shader! {
        ty: "fragment",
        path: "src/engine/rendering/shaders/deferred/wireframe.frag",
    }
}

/// Geometry pass pipeline (writes to G-Buffer)
pub struct GeometryPass {
    layout: Arc<PipelineLayout>,
}

/// The pipelines of the pass, for the registry.
pub struct GeometryPipelines {
    pub filled: Arc<GraphicsPipeline>,
    /// `None` on a device made without `fill_mode_non_solid`: only the editor
    /// asks for it, and only where it is there.
    pub wireframe: Option<Arc<GraphicsPipeline>>,
}

impl GeometryPass {
    /// The pipelines are made from compile-time shaders.
    pub fn new(
        device: Arc<Device>,
        render_pass: Arc<RenderPass>,
    ) -> Result<(Self, GeometryPipelines), Box<dyn std::error::Error>> {
        const NO_MAIN: &str = "Missing entry point 'main'";
        let vs = gbuffer_vs::load(device.clone())?;
        let vs = vs.entry_point("main").ok_or(NO_MAIN)?;
        let fs = gbuffer_fs::load(device.clone())?;
        let fs = fs.entry_point("main").ok_or(NO_MAIN)?;

        let mut layout = PipelineDescriptorSetLayoutCreateInfo::from_stages(&[
            PipelineShaderStageCreateInfo::new(vs.clone()),
            PipelineShaderStageCreateInfo::new(fs.clone()),
        ]);
        layout.set_layouts[MATERIAL_SET] = material_set_layout(&device)?;
        let layout = PipelineLayout::new(
            device.clone(),
            layout.into_pipeline_layout_create_info(device.clone())?,
        )?;
        let pass = Self { layout };

        let wireframe = if device.enabled_features().fill_mode_non_solid {
            let lines = wireframe_fs::load(device.clone())?;
            let lines = lines.entry_point("main").ok_or(NO_MAIN)?;
            Some(Self::create_pipeline(
                device.clone(),
                render_pass.clone(),
                pass.layout(),
                [vs.clone(), lines],
                PolygonMode::Line,
            )?)
        } else {
            None
        };
        let filled = Self::create_pipeline(
            device,
            render_pass,
            pass.layout(),
            [vs, fs],
            PolygonMode::Fill,
        )?;
        Ok((pass, GeometryPipelines { filled, wireframe }))
    }

    fn create_pipeline(
        device: Arc<Device>,
        render_pass: Arc<RenderPass>,
        layout: Arc<PipelineLayout>,
        [vs, fs]: [EntryPoint; 2],
        polygon_mode: PolygonMode,
    ) -> Result<Arc<GraphicsPipeline>, Box<dyn std::error::Error>> {
        let vertex_input_state = Vertex3D::per_vertex().definition(&vs)?;
        let (pipeline, _layout) = PassPipelineBuilder::new(device, render_pass, vs, fs)
            .layout(layout)
            .vertex_input(vertex_input_state)
            .rasterization(RasterizationState {
                polygon_mode,
                ..Default::default()
            })
            .depth(SCENE_DEPTH_WRITE)
            .build()?;
        Ok(pipeline)
    }

    /// Create a geometry pipeline from runtime-compiled SPIR-V (for hot-reload).
    /// It keeps the pass's `layout`, which every set is made for: the new shaders
    /// may use less of it, and are refused if they need more.
    #[cfg(feature = "editor")]
    pub fn create_pipeline_from_spirv(
        device: Arc<Device>,
        render_pass: Arc<RenderPass>,
        layout: Arc<PipelineLayout>,
        vs_spirv: &[u32],
        fs_spirv: &[u32],
        polygon_mode: PolygonMode,
    ) -> Result<Arc<GraphicsPipeline>, Box<dyn std::error::Error>> {
        use vulkano::shader::ShaderModule;

        let vs_module = unsafe {
            ShaderModule::new(
                device.clone(),
                vulkano::shader::ShaderModuleCreateInfo::new(vs_spirv),
            )?
        };
        let fs_module = unsafe {
            ShaderModule::new(
                device.clone(),
                vulkano::shader::ShaderModuleCreateInfo::new(fs_spirv),
            )?
        };

        let vs = vs_module
            .entry_point("main")
            .ok_or("Missing vertex entry point 'main'")?;
        let fs = fs_module
            .entry_point("main")
            .ok_or("Missing fragment entry point 'main'")?;
        Self::create_pipeline(device, render_pass, layout, [vs, fs], polygon_mode)
    }

    /// Filled also for `wireframe` where the device has no lines: without
    /// `DeviceCaps::fill_mode_non_solid` there is no such pipeline.
    pub fn pipeline(&self, registry: &PipelineRegistry, wireframe: bool) -> Arc<GraphicsPipeline> {
        wireframe
            .then(|| registry.try_get(PipelineId::GeometryWireframe))
            .flatten()
            .unwrap_or_else(|| registry.get(PipelineId::Geometry))
    }

    pub fn layout(&self) -> Arc<PipelineLayout> {
        self.layout.clone()
    }
}

impl super::pass::DeferredPass for GeometryPass {
    fn name(&self) -> &'static str {
        "geometry"
    }
    // No resize/rebind: renders into the renderer-owned G-buffer framebuffer,
    // which `DeferredRenderer::resize` recreates before the pass loop runs.
}
