//! Works out the sky of a frame by direction, for whoever reads it (`sky.glsl`).

use super::frame_uniforms::FrameSetRing;
use crate::engine::ecs::components::Sky;
use crate::engine::ecs::sky::checked_sky;
use crate::engine::rendering::rendering_3d::{Atmosphere, SkyLight, REST_TABLE, SUN_TABLE};
use glam::Vec3;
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
const VIEW: [u32; 2] = [128, 128];
const GROUP: [u32; 2] = [8, 8];
const _: () = assert!(size_of::<SkyView>() == (VIEW[0] * VIEW[1]) as usize * 16);

/// The sky of a frame, as its packet carries it.
#[derive(Debug, Clone)]
pub struct DrawnSky {
    /// The same `Arc` for as long as the air is the same: its tables go to the GPU when
    /// this is another one.
    pub air: Arc<Atmosphere>,
    pub light: SkyLight,
    fog: Fog,
}

/// The fog of a [`Sky`], in the numbers the shader takes.
#[derive(Debug, Clone, Copy)]
struct Fog {
    /// How much of the light a metre of it takes, up to `base`.
    thickness: f32,
    base: f32,
    /// The metres over which it thins to 1/e, from the base up.
    falloff: f32,
}

impl Fog {
    fn new(sky: &Sky) -> Self {
        let sky = checked_sky(sky);
        Self {
            thickness: sky.fog / 1000.0,
            base: sky.fog_base,
            falloff: sky.fog_falloff,
        }
    }
}

impl DrawnSky {
    /// `air` is the one of `sky`, `sun` as [`Atmosphere::light`] has it.
    pub fn new(air: Arc<Atmosphere>, sky: &Sky, sun: Vec3) -> Self {
        Self {
            light: air.light(sky, sun),
            fog: Fog::new(sky),
            air,
        }
    }

    pub fn uniforms(&self) -> SkyUniforms {
        let (light, air) = (&self.light, self.air.at_the_ground());
        SkyUniforms {
            to_sun: light.path.to_sun.into(),
            exists: 1,
            above_air: light.above_air.into(),
            haze_scatters: air.haze_scatters,
            disc: light.disc.into(),
            haze_lost: air.haze_lost,
            night: light.night.into(),
            fog: self.fog.thickness,
            air_scatters: air.scatters.into(),
            fog_base: self.fog.base,
            ozone_absorbs: air.ozone_absorbs.into(),
            fog_falloff: self.fog.falloff,
        }
    }
}

const fn texels(table: [usize; 2]) -> usize {
    table[0] * table[1]
}
const _: () = assert!(size_of::<SkyTables>() == (texels(SUN_TABLE) + texels(REST_TABLE)) * 16);

impl SkyTables {
    pub fn write(&mut self, air: &Atmosphere) {
        let [sun, rest] = air.tables();
        for (to, from) in [(&mut self.sun[..], sun), (&mut self.rest[..], rest)] {
            for (to, from) in to.iter_mut().zip(from) {
                *to = from.extend(0.0).into();
            }
        }
    }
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
        frame: &FrameSetRing,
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

#[cfg(test)]
mod tests {
    use super::{GROUP, VIEW};

    /// With larger groups the dispatch would write past the end of the view.
    #[test]
    fn the_shader_has_the_same_sizes() {
        let sky_view = include_str!("../../shaders/deferred/sky_view.comp");
        let [x, y] = GROUP;
        let line = format!("layout(local_size_x = {x}, local_size_y = {y}) in;");
        assert!(sky_view.contains(&line), "{line}");
        let sky = include_str!("../../shaders/deferred/sky.glsl");
        let [x, y] = VIEW;
        let line = format!("const uvec2 SKY_VIEW = uvec2({x}, {y});");
        assert!(sky.contains(&line), "{line}");
    }
}
