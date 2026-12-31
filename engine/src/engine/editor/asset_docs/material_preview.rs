//! Draws a material on a shape into the render target of its tab. The target and its camera
//! are those of the mesh editor.

use std::error::Error;
use std::sync::Arc;

use crusty_gui::math::Color;
use glam::Mat4;
use vulkano::command_buffer::allocator::StandardCommandBufferAllocator;
use vulkano::command_buffer::{
    AutoCommandBufferBuilder, CommandBufferUsage, RenderPassBeginInfo, SubpassBeginInfo,
    SubpassEndInfo,
};
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::device::{DeviceOwned, Queue};
use vulkano::image::sampler::{Sampler, SamplerCreateInfo};
use vulkano::image::view::ImageView;
use vulkano::pipeline::graphics::color_blend::{ColorBlendAttachmentState, ColorBlendState};
use vulkano::pipeline::graphics::depth_stencil::{DepthState, DepthStencilState};
use vulkano::pipeline::graphics::input_assembly::InputAssemblyState;
use vulkano::pipeline::graphics::multisample::MultisampleState;
use vulkano::pipeline::graphics::rasterization::RasterizationState;
use vulkano::pipeline::graphics::vertex_input::{Vertex as VertexTrait, VertexDefinition};
use vulkano::pipeline::graphics::viewport::{Viewport, ViewportState};
use vulkano::pipeline::graphics::GraphicsPipelineCreateInfo;
use vulkano::pipeline::layout::PipelineDescriptorSetLayoutCreateInfo;
use vulkano::pipeline::{
    DynamicState, GraphicsPipeline, Pipeline, PipelineBindPoint, PipelineLayout,
    PipelineShaderStageCreateInfo,
};

use crate::engine::editor::mesh_editor::{MeshPreviewRenderer, MeshPreviewState};
use crate::engine::rendering::frame_packet::PreviewPass;
use crate::engine::rendering::rendering_3d::{Material, MeshManager, Vertex3D};

mod vs {
    vulkano_shaders::shader! {
        ty: "vertex",
        path: "src/engine/rendering/shaders/3d/material_preview_vs.glsl",
    }
}

mod fs {
    vulkano_shaders::shader! {
        ty: "fragment",
        path: "src/engine/rendering/shaders/3d/material_preview_fs.glsl",
    }
}

/// Dark, so that a dark material and one that gives light both stand out from it.
pub(super) const BACKDROP: Color = Color::rgb(0.025, 0.026, 0.031);

pub struct MaterialPreviewRenderer {
    queue: Arc<Queue>,
    commands: Arc<StandardCommandBufferAllocator>,
    sets: Arc<StandardDescriptorSetAllocator>,
    sampler: Arc<Sampler>,
    pipeline: Arc<GraphicsPipeline>,
}

impl MaterialPreviewRenderer {
    /// Draws into the targets of `mesh`.
    pub fn new(
        mesh: &MeshPreviewRenderer,
        queue: Arc<Queue>,
        commands: Arc<StandardCommandBufferAllocator>,
        sets: Arc<StandardDescriptorSetAllocator>,
    ) -> Result<Self, Box<dyn Error>> {
        let device = queue.device().clone();
        let entry = |module: Arc<vulkano::shader::ShaderModule>| module.entry_point("main");
        let vertex = entry(vs::load(device.clone())?).ok_or("the vertex shader has no main")?;
        let fragment = entry(fs::load(device.clone())?).ok_or("the shader has no main")?;
        let vertices = Vertex3D::per_vertex().definition(&vertex)?;
        let stages = [vertex, fragment].map(PipelineShaderStageCreateInfo::new);
        let layout = PipelineDescriptorSetLayoutCreateInfo::from_stages(&stages);
        let layout = PipelineLayout::new(
            device.clone(),
            layout.into_pipeline_layout_create_info(device.clone())?,
        )?;
        let pipeline = GraphicsPipeline::new(
            device.clone(),
            None,
            GraphicsPipelineCreateInfo {
                stages: stages.into_iter().collect(),
                vertex_input_state: Some(vertices),
                input_assembly_state: Some(InputAssemblyState::default()),
                viewport_state: Some(ViewportState::default()),
                rasterization_state: Some(RasterizationState::default()),
                multisample_state: Some(MultisampleState::default()),
                depth_stencil_state: Some(DepthStencilState {
                    depth: Some(DepthState::simple()),
                    ..Default::default()
                }),
                color_blend_state: Some(ColorBlendState::with_attachment_states(
                    1,
                    ColorBlendAttachmentState::default(),
                )),
                dynamic_state: [DynamicState::Viewport].into_iter().collect(),
                subpass: Some(mesh.render_pass().clone().first_subpass().into()),
                ..GraphicsPipelineCreateInfo::layout(layout)
            },
        )?;
        Ok(Self {
            sampler: Sampler::new(device, SamplerCreateInfo::simple_repeat_linear())?,
            queue,
            commands,
            sets,
            pipeline,
        })
    }

    /// `None` until the shape is on the GPU and the tab said how large it is.
    pub fn render(
        &self,
        target: &MeshPreviewState,
        meshes: &MeshManager,
        material: &Material,
    ) -> Result<Option<PreviewPass>, Box<dyn Error>> {
        let (width, height) = (target.texture.width(), target.texture.height());
        let shapes = target.mesh_indices.iter().filter_map(|it| meshes.get(*it));
        let shapes = shapes.map(|mesh| mesh.geometry.clone());
        let shapes: Vec<_> = shapes.filter(|mesh| mesh.is_uploaded()).collect();
        if target.size.0 == 0 || target.size.1 == 0 || shapes.is_empty() {
            return Ok(None);
        }
        let layout = self.pipeline.layout();
        let views = [
            &material.albedo,
            &material.normal,
            &material.metallic_roughness,
            &material.ao,
        ];
        let write = |(at, view): (usize, &Arc<ImageView>)| {
            WriteDescriptorSet::image_view_sampler(at as u32, view.clone(), self.sampler.clone())
        };
        let set = DescriptorSet::new(
            self.sets.clone(),
            layout.set_layouts()[0].clone(),
            views.into_iter().enumerate().map(write),
            [],
        )?;
        let mut builder = AutoCommandBufferBuilder::primary(
            self.commands.clone(),
            self.queue.queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )?;
        let begin = RenderPassBeginInfo {
            clear_values: vec![
                Some([BACKDROP.r, BACKDROP.g, BACKDROP.b, 1.0].into()),
                Some(1.0.into()),
            ],
            ..RenderPassBeginInfo::framebuffer(target.framebuffer.clone())
        };
        let viewport = Viewport {
            extent: [width as f32, height as f32],
            ..Default::default()
        };
        let camera: Mat4 = target.compute_view_projection(width as f32 / height.max(1) as f32);
        let [r, g, b, _] = material.base_color_factor;
        let [glow_r, glow_g, glow_b] = material.emissive_factor;
        let values = vs::PushConstants {
            view_projection: camera.to_cols_array_2d(),
            base_color_metallic: [r, g, b, material.metallic_factor],
            emissive_roughness: [glow_r, glow_g, glow_b, material.roughness_factor],
            eye: target.camera_position().extend(1.0).to_array(),
        };
        builder
            .begin_render_pass(begin, SubpassBeginInfo::default())?
            .set_viewport(0, [viewport].into_iter().collect())?
            .bind_pipeline_graphics(self.pipeline.clone())?
            .bind_descriptor_sets(PipelineBindPoint::Graphics, layout.clone(), 0, set)?
            .push_constants(layout.clone(), 0, values)?;
        for shape in &shapes {
            shape.draw(&mut builder)?;
        }
        builder.end_render_pass(SubpassEndInfo::default())?;
        Ok(Some(PreviewPass {
            commands: builder.build()?,
            meshes: shapes,
        }))
    }
}
