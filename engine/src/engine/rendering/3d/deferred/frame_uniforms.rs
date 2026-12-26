//! The matrices of one frame, relative to the camera, and the buffers they
//! cross in.

use crate::engine::camera::CameraView;
use crate::engine::rendering::common::GpuAllocator;
use crate::engine::rendering::rendering_3d::shadow::shadow_from_relative;
use crate::engine::rendering::rendering_3d::skinning::PALETTE_RING_REGIONS;
use glam::{Mat4, Vec2, Vec3, Vec4};
use std::sync::Arc;
use vulkano::buffer::{Buffer, BufferCreateInfo, BufferUsage, Subbuffer};
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::pipeline::PipelineLayout;

/// The struct that `vulkano_shaders` makes of `frame_uniforms.glsl`, which every
/// shader that reads it includes.
pub use super::geometry_pass::gbuffer_vs::FrameUniforms;

impl FrameUniforms {
    /// `light_direction` is `None` when the light casts no shadow, and `last`,
    /// the last frame's camera, when nothing is known of it. Both cameras have
    /// this frame's jitter in their projection.
    pub fn new(
        camera: &CameraView,
        light_direction: Option<Vec3>,
        last: Option<&CameraView>,
        render_size: Vec2,
    ) -> Self {
        let clip_from_relative = |camera: &CameraView| {
            let mut rotation = camera.view;
            rotation.w_axis = Vec4::W;
            camera.projection * rotation
        };
        let has_last = last.is_some();
        let last = last.unwrap_or(camera);
        let last_clip_from_relative = clip_from_relative(last);
        let clip_from_relative = clip_from_relative(camera);
        let shadow = light_direction.map_or(Mat4::IDENTITY, |direction| {
            shadow_from_relative(direction, camera.position)
        });
        Self {
            clip_from_relative: clip_from_relative.to_cols_array_2d(),
            relative_from_clip: clip_from_relative.inverse().to_cols_array_2d(),
            shadow_from_relative: shadow.to_cols_array_2d(),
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

pub struct FrameUniformRing {
    buffers: Vec<Subbuffer<FrameUniforms>>,
}

impl FrameUniformRing {
    pub fn new(allocator: &Arc<GpuAllocator>) -> Result<Self, Box<dyn std::error::Error>> {
        let make = |_| {
            Buffer::new_sized(
                allocator.clone(),
                BufferCreateInfo {
                    usage: BufferUsage::UNIFORM_BUFFER,
                    ..Default::default()
                },
                AllocationCreateInfo {
                    memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
                        | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
                    ..Default::default()
                },
            )
        };
        Ok(Self {
            buffers: (0..FRAME_SLOTS).map(make).collect::<Result<_, _>>()?,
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

    pub fn buffer(&self, slot: usize) -> &Subbuffer<FrameUniforms> {
        &self.buffers[slot]
    }

    /// For a pass whose set `index` holds nothing but the uniforms: one
    /// descriptor set for each slot.
    pub fn sets(
        &self,
        descriptor_set_allocator: &Arc<StandardDescriptorSetAllocator>,
        layout: &Arc<PipelineLayout>,
        index: usize,
    ) -> Result<Vec<Arc<DescriptorSet>>, Box<dyn std::error::Error>> {
        let layout = &layout.set_layouts()[index];
        let set = |buffer: &Subbuffer<FrameUniforms>| {
            Ok(DescriptorSet::new(
                descriptor_set_allocator.clone(),
                layout.clone(),
                [WriteDescriptorSet::buffer(0, buffer.clone())],
                [],
            )?)
        };
        self.buffers.iter().map(set).collect()
    }
}
