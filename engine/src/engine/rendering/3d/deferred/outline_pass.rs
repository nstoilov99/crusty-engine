//! A line around objects, in the picture: around what the editor has selected.
//!
//! Two passes, which a frame without an [`Outline`] does not have. The mask
//! marks the pixels that the objects cover, and those of them where nothing is
//! in front; the outline pass draws the line from it, over the finished picture.

use super::frame_uniforms::FRAME_SLOTS;
use super::pass::{DeferredPass, PassInputs, PassResizeContext};
use super::pass_pipeline::PassPipelineBuilder;
use crate::engine::rendering::common::GpuAllocator;
use crate::engine::rendering::error::RenderError;
use crate::engine::rendering::rendering_3d::gpu_cull::{CullView, DrawnInstance, DrawnMesh};
use crate::engine::rendering::rendering_3d::Vertex3D;
use std::error::Error;
use std::ops::Range;
use std::sync::Arc;
use vulkano::buffer::{Buffer, BufferContents, BufferCreateInfo, BufferUsage, Subbuffer};
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::descriptor_set::layout::DescriptorSetLayout;
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::device::Device;
use vulkano::format::Format;
use vulkano::image::sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo};
use vulkano::image::view::ImageView;
use vulkano::image::{Image, ImageCreateInfo, ImageUsage};
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::pipeline::graphics::color_blend::{AttachmentBlend, BlendFactor, BlendOp};
use vulkano::pipeline::graphics::depth_stencil::{CompareOp, DepthState};
use vulkano::pipeline::graphics::vertex_input::{Vertex as VertexTrait, VertexDefinition};
use vulkano::pipeline::layout::PipelineDescriptorSetLayoutCreateInfo;
use vulkano::pipeline::{GraphicsPipeline, PipelineLayout, PipelineShaderStageCreateInfo};
use vulkano::render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass};

mod mask_vs {
    vulkano_shaders::shader! {
        ty: "vertex",
        path: "src/engine/rendering/shaders/deferred/outline_mask.vert",
    }
}

pub mod mask_fs {
    vulkano_shaders::shader! {
        ty: "fragment",
        path: "src/engine/rendering/shaders/deferred/outline_mask.frag",
    }
}

mod outline_vs {
    vulkano_shaders::shader! {
        ty: "vertex",
        path: "src/engine/rendering/shaders/deferred/composite.vert",
    }
}

pub mod outline_fs {
    vulkano_shaders::shader! {
        ty: "fragment",
        path: "src/engine/rendering/shaders/deferred/outline.frag",
    }
}

/// What a frame draws a line around, and how.
#[derive(Clone, Debug, Default)]
pub struct Outline {
    /// Of the object that counts most. Its line is over that of the others.
    pub first: Vec<DrawnInstance>,
    pub others: Vec<DrawnInstance>,
    /// Linear.
    pub first_color: [f32; 3],
    pub others_color: [f32; 3],
    /// Physical pixels per point: the line is as thick as the interface is large.
    pub scale: f32,
}

impl Outline {
    pub fn is_empty(&self) -> bool {
        self.first.is_empty() && self.others.is_empty()
    }
}

/// The instance-rate input of `outline_mask.vert`.
#[derive(Clone, Copy, Debug, PartialEq, BufferContents, VertexTrait)]
#[repr(C)]
pub struct InstanceInput {
    #[format(R32_UINT)]
    instance: u32,
}

/// The draws of a mask: all instances of a mesh at once, however many are
/// outlined.
pub struct OutlineDraws {
    pub instances: Subbuffer<[InstanceInput]>,
    pub draws: Vec<OutlineDraw>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutlineDraw {
    pub is_first: bool,
    /// Its place among the frame's meshes.
    pub mesh: u32,
    pub level: usize,
    /// Which of the [`OutlineDraws::instances`].
    pub instances: Range<u32>,
}

/// The instances by mesh and level, first those of the first object, and their draws.
fn draws_of(
    outline: &Outline,
    level: impl Fn(&DrawnInstance) -> usize,
) -> (Vec<InstanceInput>, Vec<OutlineDraw>) {
    let (mut instances, mut draws) = (Vec::new(), Vec::new());
    for (drawn, is_first) in [(&outline.first, true), (&outline.others, false)] {
        let drawn = drawn.iter().map(|it| (it.mesh, level(it), it.instance));
        let mut drawn: Vec<_> = drawn.collect();
        drawn.sort_unstable();
        for same in drawn.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
            let start = instances.len() as u32;
            instances.extend(same.iter().map(|it| InstanceInput { instance: it.2 }));
            draws.push(OutlineDraw {
                is_first,
                mesh: same[0].0,
                level: same[0].1,
                instances: start..instances.len() as u32,
            });
        }
    }
    (instances, draws)
}

/// The mask, which only a renderer has that drew an outline.
pub struct OutlineMask {
    pub framebuffer: Arc<Framebuffer>,
    /// For the outline pass.
    pub set: Arc<DescriptorSet>,
}

pub struct OutlinePass {
    mask_render_pass: Arc<RenderPass>,
    mask_pipeline: Arc<GraphicsPipeline>,
    mask_layout: Arc<PipelineLayout>,
    pipeline: Arc<GraphicsPipeline>,
    layout: Arc<PipelineLayout>,
    sampler: Arc<Sampler>,
    /// Set 1 of the mask's pipeline. Populated by `rebind()`.
    depth_set: Option<Arc<DescriptorSet>>,
    mask: Option<OutlineMask>,
    /// For each ring slot.
    instances: [Option<Subbuffer<[InstanceInput]>>; FRAME_SLOTS],
}

impl OutlinePass {
    /// `mesh_set` is set 0 of the geometry pass. `render_pass` has the picture
    /// and the scene's depth.
    pub fn new(
        device: Arc<Device>,
        mesh_set: Arc<DescriptorSetLayout>,
        render_pass: Arc<RenderPass>,
    ) -> Result<Self, Box<dyn Error>> {
        const NO_MAIN: &str = "outline: a shader without main";
        let mask_render_pass = vulkano::single_pass_renderpass!(
            device.clone(),
            attachments: {
                mask: {
                    format: Format::R8G8B8A8_UNORM,
                    samples: 1,
                    load_op: Clear,
                    store_op: Store,
                }
            },
            pass: {
                color: [mask],
                depth_stencil: {}
            }
        )?;

        let vs = mask_vs::load(device.clone())?;
        let vs = vs.entry_point("main").ok_or(NO_MAIN)?;
        let fs = mask_fs::load(device.clone())?;
        let fs = fs.entry_point("main").ok_or(NO_MAIN)?;
        let mut layout = PipelineDescriptorSetLayoutCreateInfo::from_stages(&[
            PipelineShaderStageCreateInfo::new(vs.clone()),
            PipelineShaderStageCreateInfo::new(fs.clone()),
        ])
        .into_pipeline_layout_create_info(device.clone())?;
        layout.set_layouts[0] = mesh_set;
        let mask_layout = PipelineLayout::new(device.clone(), layout)?;
        let vertices = [Vertex3D::per_vertex(), InstanceInput::per_instance()].definition(&vs)?;
        let (mask_pipeline, mask_layout) =
            PassPipelineBuilder::new(device.clone(), mask_render_pass.clone(), vs, fs)
                .layout(mask_layout)
                .vertex_input(vertices)
                .blend(AttachmentBlend {
                    src_color_blend_factor: BlendFactor::One,
                    dst_color_blend_factor: BlendFactor::One,
                    color_blend_op: BlendOp::Max,
                    src_alpha_blend_factor: BlendFactor::One,
                    dst_alpha_blend_factor: BlendFactor::One,
                    alpha_blend_op: BlendOp::Max,
                })
                .build()?;

        let vs = outline_vs::load(device.clone())?;
        let fs = outline_fs::load(device.clone())?;
        let (pipeline, layout) = PassPipelineBuilder::new(
            device.clone(),
            render_pass,
            vs.entry_point("main").ok_or(NO_MAIN)?,
            fs.entry_point("main").ok_or(NO_MAIN)?,
        )
        // The render pass has a depth, so this has to be said.
        .depth(DepthState {
            compare_op: CompareOp::Always,
            write_enable: false,
        })
        // The picture's own alpha stays as it is.
        .blend(AttachmentBlend {
            src_alpha_blend_factor: BlendFactor::Zero,
            dst_alpha_blend_factor: BlendFactor::One,
            ..AttachmentBlend::alpha()
        })
        .build()?;

        let sampler = Sampler::new(
            device,
            SamplerCreateInfo {
                mag_filter: Filter::Linear,
                min_filter: Filter::Linear,
                address_mode: [SamplerAddressMode::ClampToEdge; 3],
                ..Default::default()
            },
        )?;
        Ok(Self {
            mask_render_pass,
            mask_pipeline,
            mask_layout,
            pipeline,
            layout,
            sampler,
            depth_set: None,
            mask: None,
            instances: Default::default(),
        })
    }

    pub fn mask_pipeline(&self) -> Arc<GraphicsPipeline> {
        self.mask_pipeline.clone()
    }

    pub fn mask_layout(&self) -> Arc<PipelineLayout> {
        self.mask_layout.clone()
    }

    pub fn pipeline(&self) -> Arc<GraphicsPipeline> {
        self.pipeline.clone()
    }

    pub fn layout(&self) -> Arc<PipelineLayout> {
        self.layout.clone()
    }

    /// `None` until `rebind()` runs.
    pub fn depth_set(&self) -> Option<&Arc<DescriptorSet>> {
        self.depth_set.as_ref()
    }

    /// `None` until [`make_mask`](Self::make_mask) runs, and after a resize.
    pub fn mask(&self) -> Option<&OutlineMask> {
        self.mask.as_ref()
    }

    /// For a frame that was recorded and not submitted: Vulkano takes the first
    /// recording that uses an image for the one that gave it its layout.
    pub fn forget_mask(&mut self) {
        self.mask = None;
    }

    /// What the mask draws for `outline`, which has something: the levels that `camera` does,
    /// for the scene's depth tells it what is in front. `slot` is free: no frame on the GPU
    /// uses it.
    pub fn write_draws(
        &mut self,
        allocator: &Arc<GpuAllocator>,
        slot: usize,
        outline: &Outline,
        meshes: &[DrawnMesh],
        camera: &CullView,
    ) -> Result<OutlineDraws, Box<dyn Error>> {
        // One that is too small to draw is outlined whole.
        let level = |drawn: &DrawnInstance| {
            let mesh = meshes.get(drawn.mesh as usize);
            let level = mesh.and_then(|it| camera.levels(&it.bounds, &it.detail, &drawn.model)[0]);
            level.unwrap_or(0)
        };
        let (instances, draws) = draws_of(outline, level);
        let kept = &mut self.instances[slot];
        let buffer = match kept.take() {
            Some(buffer) if buffer.len() >= instances.len() as u64 => buffer,
            _ => Buffer::new_slice(
                allocator.clone(),
                BufferCreateInfo {
                    usage: BufferUsage::VERTEX_BUFFER,
                    ..Default::default()
                },
                AllocationCreateInfo {
                    memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
                        | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
                    ..Default::default()
                },
                instances.len().next_power_of_two().max(64) as u64,
            )?,
        };
        buffer.write()?[..instances.len()].copy_from_slice(&instances);
        *kept = Some(buffer.clone());
        Ok(OutlineDraws {
            instances: buffer,
            draws,
        })
    }

    /// The mask is made for the first outline: a game has none.
    pub fn make_mask(
        &mut self,
        allocator: &Arc<GpuAllocator>,
        descriptor_set_allocator: &Arc<StandardDescriptorSetAllocator>,
        [width, height]: [u32; 2],
    ) -> Result<(), Box<dyn Error>> {
        if self.mask.is_some() {
            return Ok(());
        }
        let image = Image::new(
            allocator.clone(),
            ImageCreateInfo {
                format: Format::R8G8B8A8_UNORM,
                extent: [width, height, 1],
                usage: ImageUsage::COLOR_ATTACHMENT | ImageUsage::SAMPLED,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )?;
        let view = ImageView::new_default(image)?;
        let set = DescriptorSet::new(
            descriptor_set_allocator.clone(),
            self.layout.set_layouts()[0].clone(),
            [WriteDescriptorSet::image_view_sampler(
                0,
                view.clone(),
                self.sampler.clone(),
            )],
            [],
        )?;
        let framebuffer = Framebuffer::new(
            self.mask_render_pass.clone(),
            FramebufferCreateInfo {
                attachments: vec![view],
                ..Default::default()
            },
        )?;
        self.mask = Some(OutlineMask { framebuffer, set });
        Ok(())
    }
}

impl DeferredPass for OutlinePass {
    fn name(&self) -> &'static str {
        "outline"
    }

    /// The next outline makes one of the new size.
    fn resize(&mut self, _ctx: &PassResizeContext) -> Result<(), RenderError> {
        self.mask = None;
        Ok(())
    }

    fn rebind(&mut self, inputs: &PassInputs) -> Result<(), RenderError> {
        let set = DescriptorSet::new(
            inputs.descriptor_set_allocator.clone(),
            self.mask_layout.set_layouts()[1].clone(),
            [WriteDescriptorSet::image_view_sampler(
                0,
                inputs.gbuffer_depth.clone(),
                // It does not filter, which not every GPU can do with a depth.
                inputs.ssao_sampler.clone(),
            )],
            [],
        )
        .map_err(|e| RenderError::from(Box::<dyn Error>::from(e)))?;
        self.depth_set = Some(set);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Mat4;

    #[test]
    fn a_level_of_a_mesh_is_drawn_once_for_each_kind_of_line() {
        let drawn = |list: &[(u32, u32)]| {
            let drawn = list.iter();
            drawn
                .map(|&(instance, mesh)| DrawnInstance {
                    instance,
                    mesh,
                    model: Mat4::IDENTITY,
                })
                .collect()
        };
        let outline = Outline {
            first: drawn(&[(4, 1), (5, 0), (9, 1)]),
            others: drawn(&[(2, 1), (7, 1), (1, 1)]),
            ..Default::default()
        };
        let (instances, draws) = draws_of(&outline, |it| usize::from(it.instance == 2));
        let instances: Vec<_> = instances.iter().map(|i| i.instance).collect();
        assert_eq!(instances, [5, 4, 9, 1, 7, 2]);
        let draws: Vec<_> = draws
            .into_iter()
            .map(|draw| (draw.is_first, draw.mesh, draw.level, draw.instances))
            .collect();
        assert_eq!(
            draws,
            [
                (true, 0, 0, 0..1),
                (true, 1, 0, 1..3),
                (false, 1, 0, 3..5),
                (false, 1, 1, 5..6)
            ]
        );
    }
}
