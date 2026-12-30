//! Which point and spot lights reach each part of the view.
//!
//! The view is cut into 16×9 tiles, and each of these along the depth into 24 slices.
//! `light_clusters.comp` sets a bit for each light that reaches such a cluster, and the
//! lighting pass goes through the bits of its pixel's cluster (`local_lights.glsl`).
//! The buffer of clusters is one of `FrameSetRing`'s, one per slot, bound with the
//! lights to every pass on the frame set.

use super::frame_uniforms::FrameUniforms;
use crate::engine::camera::CameraView;
use crate::engine::rendering::common::gpu_context::GpuContext;
use crate::engine::rendering::common::readback;
use crate::engine::rendering::rendering_3d::MAX_LOCAL_LIGHTS;
use glam::{Mat4, Vec2, Vec3};
use std::error::Error;
use std::sync::Arc;
use vulkano::buffer::Subbuffer;
use vulkano::command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer};
use vulkano::descriptor_set::DescriptorSet;
use vulkano::device::Device;
use vulkano::image::Image;
use vulkano::pipeline::compute::ComputePipelineCreateInfo;
use vulkano::pipeline::layout::PipelineDescriptorSetLayoutCreateInfo;
use vulkano::pipeline::{
    ComputePipeline, PipelineBindPoint, PipelineLayout, PipelineShaderStageCreateInfo,
};

pub mod light_clusters_cs {
    vulkano_shaders::shader! {
        ty: "compute",
        path: "src/engine/rendering/shaders/deferred/light_clusters.comp",
    }
}
pub use light_clusters_cs::{LightCluster, LocalLight as GpuLight, LocalLights};

/// `CLUSTERS` and `SLICES_PER_DOUBLING` of `local_lights.glsl`; a test below compares them.
const CLUSTERS: [usize; 3] = [16, 9, 24];
pub const CLUSTER_COUNT: usize = CLUSTERS[0] * CLUSTERS[1] * CLUSTERS[2];
const SLICES_PER_DOUBLING: f32 = 2.3;

/// A cluster has a bit for each of `MAX_LOCAL_LIGHTS` lights, in words of 32, and a word
/// of bits for those words: `LIGHT_WORDS` of the shader must follow `MAX_LOCAL_LIGHTS`.
const _: () = assert!(size_of::<LightCluster>() == size_of::<u32>() * (1 + MAX_LOCAL_LIGHTS / 32));

/// How many clusters a group of `light_clusters.comp` writes, its `local_size_x`. Whole
/// groups have to cover them.
const GROUP: usize = 64;
const _: () = assert!(CLUSTER_COUNT.is_multiple_of(GROUP));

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

    /// `set` is the frame's, `camera` its camera.
    pub fn record(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        set: Arc<DescriptorSet>,
        camera: &CameraView,
    ) -> Result<(), Box<dyn Error>> {
        builder
            .bind_pipeline_compute(self.pipeline.clone())?
            .bind_descriptor_sets(PipelineBindPoint::Compute, self.layout.clone(), 0, set)?
            .push_constants(
                self.layout.clone(),
                0,
                light_clusters_cs::ClusterParams {
                    view: camera.camera_from_relative.to_cols_array_2d(),
                    far: camera.far,
                },
            )?;
        // SAFETY: each of the shader's invocations writes the cluster with its number,
        // and the buffer has them all.
        unsafe { builder.dispatch([(CLUSTER_COUNT / GROUP) as u32, 1, 1]) }?;
        Ok(())
    }
}

/// The clusters of a recorded frame, to look at once the GPU is done.
pub struct DrawnClusters {
    pub clusters: Subbuffer<[LightCluster]>,
    pub depth: Arc<Image>,
    pub uniforms: FrameUniforms,
}

/// What [`DrawnClusters::check`] saw.
#[derive(Debug, Clone, Copy)]
pub struct CheckedClusters {
    /// The lights of the fullest cluster.
    pub most_lights: u32,
    /// The pixels that something was drawn on. Without any, nothing was checked.
    pub pixels: usize,
}

impl DrawnClusters {
    /// Fails if a pixel gets light from one of `lights`, which are relative to the camera,
    /// that its cluster does not have. At a border between clusters each of them has to
    /// have it, since rounding decides which one the pixel reads.
    pub fn check(
        &self,
        gpu: &GpuContext,
        lights: &[GpuLight],
    ) -> Result<CheckedClusters, Box<dyn Error>> {
        let mut copies = readback::commands(gpu)?;
        let clusters = readback::copy_to_host(gpu, &mut copies, &self.clusters)?;
        let depth = readback::copy_image_to_host(gpu, &mut copies, &self.depth)?;
        readback::submit_and_wait(gpu, copies)?;
        let clusters = clusters.read()?;
        let depth: Vec<f32> = bytemuck::pod_collect_to_vec(&depth.read()?);
        if let Some(cluster) = clusters.iter().position(|c| !is_whole(c, lights.len())) {
            return Err(format!("the masks of cluster {cluster} do not agree").into());
        }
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
                // Of a spot light, whether any of it is ahead.
                let axis = Vec3::from(light.direction);
                let ahead = (low - position) * axis;
                let ahead = ahead.max((high - position) * axis).element_sum();
                let behind = light.outer_cos >= 0.0 && ahead < -1e-3 * light.radius;
                if !near || behind || cluster.lights[i / 32] >> (i % 32) & 1 == 1 {
                    continue;
                }
                if let Some(point) = points.iter().find(|point| reaches(light, **point)) {
                    return Err(format!(
                        "light {i} reaches the point {point}, and its cluster does not have it"
                    )
                    .into());
                }
            }
        }
        let count = |cluster: &LightCluster| cluster.lights.iter().map(|w| w.count_ones()).sum();
        Ok(CheckedClusters {
            most_lights: clusters.iter().map(count).max().unwrap_or(0),
            pixels: depth.iter().filter(|depth| **depth != 0.0).count(),
        })
    }

    /// By cluster: the points of the pixels that may read it, relative to the camera.
    fn points(&self, depth: &[f32]) -> Vec<Vec<Vec3>> {
        let [width, height, _] = self.depth.extent();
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
            for cluster in clusters_of(uv, 1.0 / point.w) {
                points[cluster].push(point.truncate() / point.w);
            }
        }
        points
    }
}

// The CPU's copies of the shader's math, for the check. The test below holds only the
// constants to the shader: a change to a formula goes in both places.

/// Whether `words` says which of the others have a bit, and none has one that stands for
/// no light.
fn is_whole(cluster: &LightCluster, lights: usize) -> bool {
    let mut words = 0;
    for (i, bits) in cluster.lights.iter().enumerate() {
        words |= u32::from(*bits != 0) << i;
        let here = lights.saturating_sub(i * 32);
        if here < 32 && bits >> here != 0 {
            return false;
        }
    }
    words == cluster.words
}

/// `light_cluster` of `local_lights.glsl`; both sides of a border that a pixel is on.
fn clusters_of(uv: Vec2, depth: f32) -> impl Iterator<Item = usize> {
    /// In clusters. The GPU may round otherwise.
    const BORDER: f32 = 2e-5;
    let [columns, rows, slices] = CLUSTERS;
    let sides = |at: f32, count: usize| {
        let side = |at: f32| (at.max(0.0) as usize).min(count - 1);
        side(at - BORDER)..=side(at + BORDER)
    };
    let slice = depth.max(1e-4).log2() * SLICES_PER_DOUBLING + 1.0;
    let columns_of = sides(uv.x * columns as f32, columns);
    let rows_of = sides(uv.y * rows as f32, rows);
    sides(slice, slices).flat_map(move |slice| {
        let columns_of = columns_of.clone();
        rows_of.clone().flat_map(move |row| {
            let first = (slice * rows + row) * columns;
            columns_of.clone().map(move |column| first + column)
        })
    })
}

/// If a point, relative to the camera as the light is, gets any of it: the cutoff of
/// `from_local_light` in `lighting.frag`.
fn reaches(light: &GpuLight, point: Vec3) -> bool {
    let away = point - Vec3::from(light.position);
    let distance = away.length();
    let cos = away.dot(light.direction.into()) / distance.max(1e-4);
    distance < light.radius && cos > light.outer_cos
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rendering::rendering_3d::deferred::frame_uniforms::{
        LIGHT_CLUSTERS_BINDING, LOCAL_LIGHTS_BINDING,
    };

    #[test]
    fn a_cluster_with_masks_that_do_not_agree_is_noticed() {
        let mut cluster = LightCluster {
            words: 0b101,
            lights: [0; 32],
        };
        (cluster.lights[0], cluster.lights[2]) = (1, 0b1000);
        assert!(is_whole(&cluster, 68) && is_whole(&cluster, 1024));
        assert!(!is_whole(&cluster, 67), "light 67 is not one of 67");
        for words in [0, 0b1, 0b111] {
            assert!(!is_whole(&LightCluster { words, ..cluster }, 68));
        }
    }

    #[test]
    fn a_pixel_on_a_border_belongs_to_both_sides() {
        let of = |x, y, depth| clusters_of(Vec2::new(x, y), depth).collect::<Vec<_>>();
        // The middle of a tile, and the first slice.
        assert_eq!(of(1.5 / 16.0, 0.5 / 9.0, 0.5), [1]);
        assert_eq!(of(1.0 / 16.0, 0.5 / 9.0, 0.5), [0, 1]);
        assert_eq!(of(1.5 / 16.0, 0.5 / 9.0, 1.0), [1, 16 * 9 + 1]);
        assert_eq!(of(1.0 / 16.0, 1.0 / 9.0, 1.0).len(), 8);
        assert_eq!(of(1.0, 1.0, 1e6), [CLUSTER_COUNT - 1]);
    }

    /// The shader has its own copy of the layout, in its text.
    #[test]
    fn the_shader_cuts_the_view_as_rust_does() {
        let glsl = include_str!("../../shaders/deferred/local_lights.glsl");
        let [columns, rows, slices] = CLUSTERS;
        let clusters = format!("const uvec3 CLUSTERS = uvec3({columns}, {rows}, {slices});");
        let slicing = format!("const float SLICES_PER_DOUBLING = {SLICES_PER_DOUBLING};");
        assert!(glsl.contains(&clusters), "{clusters}");
        assert!(glsl.contains(&slicing), "{slicing}");
        for (name, binding) in [
            ("LOCAL_LIGHTS_BINDING", LOCAL_LIGHTS_BINDING),
            ("LIGHT_CLUSTERS_BINDING", LIGHT_CLUSTERS_BINDING),
        ] {
            let define = format!("#define {name} {binding}");
            // By lines: a Windows checkout may end them with "\r\n".
            assert!(glsl.lines().any(|line| line == define), "{define}");
        }
    }
}
