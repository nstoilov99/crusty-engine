//! Debug draw GPU pipeline and data types.
//!
//! Provides `DebugDrawPass` (a Vulkan line-list pipeline) and
//! `DebugDrawData` (vertex buffers ready for rendering).

use crate::engine::rendering::rendering_3d::deferred::pass_pipeline::PassPipelineBuilder;
use std::sync::Arc;
use vulkano::buffer::Subbuffer;
use vulkano::device::Device;
use vulkano::pipeline::graphics::{
    color_blend::AttachmentBlend,
    input_assembly::PrimitiveTopology,
    vertex_input::{Vertex as VertexTrait, VertexDefinition},
};
use vulkano::pipeline::{GraphicsPipeline, PipelineLayout};
use vulkano::render_pass::RenderPass;

/// Debug line vertex: position (vec3) + color (vec4) = 28 bytes.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    vulkano::buffer::BufferContents,
    vulkano::pipeline::graphics::vertex_input::Vertex,
)]
#[repr(C)]
pub struct DebugLineVertex {
    #[format(R32G32B32_SFLOAT)]
    pub position: [f32; 3],
    #[format(R32G32B32A32_SFLOAT)]
    pub color: [f32; 4],
}

// Debug line shaders
pub mod debug_lines_vs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/debug_lines.vert.spv",
    }
}

pub mod debug_lines_fs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/debug_lines.frag.spv",
    }
}

/// GPU data ready for debug line rendering.
pub struct DebugDrawData {
    /// Vertex buffer for depth-tested lines (may be None if no lines).
    pub depth_buffer: Option<Subbuffer<[DebugLineVertex]>>,
    /// Number of vertices in the depth buffer.
    pub depth_vertex_count: u32,
    /// Vertex buffer for overlay lines (may be None if no lines).
    pub overlay_buffer: Option<Subbuffer<[DebugLineVertex]>>,
    /// Number of vertices in the overlay buffer.
    pub overlay_vertex_count: u32,
    /// Pre-uploaded depth-tested lines reused across frames (e.g. cached
    /// collision wireframes) — same pipeline as `depth_buffer`, but the
    /// caller keeps the buffer alive instead of rebuilding it per frame.
    pub static_depth_buffer: Option<Subbuffer<[DebugLineVertex]>>,
    /// Number of vertices in the static depth buffer.
    pub static_depth_vertex_count: u32,
}

impl DebugDrawData {
    /// Create empty debug draw data (no lines to render).
    pub fn empty() -> Self {
        Self {
            depth_buffer: None,
            depth_vertex_count: 0,
            overlay_buffer: None,
            overlay_vertex_count: 0,
            static_depth_buffer: None,
            static_depth_vertex_count: 0,
        }
    }

    /// Returns true if there is nothing to draw.
    pub fn is_empty(&self) -> bool {
        self.depth_buffer.is_none()
            && self.overlay_buffer.is_none()
            && self.static_depth_buffer.is_none()
    }

    /// Whether there are lines that the scene can hide.
    pub fn can_be_hidden(&self) -> bool {
        self.depth_buffer.is_some() || self.static_depth_buffer.is_some()
    }
}

/// Debug draw rendering pass. The lines that something can hide and those over everything
/// differ in a push constant.
pub struct DebugDrawPass {
    pipeline: Arc<GraphicsPipeline>,
    layout: Arc<PipelineLayout>,
}

impl DebugDrawPass {
    pub fn new(
        device: Arc<Device>,
        render_pass: Arc<RenderPass>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        // Load shaders
        let vs = debug_lines_vs::load(device.clone())?
            .entry_point("main")
            .ok_or("Missing vertex shader entry point")?;
        let fs = debug_lines_fs::load(device.clone())?
            .entry_point("main")
            .ok_or("Missing fragment shader entry point")?;

        // Vertex input from DebugLineVertex
        let vertex_input_state = DebugLineVertex::per_vertex().definition(&vs)?;

        let (pipeline, layout) = PassPipelineBuilder::new(device, render_pass, vs, fs)
            .vertex_input(vertex_input_state)
            .topology(PrimitiveTopology::LineList)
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

impl crate::engine::rendering::rendering_3d::deferred::pass::DeferredPass for DebugDrawPass {
    fn name(&self) -> &'static str {
        "debug_draw"
    }
    // No resize/rebind: draws into renderer-cached target framebuffers,
    // which are invalidated by `DeferredRenderer::resize`.
}
