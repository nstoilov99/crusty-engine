//! Which point and spot lights reach each part of the view.
//!
//! The view is cut into 16×9 tiles, and each of these along the depth into 24 slices.
//! `light_clusters.comp` sets a bit for each light that reaches such a cluster, and the
//! lighting pass goes through the bits of its pixel's cluster (`local_lights.glsl`).

use super::frame_uniforms::FrameUniforms;
use crate::engine::rendering::common::gpu_context::{lock_queue_submit, GpuContext};
use crate::engine::rendering::render_thread::read_back;
use crate::engine::rendering::rendering_3d::gpu_cull::copy_to_host;
use glam::{Mat4, Vec2, Vec3, Vec4};
use std::error::Error;
use std::sync::Arc;
use vulkano::buffer::Subbuffer;
use vulkano::command_buffer::{
    AutoCommandBufferBuilder, CommandBufferUsage, PrimaryAutoCommandBuffer,
    PrimaryCommandBufferAbstract,
};
use vulkano::descriptor_set::DescriptorSet;
use vulkano::device::Device;
use vulkano::image::Image;
use vulkano::pipeline::compute::ComputePipelineCreateInfo;
use vulkano::pipeline::layout::PipelineDescriptorSetLayoutCreateInfo;
use vulkano::pipeline::{
    ComputePipeline, PipelineBindPoint, PipelineLayout, PipelineShaderStageCreateInfo,
};
use vulkano::sync::GpuFuture;

pub mod light_clusters_cs {
    vulkano_shaders::shader! {
        ty: "compute",
        path: "src/engine/rendering/shaders/deferred/light_clusters.comp",
    }
}
pub use light_clusters_cs::{LightCluster, LocalLight as GpuLight, LocalLights};

/// `CLUSTERS` and `SLICES_PER_DOUBLING` of `local_lights.glsl`.
const CLUSTERS: [usize; 3] = [16, 9, 24];
pub const CLUSTER_COUNT: usize = CLUSTERS[0] * CLUSTERS[1] * CLUSTERS[2];
const SLICES_PER_DOUBLING: f32 = 2.3;

pub struct LightClusterPass {
    pipeline: Arc<ComputePipeline>,
    layout: Arc<PipelineLayout>,
}

impl LightClusterPass {
    pub fn new(device: Arc<Device>) -> Result<Self, Box<dyn Error>> {
        let main = light_clusters_cs::load(device.clone())?
            .entry_point("main")
            .ok_or("light_clusters: no shader")?;
        let stage = PipelineShaderStageCreateInfo::new(main);
        let layout = PipelineLayout::new(
            device.clone(),
            PipelineDescriptorSetLayoutCreateInfo::from_stages([&stage])
                .into_pipeline_layout_create_info(device.clone())?,
        )?;
        let info = ComputePipelineCreateInfo::stage_layout(stage, layout.clone());
        Ok(Self {
            pipeline: ComputePipeline::new(device, None, info)?,
            layout,
        })
    }

    pub fn layout(&self) -> &Arc<PipelineLayout> {
        &self.layout
    }

    /// `set` is the frame's, `view` its camera's (`CameraView::view`).
    pub fn record(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        set: Arc<DescriptorSet>,
        view: Mat4,
    ) -> Result<(), Box<dyn Error>> {
        builder
            .bind_pipeline_compute(self.pipeline.clone())?
            .bind_descriptor_sets(PipelineBindPoint::Compute, self.layout.clone(), 0, set)?
            .push_constants(
                self.layout.clone(),
                0,
                light_clusters_cs::ClusterParams {
                    view: view.to_cols_array_2d(),
                },
            )?;
        // SAFETY: each of the shader's invocations writes the cluster with its number,
        // and the buffer has them all.
        unsafe { builder.dispatch([CLUSTER_COUNT as u32 / 64, 1, 1]) }?;
        Ok(())
    }
}

/// The clusters of a recorded frame, to look at once the GPU is done.
pub struct DrawnClusters {
    pub clusters: Subbuffer<[LightCluster]>,
    pub depth: Arc<Image>,
    pub uniforms: FrameUniforms,
}

impl DrawnClusters {
    /// Fails if a pixel gets light from one of `lights`, which are relative to the camera,
    /// that its cluster does not have. Returns the lights of the fullest cluster.
    pub fn check(&self, gpu: &GpuContext, lights: &[GpuLight]) -> Result<u32, Box<dyn Error>> {
        let clusters = self.read_clusters(gpu)?;
        let depth: Vec<f32> = bytemuck::pod_collect_to_vec(&read_back(gpu, &self.depth)?);
        let points = self.points(&depth);
        for (cluster, points) in clusters.iter().zip(points) {
            let Some(first) = points.first() else {
                continue;
            };
            let low = points.iter().fold(*first, |low, point| low.min(*point));
            let high = points.iter().fold(*first, |high, point| high.max(*point));
            for (i, light) in lights.iter().enumerate() {
                let position = Vec3::from(light.position);
                let near = position.clamp(low, high).distance(position) <= light.radius;
                if !near || cluster.lights[i / 32] >> (i % 32) & 1 == 1 {
                    continue;
                }
                if let Some(point) = points.iter().find(|point| light.reaches(**point)) {
                    return Err(format!(
                        "light {i} reaches the point {point}, and its cluster does not have it"
                    )
                    .into());
                }
            }
        }
        let count = |cluster: &LightCluster| cluster.lights.iter().map(|w| w.count_ones()).sum();
        Ok(clusters.iter().map(count).max().unwrap_or(0))
    }

    fn read_clusters(&self, gpu: &GpuContext) -> Result<Vec<LightCluster>, Box<dyn Error>> {
        let mut builder = AutoCommandBufferBuilder::primary(
            gpu.command_buffer_allocator.clone(),
            gpu.queue.queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )?;
        let clusters = copy_to_host(gpu, &mut builder, &self.clusters)?;
        let done = builder.build()?.execute(gpu.queue.clone())?;
        let fence = {
            let _submit_guard = lock_queue_submit();
            done.then_signal_fence_and_flush()?
        };
        fence.wait(None)?;
        let clusters = clusters.read()?.to_vec();
        Ok(clusters)
    }

    /// By cluster: the points that the pixels in it show, relative to the camera.
    fn points(&self, depth: &[f32]) -> Vec<Vec<Vec3>> {
        let [width, height, _] = self.depth.extent();
        let clip_from_relative = Mat4::from_cols_array_2d(&self.uniforms.clip_from_relative);
        let relative_from_clip = Mat4::from_cols_array_2d(&self.uniforms.relative_from_clip);
        let mut points = vec![Vec::new(); CLUSTER_COUNT];
        for (pixel, &depth) in (0u32..).zip(depth) {
            // Nothing was drawn there.
            if depth == 0.0 {
                continue;
            }
            let at = Vec2::new((pixel % width) as f32, (pixel / width) as f32);
            let uv = (at + 0.5) / Vec2::new(width as f32, height as f32);
            let clip = (uv * 2.0 - 1.0).extend(depth).extend(1.0);
            let point = relative_from_clip * clip;
            let point = point.truncate() / point.w;
            let ahead = (clip_from_relative * Vec4::from((point, 1.0))).w;
            points[cluster_of(uv, ahead)].push(point);
        }
        points
    }
}

/// `light_cluster` of the shader.
fn cluster_of(uv: Vec2, depth: f32) -> usize {
    let [columns, rows, slices] = CLUSTERS;
    let column = ((uv.x * columns as f32) as usize).min(columns - 1);
    let row = ((uv.y * rows as f32) as usize).min(rows - 1);
    let after_first = (depth.max(1e-4).log2() * SLICES_PER_DOUBLING).max(-1.0);
    let slice = ((after_first.floor() + 1.0) as usize).min(slices - 1);
    (slice * rows + row) * columns + column
}
