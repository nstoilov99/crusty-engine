//! What the lighting pass's own functions say of points of the world.

use super::Stage;
use crate::engine::rendering::rendering_3d::shadow::CASCADES;
use glam::Vec3;
use light_trace::Point;
use std::sync::Arc;
use vulkano::buffer::{Buffer, BufferContents, BufferCreateInfo, BufferUsage};
use vulkano::command_buffer::{
    AutoCommandBufferBuilder, CommandBufferUsage, PrimaryCommandBufferAbstract,
};
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::pipeline::compute::ComputePipelineCreateInfo;
use vulkano::pipeline::layout::PipelineDescriptorSetLayoutCreateInfo;
use vulkano::pipeline::{
    ComputePipeline, Pipeline, PipelineBindPoint, PipelineLayout, PipelineShaderStageCreateInfo,
};
use vulkano::sync::GpuFuture;

mod probe_cs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/light_at_points.comp.spv",
    }
}

/// What the shader says of a point.
#[derive(Clone, Copy, Debug)]
pub struct Shade {
    /// How much of the sun it gets.
    pub sun: f32,
    pub looks: [f32; 4],
    /// `indirect_light`, before the surface's color.
    pub indirect: Vec3,
    /// How much of its shadow each cascade gives.
    pub cascades: [f32; CASCADES],
}

impl Shade {
    /// Which cascade the shadow is from. 1.25 is three parts of cascade 1 and one of
    /// cascade 2; [`CASCADES`] is none.
    pub fn cascade(&self) -> f32 {
        let given: f32 = self.cascades.iter().sum();
        let of_each = (0..).zip(self.cascades).map(|(i, share)| i as f32 * share);
        of_each.sum::<f32>() + (1.0 - given) * CASCADES as f32
    }
}

pub struct Probe {
    pipeline: Arc<ComputePipeline>,
}

impl Probe {
    pub fn new(stage: &Stage) -> Self {
        let device = stage.gpu.device.clone();
        let shader = probe_cs::load(device.clone()).expect("a shader");
        let entry = shader.entry_point("main").expect("main");
        let shader = PipelineShaderStageCreateInfo::new(entry);
        let layout = PipelineDescriptorSetLayoutCreateInfo::from_stages([&shader])
            .into_pipeline_layout_create_info(device.clone())
            .expect("a layout");
        let layout = PipelineLayout::new(device.clone(), layout).expect("a layout");
        let info = ComputePipelineCreateInfo::stage_layout(shader, layout);
        let pipeline = ComputePipeline::new(device, None, info).expect("a pipeline");
        Self { pipeline }
    }

    /// What the shader says of each point in the frame that `stage` drew last.
    pub fn shades(&self, stage: &Stage, points: &[Point]) -> Vec<Shade> {
        let gpu = &stage.gpu;
        let points = points.iter().map(|point| probe_cs::Point {
            position: point.position.extend(1.0).into(),
            normal: point.normal.extend(0.0).into(),
        });
        let points = buffer(stage, points);
        let nothing = probe_cs::Shade {
            cascades: [-1.0; 4],
            indirect: [-1.0; 3],
            sun: -1.0,
            looks: [-1.0; 4],
        };
        let shades = buffer(stage, (0..points.len() as usize).map(|_| nothing));
        let shadow_pass = &stage.renderer.shadow_pass;
        let layouts = self.pipeline.layout().set_layouts();
        let set = |index: usize, writes: Vec<WriteDescriptorSet>| {
            let allocator = gpu.descriptor_set_allocator.clone();
            DescriptorSet::new(allocator, layouts[index].clone(), writes, []).expect("a set")
        };
        let (map, sampler) = (shadow_pass.shadow_map(), shadow_pass.shadow_sampler());
        let frame = &stage.renderer.frame_set;
        let frame = frame.sets(&gpu.descriptor_set_allocator, self.pipeline.layout(), 2);
        let sets = [
            set(
                0,
                vec![
                    WriteDescriptorSet::buffer(0, points.clone()),
                    WriteDescriptorSet::buffer(1, shades.clone()),
                ],
            ),
            set(
                1,
                vec![WriteDescriptorSet::image_view_sampler(0, map, sampler)],
            ),
            frame.expect("sets").swap_remove(stage.slot),
            (stage.renderer.hearth)
                .set_for(&gpu.descriptor_set_allocator, &layouts[3])
                .expect("a set"),
        ];
        let to_sun = -Vec3::from(stage.light.directional_light_dir).normalize();
        let four = |[r, g, b]: [f32; 3]| [r, g, b, 0.0];
        let light = probe_cs::Light {
            to_sun: to_sun.into(),
            shadow_normal_offset: stage.light.shadow_normal_offset,
            ambient_above: four(stage.light.ambient_above),
            ambient_below: four(stage.light.ambient_below),
        };
        let mut builder = AutoCommandBufferBuilder::primary(
            gpu.command_buffer_allocator.clone(),
            gpu.queue.queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )
        .expect("a builder");
        let layout = self.pipeline.layout().clone();
        builder
            .bind_pipeline_compute(self.pipeline.clone())
            .expect("bound")
            .bind_descriptor_sets(PipelineBindPoint::Compute, layout.clone(), 0, sets.to_vec())
            .expect("bound")
            .push_constants(layout, 0, light)
            .expect("pushed");
        // SAFETY: the shader stops at the end of the points, and there are as many shades.
        unsafe { builder.dispatch([points.len().div_ceil(64) as u32, 1, 1]) }.expect("dispatched");
        builder
            .build()
            .expect("recorded")
            .execute(gpu.queue.clone())
            .expect("submitted")
            .then_signal_fence_and_flush()
            .expect("flushed")
            .wait(None)
            .expect("done");
        let shades = shades.read().expect("read");
        let shade = |shade: &probe_cs::Shade| Shade {
            sun: shade.sun,
            looks: shade.looks,
            indirect: shade.indirect.into(),
            cascades: shade.cascades,
        };
        let shades: Vec<_> = shades.iter().map(shade).collect();
        assert!(shades.iter().all(|shade| shade.sun >= 0.0), "all of them");
        shades
    }
}

fn buffer<T: BufferContents>(
    stage: &Stage,
    items: impl ExactSizeIterator<Item = T>,
) -> vulkano::buffer::Subbuffer<[T]> {
    Buffer::from_iter(
        stage.gpu.memory_allocator.clone(),
        BufferCreateInfo {
            usage: BufferUsage::STORAGE_BUFFER,
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
                | MemoryTypeFilter::HOST_RANDOM_ACCESS,
            ..Default::default()
        },
        items,
    )
    .expect("a buffer")
}
