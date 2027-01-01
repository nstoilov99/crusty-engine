//! Spike of M20.2, thrown away: the probes on the GPU.

use crate::engine::rendering::rendering_3d::{Atmosphere, SkyLight};
use crate::engine::world::pool::{directions, nearest_table, Pool};
use crate::engine::rendering::common::GpuAllocator;
use glam::Vec3;
use std::error::Error;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use vulkano::buffer::{Buffer, BufferCreateInfo, BufferUsage, Subbuffer};
use vulkano::command_buffer::allocator::StandardCommandBufferAllocator;
use vulkano::command_buffer::{
    AutoCommandBufferBuilder, CommandBufferUsage, CopyBufferInfo, PrimaryAutoCommandBuffer,
    PrimaryCommandBufferAbstract,
};
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::descriptor_set::layout::DescriptorSetLayout;
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::device::{Device, Queue};
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::pipeline::compute::ComputePipelineCreateInfo;
use vulkano::pipeline::layout::PipelineDescriptorSetLayoutCreateInfo;
use vulkano::pipeline::{
    ComputePipeline, Pipeline, PipelineBindPoint, PipelineLayout, PipelineShaderStageCreateInfo,
};
use vulkano::sync::GpuFuture;

mod light_cs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/hearth_light.comp.spv",
    }
}

pub struct HearthPass {
    pipeline: Arc<ComputePipeline>,
    buffers: Vec<Subbuffer<[u32]>>,
    count: u32,
    set: Arc<DescriptorSet>,
    /// For the lighting pass.
    pub read_set: Arc<DescriptorSet>,
    round: AtomicU32,
    /// One in so many probes gets its light in a frame.
    pub every: u32,
}

/// What they are made with.
pub struct Gpu<'a> {
    pub device: Arc<Device>,
    pub queue: Arc<Queue>,
    pub allocator: Arc<GpuAllocator>,
    pub commands: Arc<StandardCommandBufferAllocator>,
    pub sets: &'a Arc<StandardDescriptorSetAllocator>,
}

impl HearthPass {
    /// Without a pool it only fills the lighting pass's set.
    pub fn new(
        gpu: &Gpu,
        reader: &Arc<DescriptorSetLayout>,
        pool: Option<&Pool>,
        sky: impl Fn(Vec3) -> Vec3,
    ) -> Result<Self, Box<dyn Error>> {
        let nothing = Pool::default();
        let is_on = u32::from(pool.is_some());
        let pool = pool.unwrap_or(&nothing);
        let count = pool.places.len() as u32;
        let mut head: Vec<u32> = Vec::new();
        head.extend(pool.origin.to_array().map(|it| it as u32));
        head.push(is_on);
        head.extend(pool.blocks.to_array().map(|it| it as u32));
        head.push(count);
        let directions = directions();
        for it in directions.iter().copied().chain(directions.iter().map(|it| sky(*it))) {
            head.extend(it.extend(0.0).to_array().map(f32::to_bits));
        }
        head.extend(nearest_table());
        head.extend(&pool.table);
        let light = vec![0; count as usize * 16];
        let all = [&head, &pool.records, &pool.places, &pool.hits, &pool.sun, &light];
        let buffers: Vec<_> = all
            .into_iter()
            .map(|it| device_buffer(gpu, it))
            .collect::<Result<_, _>>()?;

        let main = light_cs::load(gpu.device.clone())?.entry_point("main").ok_or("main")?;
        let stage = PipelineShaderStageCreateInfo::new(main);
        let layout = PipelineLayout::new(
            gpu.device.clone(),
            PipelineDescriptorSetLayoutCreateInfo::from_stages([&stage])
                .into_pipeline_layout_create_info(gpu.device.clone())?,
        )?;
        let info = ComputePipelineCreateInfo::stage_layout(stage, layout.clone());
        let pipeline = ComputePipeline::new(gpu.device.clone(), None, info)?;
        let set = set_of(&buffers, gpu.sets, &layout.set_layouts()[0])?;
        let read_set = set_of(&buffers, gpu.sets, reader)?;
        Ok(Self {
            pipeline,
            count,
            set,
            read_set,
            buffers,
            round: AtomicU32::new(0),
            every: std::env::var("HEARTH_EVERY").map_or(16, |it| it.parse().expect("a number")),
        })
    }

    pub fn is_on(&self) -> bool {
        self.count > 0
    }

    pub fn set_for(
        &self,
        sets: &Arc<StandardDescriptorSetAllocator>,
        layout: &Arc<DescriptorSetLayout>,
    ) -> Result<Arc<DescriptorSet>, Box<dyn Error>> {
        set_of(&self.buffers, sets, layout)
    }

    pub fn record(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        to_sun: Vec3,
        sun: Vec3,
    ) -> Result<(), Box<dyn Error>> {
        let round = self.round.fetch_add(1, Ordering::Relaxed);
        let layout = self.pipeline.layout().clone();
        let push = light_cs::Round {
            to_sun: to_sun.into(),
            first: round % self.every,
            sun: sun.into(),
            every: self.every,
        };
        builder
            .bind_pipeline_compute(self.pipeline.clone())?
            .bind_descriptor_sets(PipelineBindPoint::Compute, layout.clone(), 0, self.set.clone())?
            .push_constants(layout, 0, push)?;
        // SAFETY: a group stops at the end of the probes.
        unsafe { builder.dispatch([self.count.div_ceil(self.every), 1, 1]) }?;
        Ok(())
    }
}

/// The light of an hour, as the sky has it.
pub fn sky_of(air: &Atmosphere, light: &SkyLight) -> impl Fn(Vec3) -> Vec3 {
    let all: Vec<(Vec3, Vec3)> =
        directions().into_iter().map(|it| (it, air.onto_surfaces(light, it))).collect();
    move |along| all.iter().find(|it| it.0 == along).map_or(Vec3::ZERO, |it| it.1)
}

fn set_of(
    buffers: &[Subbuffer<[u32]>],
    sets: &Arc<StandardDescriptorSetAllocator>,
    layout: &Arc<DescriptorSetLayout>,
) -> Result<Arc<DescriptorSet>, Box<dyn Error>> {
    let used = (0..).zip(buffers).filter(|(i, _)| layout.bindings().contains_key(i));
    let writes = used.map(|(i, it)| WriteDescriptorSet::buffer(i, it.clone()));
    Ok(DescriptorSet::new(sets.clone(), layout.clone(), writes, [])?)
}

/// In the GPU's own memory.
fn device_buffer(gpu: &Gpu, words: &[u32]) -> Result<Subbuffer<[u32]>, Box<dyn Error>> {
    let words = if words.is_empty() { &[0; 16][..] } else { words };
    let usage = |usage| BufferCreateInfo { usage, ..Default::default() };
    let on = |memory_type_filter| AllocationCreateInfo { memory_type_filter, ..Default::default() };
    let from = Buffer::from_iter(
        gpu.allocator.clone(),
        usage(BufferUsage::TRANSFER_SRC),
        on(MemoryTypeFilter::PREFER_HOST | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE),
        words.iter().copied(),
    )?;
    let to = Buffer::new_slice::<u32>(
        gpu.allocator.clone(),
        usage(BufferUsage::TRANSFER_DST | BufferUsage::STORAGE_BUFFER),
        on(MemoryTypeFilter::PREFER_DEVICE),
        words.len() as u64,
    )?;
    let mut builder = AutoCommandBufferBuilder::primary(
        gpu.commands.clone(),
        gpu.queue.queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )?;
    builder.copy_buffer(CopyBufferInfo::buffers(from, to.clone()))?;
    builder
        .build()?
        .execute(gpu.queue.clone())?
        .then_signal_fence_and_flush()?
        .wait(None)?;
    Ok(to)
}
