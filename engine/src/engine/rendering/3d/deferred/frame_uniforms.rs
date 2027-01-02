//! The matrices and the lights of one frame, relative to the camera, and the
//! buffers they cross in.

use crate::engine::camera::CameraView;
use crate::engine::rendering::common::GpuAllocator;
use crate::engine::rendering::rendering_3d::shadow::{Cascade, CASCADES};
use crate::engine::rendering::rendering_3d::skinning::PALETTE_RING_REGIONS;
use crate::engine::rendering::rendering_3d::{
    Atmosphere, FramePaint, LocalLight, MAX_LOCAL_LIGHTS,
};
use glam::{Vec2, Vec3};
use std::sync::Arc;
use vulkano::buffer::{Buffer, BufferContents, BufferCreateInfo, BufferUsage, Subbuffer};
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::descriptor_set::layout::DescriptorType;
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::device::DeviceOwned;
use vulkano::format::Format;
use vulkano::image::sampler::{Filter, Sampler, SamplerCreateInfo};
use vulkano::image::view::ImageView;
use vulkano::image::{Image, ImageCreateInfo, ImageType, ImageUsage};
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::pipeline::PipelineLayout;

/// The struct that `vulkano_shaders` makes of `frame_uniforms.glsl`, which every
/// shader that reads it includes.
pub use super::geometry_pass::gbuffer_vs::FrameUniforms;
use super::light_clusters::{LightCluster, LocalLights, CLUSTER_COUNT};
use super::sky_pass::{self, DrawnSky, SkyTables, SkyUniforms};

impl FrameUniforms {
    /// `cascades` are those of the sun's shadow, `None` when the light casts none.
    /// `last` is the last frame's camera, `None` when nothing is known of it. Both
    /// cameras get this frame's `jitter`, so the velocity has none of it.
    pub fn new(
        camera: &CameraView,
        jitter: Vec2,
        cascades: Option<&[Cascade; CASCADES]>,
        last: Option<&CameraView>,
        render_size: Vec2,
        output_size: Vec2,
    ) -> Self {
        let still_clip_from_relative = camera.clip_from_relative().to_cols_array_2d();
        let clip_from_relative = |view: &CameraView| {
            view.jittered_projection(jitter, render_size) * view.camera_from_relative
        };
        let has_last = last.is_some();
        let last = last.unwrap_or(camera);
        let last_clip_from_relative = clip_from_relative(last);
        let clip_from_relative = clip_from_relative(camera);
        Self {
            clip_from_relative: clip_from_relative.to_cols_array_2d(),
            relative_from_clip: clip_from_relative.inverse().to_cols_array_2d(),
            still_clip_from_relative,
            shadow_from_relative: cascades.map_or([[[0.0; 4]; 4]; CASCADES], |cascades| {
                cascades.map(|cascade| cascade.clip_from_relative.to_cols_array_2d())
            }),
            shadow_texels: cascades.map_or([0.0; CASCADES], |all| all.map(|c| c.texel)),
            shadow_texels_from_clip: cascades.map_or([[0.0; 4]; CASCADES], |all| {
                all.map(|cascade| cascade.texels_from_clip.to_array())
            }),
            last_clip_from_relative: last_clip_from_relative.to_cols_array_2d(),
            camera_position: camera.position.into(),
            has_last: has_last.into(),
            last_camera_position: last.position.into(),
            has_probes: 0,
            render_size: render_size.into(),
            jitter: jitter.into(),
            output_size: output_size.into(),
            paint_materials: [0; 4],
            paint_metres: [0.0; 4],
        }
    }

    /// Whether the scene has its light from probes.
    pub fn with_probes(mut self, has_probes: bool) -> Self {
        self.has_probes = has_probes.into();
        self
    }

    /// For the ground that is painted.
    pub fn with_paint(mut self, paint: Option<&FramePaint>) -> Self {
        if let Some(paint) = paint {
            self.paint_materials = paint.materials;
            self.paint_metres = paint.metres;
        }
        self
    }
}

/// One buffer for each slot of the palette ring, whose slots are free when the
/// render thread gets them.
pub const FRAME_SLOTS: usize = PALETTE_RING_REGIONS;

/// The uniforms are binding 0 of their set; the lights and their clusters, where a pass
/// has them, are these (`local_lights.glsl` defines the same names).
pub const LOCAL_LIGHTS_BINDING: u32 = 1;
pub const LIGHT_CLUSTERS_BINDING: u32 = 2;
/// And the sky (`sky.glsl`, `sky_view.comp`).
pub const SKY_BINDING: u32 = 3;
pub const SKY_VIEW_BINDING: u32 = 4;
pub const SKY_TABLES_BINDING: u32 = 5;
pub const SKY_LIGHT_BINDING: u32 = 6;
/// And the probes (`hearth.glsl`).
pub const HEARTH_BINDING: u32 = 7;
pub const HEARTH_SEEN_BINDING: u32 = 8;
pub const HEARTH_LIGHT_BINDING: u32 = 9;

/// The probes of `HearthPass`, one pool for all slots.
#[derive(Clone)]
pub struct ProbeBuffers {
    /// Where they are.
    pub blocks: Subbuffer<[u32]>,
    pub seen: Subbuffer<[u32]>,
    pub light: Subbuffer<[u32]>,
}

/// What the passes share in a frame, one of each for each slot.
pub struct FrameSetRing {
    buffers: Vec<Subbuffer<FrameUniforms>>,
    /// The point and spot lights.
    local_lights: Vec<Subbuffer<LocalLights>>,
    /// Which of them reach what. `LightClusterPass` writes them.
    clusters: Vec<Subbuffer<[LightCluster]>>,
    sky: Vec<Subbuffer<SkyUniforms>>,
    /// The sky by direction. `SkyPass` writes it.
    sky_views: Vec<Arc<ImageView>>,
    /// What it sends onto surfaces. `SkyPass` writes this too.
    sky_lights: Vec<Arc<ImageView>>,
    /// Mixes the texels of both.
    sky_sampler: Arc<Sampler>,
    /// What it is worked out from, and the air that each is of.
    sky_tables: Vec<(Subbuffer<SkyTables>, Option<Arc<Atmosphere>>)>,
    /// `None` while the scene has no light from probes, and no shader reads them.
    probes: Option<ProbeBuffers>,
}

impl FrameSetRing {
    pub fn new(allocator: &Arc<GpuAllocator>) -> Result<Self, Box<dyn std::error::Error>> {
        /// By the CPU, every frame.
        const WRITTEN: MemoryTypeFilter =
            MemoryTypeFilter::PREFER_DEVICE.union(MemoryTypeFilter::HOST_SEQUENTIAL_WRITE);
        let memory = || AllocationCreateInfo {
            memory_type_filter: WRITTEN,
            ..Default::default()
        };
        fn sized<T: BufferContents>(
            allocator: &Arc<GpuAllocator>,
            usage: BufferUsage,
            memory_type_filter: MemoryTypeFilter,
        ) -> Result<Vec<Subbuffer<T>>, Box<dyn std::error::Error>> {
            let one = |_| {
                let info = BufferCreateInfo {
                    usage,
                    ..Default::default()
                };
                let memory = AllocationCreateInfo {
                    memory_type_filter,
                    ..Default::default()
                };
                Ok(Buffer::new_sized(allocator.clone(), info, memory)?)
            };
            (0..FRAME_SLOTS).map(one).collect()
        }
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
        let pictures = |image_type, extent| {
            let one = |_| {
                let info = ImageCreateInfo {
                    image_type,
                    format: Format::R16G16B16A16_SFLOAT,
                    extent,
                    usage: ImageUsage::STORAGE | ImageUsage::SAMPLED,
                    ..Default::default()
                };
                let image = Image::new(allocator.clone(), info, Default::default())?;
                Ok::<_, Box<dyn std::error::Error>>(ImageView::new_default(image)?)
            };
            (0..FRAME_SLOTS).map(one).collect::<Result<Vec<_>, _>>()
        };
        let [view_x, view_y] = sky_pass::VIEW;
        Ok(Self {
            buffers: sized(allocator, BufferUsage::UNIFORM_BUFFER, WRITTEN)?,
            local_lights: (0..FRAME_SLOTS).map(lights).collect::<Result<_, _>>()?,
            clusters: (0..FRAME_SLOTS).map(clusters).collect::<Result<_, _>>()?,
            sky: sized(allocator, BufferUsage::UNIFORM_BUFFER, WRITTEN)?,
            sky_views: pictures(ImageType::Dim2d, [view_x, view_y, 1])?,
            sky_lights: pictures(ImageType::Dim3d, sky_pass::LIGHT)?,
            sky_sampler: Sampler::new(
                allocator.device().clone(),
                SamplerCreateInfo {
                    mag_filter: Filter::Linear,
                    min_filter: Filter::Linear,
                    ..Default::default()
                },
            )?,
            sky_tables: sized(allocator, BufferUsage::STORAGE_BUFFER, WRITTEN)?
                .into_iter()
                .map(|buffer| (buffer, None))
                .collect(),
            probes: None,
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

    /// The sky of the frame, `None` when its scene has none.
    pub fn write_sky(
        &mut self,
        slot: usize,
        sky: Option<&DrawnSky>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let Some(sky) = sky else {
            self.sky[slot].write()?.exists = 0;
            return Ok(());
        };
        *self.sky[slot].write()? = sky.uniforms();
        let (tables, of) = &mut self.sky_tables[slot];
        if !of.as_ref().is_some_and(|of| Arc::ptr_eq(of, &sky.air)) {
            tables.write()?.write(&sky.air);
            *of = Some(sky.air.clone());
        }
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

    /// The sets that are made from now on have these.
    pub fn set_probes(&mut self, probes: Option<ProbeBuffers>) {
        self.probes = probes;
    }

    /// The set `index` of a pass, one for each slot, with what its layout has.
    pub fn sets(
        &self,
        descriptor_set_allocator: &Arc<StandardDescriptorSetAllocator>,
        layout: &Arc<PipelineLayout>,
        index: usize,
    ) -> Result<Vec<Arc<DescriptorSet>>, Box<dyn std::error::Error>> {
        let layout = &layout.set_layouts()[index];
        // One pass writes it, the others read it.
        let picture = |binding: u32, view: &Arc<ImageView>| {
            let used = layout.bindings().get(&binding);
            match used.map(|it| it.descriptor_type) {
                Some(DescriptorType::StorageImage) => {
                    WriteDescriptorSet::image_view(binding, view.clone())
                }
                _ => WriteDescriptorSet::image_view_sampler(
                    binding,
                    view.clone(),
                    self.sky_sampler.clone(),
                ),
            }
        };
        let set = |slot: usize| {
            // A set has to have something there, which nobody reads.
            let any = || self.clusters[slot].clone().reinterpret();
            let [blocks, seen, light] = match self.probes.clone() {
                Some(it) => [it.blocks, it.seen, it.light],
                None => [any(), any(), any()],
            };
            let writes = [
                WriteDescriptorSet::buffer(0, self.buffers[slot].clone()),
                WriteDescriptorSet::buffer(LOCAL_LIGHTS_BINDING, self.local_lights[slot].clone()),
                WriteDescriptorSet::buffer(LIGHT_CLUSTERS_BINDING, self.clusters[slot].clone()),
                WriteDescriptorSet::buffer(SKY_BINDING, self.sky[slot].clone()),
                picture(SKY_VIEW_BINDING, &self.sky_views[slot]),
                WriteDescriptorSet::buffer(SKY_TABLES_BINDING, self.sky_tables[slot].0.clone()),
                picture(SKY_LIGHT_BINDING, &self.sky_lights[slot]),
                WriteDescriptorSet::buffer(HEARTH_BINDING, blocks),
                WriteDescriptorSet::buffer(HEARTH_SEEN_BINDING, seen),
                WriteDescriptorSet::buffer(HEARTH_LIGHT_BINDING, light),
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
