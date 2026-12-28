//! Works out the sky of a frame by direction, for whoever reads it (`sky.glsl`).

use super::frame_uniforms::FrameUniformRing;
use crate::engine::rendering::rendering_3d::Atmosphere;
use crate::engine::rendering::rendering_3d::SkyLight;
use std::error::Error;
use std::sync::Arc;
use vulkano::command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer};
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::descriptor_set::DescriptorSet;
use vulkano::device::Device;
use vulkano::pipeline::compute::ComputePipelineCreateInfo;
use vulkano::pipeline::layout::PipelineDescriptorSetLayoutCreateInfo;
use vulkano::pipeline::{
    ComputePipeline, PipelineBindPoint, PipelineLayout, PipelineShaderStageCreateInfo,
};

pub mod sky_view_cs {
    vulkano_shaders::shader! {
        ty: "compute",
        path: "src/engine/rendering/shaders/deferred/sky_view.comp",
    }
}
pub use sky_view_cs::{Sky as SkyUniforms, SkyTables, SkyView};

/// `SKY_VIEW` of `sky.glsl`, and how many of it a group of `sky_view.comp` works out.
const VIEW: [u32; 2] = [128, 64];
const GROUP: [u32; 2] = [8, 8];
const _: () = assert!(size_of::<SkyView>() == (VIEW[0] * VIEW[1]) as usize * 16);

/// The sky of a frame, as its packet carries it.
#[derive(Debug, Clone)]
pub struct DrawnSky {
    pub air: Arc<Atmosphere>,
    pub light: SkyLight,
}

pub struct SkyPass {
    pipeline: Arc<ComputePipeline>,
    layout: Arc<PipelineLayout>,
    /// For each slot of the frame uniforms.
    sets: Vec<Arc<DescriptorSet>>,
}

impl SkyPass {
    pub fn new(
        device: Arc<Device>,
        frame: &FrameUniformRing,
        descriptor_sets: &Arc<StandardDescriptorSetAllocator>,
    ) -> Result<Self, Box<dyn Error>> {
        let main = sky_view_cs::load(device.clone())?
            .entry_point("main")
            .ok_or("sky_view: no shader")?;
        let stage = PipelineShaderStageCreateInfo::new(main);
        let layout = PipelineLayout::new(
            device.clone(),
            PipelineDescriptorSetLayoutCreateInfo::from_stages([&stage])
                .into_pipeline_layout_create_info(device.clone())?,
        )?;
        let info = ComputePipelineCreateInfo::stage_layout(stage, layout.clone());
        Ok(Self {
            pipeline: ComputePipeline::new(device, None, info)?,
            sets: frame.sets(descriptor_sets, &layout, 0)?,
            layout,
        })
    }

    pub fn record(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        slot: usize,
    ) -> Result<(), Box<dyn Error>> {
        let set = self.sets[slot].clone();
        builder
            .bind_pipeline_compute(self.pipeline.clone())?
            .bind_descriptor_sets(PipelineBindPoint::Compute, self.layout.clone(), 0, set)?;
        // SAFETY: each invocation writes the colour with its own number, and the buffer
        // has one for each: the groups cover `VIEW` exactly.
        unsafe { builder.dispatch([VIEW[0] / GROUP[0], VIEW[1] / GROUP[1], 1]) }?;
        Ok(())
    }
}
