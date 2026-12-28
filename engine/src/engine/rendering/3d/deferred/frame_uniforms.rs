//! The matrices and the lights of one frame, relative to the camera, and the
//! buffers they cross in.

use crate::engine::camera::CameraView;
use crate::engine::rendering::common::GpuAllocator;
use crate::engine::rendering::rendering_3d::shadow::{Cascade, CASCADES};
use crate::engine::rendering::rendering_3d::skinning::PALETTE_RING_REGIONS;
use crate::engine::rendering::rendering_3d::{LocalLight, MAX_LOCAL_LIGHTS};
use glam::{Vec2, Vec3, Vec4};
use std::sync::Arc;
use vulkano::buffer::{Buffer, BufferCreateInfo, BufferUsage, Subbuffer};
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::pipeline::PipelineLayout;

/// The struct that `vulkano_shaders` makes of `frame_uniforms.glsl`, which every
/// shader that reads it includes.
pub use super::geometry_pass::gbuffer_vs::FrameUniforms;
use super::light_clusters::{LightCluster, LocalLights, CLUSTER_COUNT};

impl FrameUniforms {
    /// `cascades` are those of the sun's shadow, `None` when the light casts none.
    /// `last` is the last frame's camera, `None` when nothing is known of it. Both
    /// cameras get this frame's jitter (`camera.jitter`) in their projection.
    pub fn new(
        camera: &CameraView,
        cascades: Option<&[Cascade; CASCADES]>,
        last: Option<&CameraView>,
        render_size: Vec2,
    ) -> Self {
        let clip_from_relative = |view: &CameraView| {
            let mut rotation = view.view;
            rotation.w_axis = Vec4::W;
            view.jittered_projection(camera.jitter, render_size) * rotation
        };
        let has_last = last.is_some();
        let last = last.unwrap_or(camera);
        let last_clip_from_relative = clip_from_relative(last);
        let clip_from_relative = clip_from_relative(camera);
        Self {
            clip_from_relative: clip_from_relative.to_cols_array_2d(),
            relative_from_clip: clip_from_relative.inverse().to_cols_array_2d(),
            shadow_from_relative: cascades.map_or([[[0.0; 4]; 4]; CASCADES], |cascades| {
                cascades.map(|cascade| cascade.clip_from_relative.to_cols_array_2d())
            }),
            shadow_texels: cascades.map_or([0.0; CASCADES], |all| all.map(|c| c.texel)),
            shadow_box_from_clip: cascades.map_or([[0.0; 4]; CASCADES], |all| {
                all.map(|cascade| cascade.box_from_clip.to_array())
            }),
            last_clip_from_relative: last_clip_from_relative.to_cols_array_2d(),
            camera_position: camera.position.into(),
            has_last: has_last.into(),
            last_camera_position: last.position.to_array().into(),
            render_size: render_size.into(),
        }
    }
}

/// One buffer for each slot of the palette ring, whose slots are free when the
/// render thread gets them.
pub const FRAME_SLOTS: usize = PALETTE_RING_REGIONS;

/// The uniforms are binding 0 of their set; the lights and their clusters, where a pass
/// has them, are these (`local_lights.glsl` defines the same names).
pub const LOCAL_LIGHTS_BINDING: u32 = 1;
pub const LIGHT_CLUSTERS_BINDING: u32 = 2;

/// What the passes share in a frame, one of each for each slot.
pub struct FrameUniformRing {
    buffers: Vec<Subbuffer<FrameUniforms>>,
    /// The point and spot lights.
    local_lights: Vec<Subbuffer<LocalLights>>,
    /// Which of them reach what. `LightClusterPass` writes them.
    clusters: Vec<Subbuffer<[LightCluster]>>,
}

impl FrameUniformRing {
    pub fn new(allocator: &Arc<GpuAllocator>) -> Result<Self, Box<dyn std::error::Error>> {
        let memory = || AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
                | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
            ..Default::default()
        };
        let uniforms = |_| {
            Buffer::new_sized(
                allocator.clone(),
                BufferCreateInfo {
                    usage: BufferUsage::UNIFORM_BUFFER,
                    ..Default::default()
                },
                memory(),
            )
        };
        let lights = |_| {
            Buffer::new_unsized(
                allocator.clone(),
                BufferCreateInfo {
                    usage: BufferUsage::STORAGE_BUFFER,
                    ..Default::default()
                },
                memory(),
                MAX_LOCAL_LIGHTS as u64,
            )
        };
        let clusters = |_| {
            Buffer::new_slice(
                allocator.clone(),
                BufferCreateInfo {
                    // `TRANSFER_SRC`: a captured frame's are checked.
                    usage: BufferUsage::STORAGE_BUFFER | BufferUsage::TRANSFER_SRC,
                    ..Default::default()
                },
                AllocationCreateInfo {
                    memory_type_filter: MemoryTypeFilter::PREFER_DEVICE,
                    ..Default::default()
                },
                CLUSTER_COUNT as u64,
            )
        };
        Ok(Self {
            buffers: (0..FRAME_SLOTS).map(uniforms).collect::<Result<_, _>>()?,
            local_lights: (0..FRAME_SLOTS).map(lights).collect::<Result<_, _>>()?,
            clusters: (0..FRAME_SLOTS).map(clusters).collect::<Result<_, _>>()?,
        })
    }

    pub fn write(
        &self,
        slot: usize,
        uniforms: FrameUniforms,
    ) -> Result<(), Box<dyn std::error::Error>> {
        *self.buffers[slot].write()? = uniforms;
        Ok(())
    }

    /// The lights of the frame, as many as the buffer holds (`MAX_LOCAL_LIGHTS`; the
    /// packet brings no more), and whether the frame's clusters say which of them reach a
    /// pixel. Returns how many that is.
    pub fn write_local_lights(
        &self,
        slot: usize,
        camera: Vec3,
        lights: &[LocalLight],
        has_clusters: bool,
    ) -> Result<usize, Box<dyn std::error::Error>> {
        debug_assert!(lights.len() <= MAX_LOCAL_LIGHTS);
        let lights = &lights[..lights.len().min(MAX_LOCAL_LIGHTS)];
        let mut buffer = self.local_lights[slot].write()?;
        buffer.has_clusters = u32::from(has_clusters).into();
        buffer.count = lights.len() as u32;
        for (to, light) in buffer.lights.iter_mut().zip(lights) {
            *to = light.relative_to(camera).into();
        }
        Ok(lights.len())
    }

    pub fn buffer(&self, slot: usize) -> &Subbuffer<FrameUniforms> {
        &self.buffers[slot]
    }

    pub fn clusters(&self, slot: usize) -> &Subbuffer<[LightCluster]> {
        &self.clusters[slot]
    }

    /// The set `index` of a pass, one for each slot, with those of the buffers that its
    /// layout has.
    pub fn sets(
        &self,
        descriptor_set_allocator: &Arc<StandardDescriptorSetAllocator>,
        layout: &Arc<PipelineLayout>,
        index: usize,
    ) -> Result<Vec<Arc<DescriptorSet>>, Box<dyn std::error::Error>> {
        let layout = &layout.set_layouts()[index];
        let set = |slot: usize| {
            let writes = [
                WriteDescriptorSet::buffer(0, self.buffers[slot].clone()),
                WriteDescriptorSet::buffer(LOCAL_LIGHTS_BINDING, self.local_lights[slot].clone()),
                WriteDescriptorSet::buffer(LIGHT_CLUSTERS_BINDING, self.clusters[slot].clone()),
            ];
            let used =
                |write: &WriteDescriptorSet| layout.bindings().contains_key(&write.binding());
            Ok(DescriptorSet::new(
                descriptor_set_allocator.clone(),
                layout.clone(),
                writes.into_iter().filter(used),
                [],
            )?)
        };
        (0..FRAME_SLOTS).map(set).collect()
    }
}
