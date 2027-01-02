use super::bloom_pass::{BloomPass, BloomSamplePush, BloomThresholdPush};
use super::composite_pass::{CompositePass, CompositePushConstants};
use super::debug_view_pass::{debug_view_fs, DebugView, DebugViewPass};
use super::frame_uniforms::{FrameSetRing, FrameUniforms, FRAME_SLOTS};
use super::gbuffer::GBuffer;
use super::geometry_pass::GeometryPass;
use super::grid_pass::GridPass;
use super::hearth_pass::{HearthPass, Work};
use super::last_frame::{Drawing, LastFrame};
use super::light_clusters::{DrawnClusters, LightClusterPass};
use super::lighting_pass::LightingPass;
use super::luminance_pass::{LuminancePass, LuminancePush};
use super::outline_pass::{mask_fs, outline_fs, Outline, OutlineDraws, OutlinePass};
use super::pass::{DeferredPass, PassInputs, PassResizeContext};
use super::plankton::PlanktonSystem;
use super::resolve_pass::Resolve;
use super::shadow_pass::{shadow_vs, ShadowPass};
use super::sky_pass::SkyPass;
use super::ssao_pass::{SsaoPass, SsaoPushConstants};
use super::still_depth_pass::{StillDepth, StillDepthPass};
use super::supersample::Supersample;
use crate::engine::camera::{CameraView, Shot};
use crate::engine::debug_draw::{renderer::debug_lines_fs, DebugDrawData, DebugDrawPass};
use crate::engine::math::Frustum;
use crate::engine::rendering::common::{GpuAllocator, SCENE_DEPTH_CLEAR};
use crate::engine::rendering::counters::RenderCounters;
use crate::engine::rendering::error::RenderError;
use crate::engine::rendering::gpu_timer::GpuTimer;
use crate::engine::rendering::graph::RenderGraph;
#[cfg(feature = "editor")]
use crate::engine::rendering::pipeline_registry::{PipelineError, ShaderSources};
use crate::engine::rendering::pipeline_registry::{PipelineId, PipelineRegistry};
use crate::engine::rendering::render_target::RenderTarget;
use crate::engine::rendering::rendering_3d::gpu_cull::{
    CullView, DrawnMesh, GpuCull, IndirectDraws,
};
use crate::engine::rendering::rendering_3d::material::MATERIAL_SET;
use crate::engine::rendering::rendering_3d::shadow::{
    cascades_around, shadow_up, Cascade, ShadowSettings, CASCADES, SHADOW_MAP_SIZE,
};
use crate::engine::rendering::rendering_3d::skinning::{
    FrameRegions, InstanceData, SkinnedPaletteFrame, CASTS_SHADOWS, NO_LAST, RECEIVES_SHADOWS,
};
use crate::engine::rendering::rendering_3d::{
    DrawnSky, FramePaint, FrameProps, LocalLight, MaterialTable, NO_PAINT,
};
use game_shared::paint::{Texel, BASE};
use glam::{Mat4, UVec2, Vec2, Vec3};
use hearth::Packed;
use smallvec::smallvec;
use std::collections::HashMap;
use std::sync::Arc;
use vulkano::buffer::{Buffer, BufferCreateInfo, BufferUsage, Subbuffer};
use vulkano::command_buffer::{
    allocator::StandardCommandBufferAllocator, AutoCommandBufferBuilder, CommandBufferUsage,
    PrimaryAutoCommandBuffer, RenderPassBeginInfo, SubpassBeginInfo, SubpassContents,
    SubpassEndInfo,
};
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::descriptor_set::layout::DescriptorSetLayout;
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::device::{Device, Queue};
use vulkano::format::Format;
use vulkano::image::sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo};
use vulkano::image::view::ImageView;
use vulkano::image::{Image, ImageCreateInfo, ImageLayout, ImageType, ImageUsage};
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::pipeline::graphics::rasterization::PolygonMode;
use vulkano::pipeline::graphics::viewport::{Scissor, Viewport};
use vulkano::pipeline::PipelineBindPoint;
use vulkano::render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass};

pub struct DeferredRenderer {
    gbuffer: GBuffer,
    geometry_pass: GeometryPass,
    still_depth_pass: StillDepthPass,
    light_cluster_pass: LightClusterPass,
    sky_pass: SkyPass,
    /// There while the scene has its light from probes.
    hearth_pass: Option<HearthPass>,
    lighting_pass: LightingPass,
    pipeline_registry: Arc<PipelineRegistry>,
    shadow_pass: ShadowPass,
    ssao_pass: SsaoPass,
    bloom_pass: BloomPass,
    luminance_pass: LuminancePass,
    composite_pass: CompositePass,
    debug_view_pass: DebugViewPass,
    grid_pass: GridPass,
    outline_pass: OutlinePass,
    debug_draw_pass: DebugDrawPass,
    device: Arc<Device>,
    queue: Arc<Queue>,
    allocator: Arc<GpuAllocator>,
    command_buffer_allocator: Arc<StandardCommandBufferAllocator>,
    descriptor_set_allocator: Arc<StandardDescriptorSetAllocator>,
    render_counters: RenderCounters,
    ssao_sampler: Arc<Sampler>,
    ssao_fallback: Arc<ImageView>,
    /// What the scene is drawn to.
    hdr_target: Arc<ImageView>,
    /// The resolved scene, at output size. It is `hdr_target` if that has this size.
    picture: Arc<ImageView>,
    /// Of the finished picture. The scene is drawn at so many percent of it each way.
    output: [u32; 2],
    render_percent: u32,
    /// Everything has these sizes, and the GPU knows it. If something could not be made it
    /// has not, and the next frame tries again.
    is_fit: bool,
    composite_render_pass: Arc<RenderPass>,
    /// `None` on a device without `khr_swapchain` (headless): the
    /// `PresentSrc` layout does not exist there.
    composite_present_render_pass: Option<Arc<RenderPass>>,
    framebuffer_cache: HashMap<usize, Arc<Framebuffer>>,
    overlay_render_pass: Arc<RenderPass>,
    overlay_present_render_pass: Option<Arc<RenderPass>>,
    /// Set 1 of what is drawn over the picture (`scene_depth.glsl`).
    scene_depth_set: Arc<DescriptorSet>,
    plankton_system: PlanktonSystem,
    mesh_sets: MeshSetCache,
    cull: GpuCull,
    frame_set: FrameSetRing,
    /// By slot: `frame_set` as each of these passes binds it.
    ssao_frame_sets: Vec<Arc<DescriptorSet>>,
    light_cluster_frame_sets: Vec<Arc<DescriptorSet>>,
    lighting_frame_sets: Vec<Arc<DescriptorSet>>,
    debug_view_frame_sets: Vec<Arc<DescriptorSet>>,
    grid_frame_sets: Vec<Arc<DescriptorSet>>,
    debug_draw_frame_sets: Vec<Arc<DescriptorSet>>,
    plankton_frame_sets: Vec<Arc<DescriptorSet>>,
    last_frame: LastFrame,
    /// There while frames are anti-aliased, with what it keeps of the last ones.
    resolve: Option<Resolve>,
    /// Made when a frame is supersampled, for its size.
    supersample: Option<Supersample>,
}

/// A buffer's address and the offset in it. The set keeps the buffer, so no
/// other one gets its address. `(0, 0)` is no buffer.
type BoundBuffer = (usize, u64);

/// The buffers in the set 0 of a mesh pass, by binding.
struct MeshBindings<'a> {
    /// Binding 0.
    palette: &'a Subbuffer<[u8]>,
    /// Binding 1.
    uniforms: &'a Subbuffer<[u8]>,
    /// Binding 2.
    instances: &'a Subbuffer<[u8]>,
    /// Binding 3: what the pass's view sees.
    visible: &'a Subbuffer<[u8]>,
    /// Bindings 4 and 5 of the geometry pass: the palette and instance regions
    /// of the last frame. `None` for the shadow pass, which has no such
    /// bindings.
    last: Option<&'a FrameRegions>,
    props: &'a Subbuffer<[u8]>,
    /// These two are the geometry pass's alone, too.
    prop_materials: Option<&'a Subbuffer<[u8]>>,
    paint: Option<&'a Subbuffer<[u8]>>,
}

impl MeshBindings<'_> {
    /// By binding, from 0 on.
    fn buffers(&self) -> impl Iterator<Item = &Subbuffer<[u8]>> {
        let last = self
            .last
            .map(|last| [last.palette.as_bytes(), last.instances.as_bytes()]);
        [self.palette, self.uniforms, self.instances, self.visible]
            .into_iter()
            .chain(last.into_iter().flatten())
            .chain([self.props])
            .chain(self.prop_materials)
            .chain(self.paint)
    }

    fn key(&self) -> [BoundBuffer; 9] {
        let mut key = [(0, 0); 9];
        for (slot, buffer) in key.iter_mut().zip(self.buffers()) {
            *slot = (Arc::as_ptr(buffer.buffer()) as usize, buffer.offset());
        }
        key
    }
}

/// The set 0 of one mesh pass, for each ring slot ([`MeshBindings`]). Rebuilt
/// only when one of its buffers is another (growth): no per-frame descriptor
/// allocation.
#[derive(Default)]
struct PassMeshSet {
    /// The buffers in the set, by binding.
    sets: [Option<([BoundBuffer; 9], Arc<DescriptorSet>)>; FRAME_SLOTS],
}

impl PassMeshSet {
    /// This slot's (cached) set-0 descriptor set of `bindings`.
    fn bind(
        &mut self,
        descriptor_set_allocator: &Arc<StandardDescriptorSetAllocator>,
        layout: Arc<DescriptorSetLayout>,
        slot: usize,
        bindings: &MeshBindings<'_>,
    ) -> Result<Arc<DescriptorSet>, Box<dyn std::error::Error>> {
        let key = bindings.key();
        if let Some((cached, set)) = &self.sets[slot] {
            if *cached == key {
                return Ok(set.clone());
            }
        }
        let set = DescriptorSet::new(
            descriptor_set_allocator.clone(),
            layout,
            (0..)
                .zip(bindings.buffers())
                .map(|(binding, buffer)| WriteDescriptorSet::buffer(binding, buffer.clone())),
            [],
        )?;
        self.sets[slot] = Some((key, set.clone()));
        Ok(set)
    }
}

struct MeshSetCache {
    /// A cascade can be off for the rest of the run. Its sets must let go of an old world too.
    arena: [Option<usize>; 2],
    geometry: PassMeshSet,
    /// One for each cascade.
    shadow: [PassMeshSet; CASCADES],
    /// One identity matrix — bound when a frame carries no palette ring
    /// (tests, tools); static meshes still render via `palette_base = 0`.
    identity_region: Subbuffer<[[f32; 16]]>,
    /// The one instance of a palette-less frame, of its first mesh. The cull
    /// refuses a frame with more.
    identity_instances: Subbuffer<[InstanceData]>,
    /// Bound when no ground is painted.
    no_paint: Subbuffer<[Texel]>,
    /// Slot rotation for the identity fallback (no packet slot available).
    fallback_slot: usize,
    /// Set once a palette-bearing frame is seen; guards against a host
    /// interleaving `Some`/`None` palettes (see `prepare_frame_binds`).
    saw_palette_frame: bool,
}

impl MeshSetCache {
    fn new(allocator: &Arc<GpuAllocator>) -> Result<Self, Box<dyn std::error::Error>> {
        let identity_region = vulkano::buffer::Buffer::from_iter(
            allocator.clone(),
            vulkano::buffer::BufferCreateInfo {
                usage: vulkano::buffer::BufferUsage::STORAGE_BUFFER,
                ..Default::default()
            },
            AllocationCreateInfo {
                memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
                    | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
                ..Default::default()
            },
            [Mat4::IDENTITY.to_cols_array()],
        )?;
        let identity_instances = vulkano::buffer::Buffer::from_iter(
            allocator.clone(),
            vulkano::buffer::BufferCreateInfo {
                usage: vulkano::buffer::BufferUsage::STORAGE_BUFFER,
                ..Default::default()
            },
            AllocationCreateInfo {
                memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
                    | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
                ..Default::default()
            },
            [InstanceData {
                model: Mat4::IDENTITY.to_cols_array_2d(),
                palette_base: 0,
                material: 0,
                mesh: 0,
                rank: 0,
                last: NO_LAST,
                shadows: CASTS_SHADOWS | RECEIVES_SHADOWS,
                paint: NO_PAINT,
            }],
        )?;
        let no_paint = vulkano::buffer::Buffer::from_iter(
            allocator.clone(),
            vulkano::buffer::BufferCreateInfo {
                usage: vulkano::buffer::BufferUsage::STORAGE_BUFFER,
                ..Default::default()
            },
            AllocationCreateInfo {
                memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
                    | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
                ..Default::default()
            },
            [BASE],
        )?;
        Ok(Self {
            arena: [None; 2],
            geometry: PassMeshSet::default(),
            shadow: Default::default(),
            identity_region,
            identity_instances,
            no_paint,
            fallback_slot: 0,
            saw_palette_frame: false,
        })
    }
}

/// The places in the list of views to cull for.
pub(crate) const CAMERA_VIEW: u32 = 0;
/// The other cascades follow.
pub(crate) const FIRST_CASCADE_VIEW: u32 = 1;

/// What a frame's meshes are culled for: the camera (`clip_from_relative`, as the
/// passes draw with it, at `camera_position`), and the shadow's cascades unless the
/// light casts none. `height` is that of the picture, in pixels.
pub fn cull_views(
    clip_from_relative: Mat4,
    height: f32,
    camera_position: Vec3,
    cascades: Option<&[Cascade; CASCADES]>,
) -> Vec<CullView> {
    // `w` is the depth, and `y` goes from -1 to 1 over the picture.
    let looks = clip_from_relative.row(3).truncate();
    // Without the jitter, or a camera that stands still would draw now one level and now another.
    let up = clip_from_relative.row(1).truncate();
    let up = up - looks * up.dot(looks);
    let pixel = 2.0 / (up.length() * height);
    let mut views = vec![CullView {
        frustum: Frustum::from_view_projection(clip_from_relative),
        camera_position,
        cascade_texel: None,
        looks,
        pixel,
    }];
    for cascade in cascades.into_iter().flatten() {
        views.push(CullView {
            frustum: Frustum::from_view_projection(cascade.clip_from_relative),
            camera_position,
            cascade_texel: Some(cascade.texel),
            looks,
            pixel,
        });
    }
    views
}

/// What `camera` sees, and a texel more on each side. A jitter moves the scene by less: so what
/// is drawn with it and what is drawn without can have the same meshes.
fn frustum_with_border(camera: &CameraView, render_size: Vec2) -> Frustum {
    let smaller = render_size / (render_size + 2.0);
    Frustum::from_view_projection(
        Mat4::from_scale(smaller.extend(1.0)) * camera.clip_from_relative(),
    )
}

/// What [`DeferredRenderer::prepare_frame`] made.
struct PreparedFrame {
    slot: usize,
    draws: IndirectDraws,
    geometry_set: Arc<DescriptorSet>,
    /// One for each cascade; none if the light casts no shadow.
    shadow_sets: Vec<Arc<DescriptorSet>>,
}

/// A recorded frame.
pub struct RecordedFrame {
    pub commands: Arc<PrimaryAutoCommandBuffer>,
    /// The mesh draws in it, and the views they were culled for.
    pub(crate) draws: IndirectDraws,
    pub(crate) views: Vec<CullView>,
    /// `None` if the frame needs none.
    pub(crate) clusters: Option<DrawnClusters>,
}

/// All of a framebuffer.
fn whole(framebuffer: &Framebuffer) -> (Viewport, Scissor) {
    let [width, height] = framebuffer.extent();
    let viewport = Viewport {
        offset: [0.0, 0.0],
        extent: [width as f32, height as f32],
        depth_range: 0.0..=1.0,
    };
    let scissor = Scissor {
        offset: [0, 0],
        extent: [width, height],
    };
    (viewport, scissor)
}

/// The one resource of [`DeferredRenderer::scene_depth_set`].
fn scene_depth(gbuffer: &GBuffer, sampler: &Arc<Sampler>) -> WriteDescriptorSet {
    // It does not filter, which not every GPU can do with a depth.
    WriteDescriptorSet::image_view_sampler(0, gbuffer.depth.clone(), sampler.clone())
}

const NO_SWAPCHAIN: &str = "swapchain target on a device without khr_swapchain";

/// The size at which the scene is drawn for a picture of `output`.
fn render_size(output: [u32; 2], percent: u32) -> [u32; 2] {
    output.map(|side| ((side * percent + 50) / 100).max(1))
}

fn create_hdr_target(
    allocator: Arc<GpuAllocator>,
    width: u32,
    height: u32,
) -> Result<Arc<ImageView>, Box<dyn std::error::Error>> {
    let image = Image::new(
        allocator,
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: Format::R16G16B16A16_SFLOAT,
            extent: [width, height, 1],
            // `TRANSFER_SRC`: the tests read it. `TRANSFER_DST`: `Resolve` writes it.
            usage: ImageUsage::COLOR_ATTACHMENT
                | ImageUsage::SAMPLED
                | ImageUsage::TRANSFER_SRC
                | ImageUsage::TRANSFER_DST,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )?;
    ImageView::new_default(image).map_err(|e| e.into())
}

fn create_ssao_fallback(
    allocator: Arc<GpuAllocator>,
    command_buffer_allocator: Arc<StandardCommandBufferAllocator>,
    queue: Arc<Queue>,
) -> Result<Arc<ImageView>, Box<dyn std::error::Error>> {
    use vulkano::command_buffer::CopyBufferToImageInfo;

    let image = Image::new(
        allocator.clone(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: Format::R8_UNORM,
            extent: [1, 1, 1],
            usage: ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST,
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_DEVICE,
            ..Default::default()
        },
    )?;

    // Upload a single white pixel (0xFF) so ambient multiplication passes through
    // unchanged when SSAO is disabled and this fallback is bound.
    let staging = Buffer::from_iter(
        allocator,
        BufferCreateInfo {
            usage: BufferUsage::TRANSFER_SRC,
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
            ..Default::default()
        },
        [255u8],
    )?;

    let mut builder = AutoCommandBufferBuilder::primary(
        command_buffer_allocator,
        queue.queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )?;
    builder.copy_buffer_to_image(CopyBufferToImageInfo::buffer_image(staging, image.clone()))?;
    use vulkano::command_buffer::PrimaryCommandBufferAbstract;
    use vulkano::sync::GpuFuture;
    builder
        .build()?
        .execute(queue)?
        .then_signal_fence_and_flush()?
        .wait(None)?;

    ImageView::new_default(image).map_err(|e| e.into())
}

impl DeferredRenderer {
    pub fn new(
        device: Arc<Device>,
        queue: Arc<Queue>,
        allocator: Arc<GpuAllocator>,
        command_buffer_allocator: Arc<StandardCommandBufferAllocator>,
        descriptor_set_allocator: Arc<StandardDescriptorSetAllocator>,
        width: u32,
        height: u32,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let gbuffer = GBuffer::new(device.clone(), allocator.clone(), width, height)?;
        let (geometry_pass, geometry_pipelines) =
            GeometryPass::new(device.clone(), gbuffer.render_pass.clone())?;

        let hdr_render_pass = vulkano::single_pass_renderpass!(
            device.clone(),
            attachments: {
                color: {
                    format: Format::R16G16B16A16_SFLOAT,
                    samples: 1,
                    load_op: Clear,
                    store_op: Store,
                }
            },
            pass: {
                color: [color],
                depth_stencil: {}
            }
        )?;

        let (lighting_pass, lighting_pipeline) =
            LightingPass::new(device.clone(), hdr_render_pass)?;

        let shadow_pass = ShadowPass::new(
            device.clone(),
            allocator.clone(),
            descriptor_set_allocator.clone(),
        )?;

        // final_layout = ShaderReadOnlyOptimal so the editor's UI pass (separate
        // submission, no auto layout tracking across CBs) samples in the right layout.
        let composite_render_pass = vulkano::single_pass_renderpass!(
            device.clone(),
            attachments: {
                color: {
                    format: Format::B8G8R8A8_SRGB,
                    samples: 1,
                    load_op: Clear,
                    store_op: Store,
                    final_layout: ImageLayout::ShaderReadOnlyOptimal,
                }
            },
            pass: {
                color: [color],
                depth_stencil: {}
            }
        )?;

        // Swapchain variant: swapchain images lack SAMPLED usage, so the
        // ShaderReadOnlyOptimal final layout above is illegal there — presenting
        // needs PresentSrc instead. Pipelines are shared (render-pass
        // compatibility ignores initial/final layouts).
        let can_present = device.enabled_extensions().khr_swapchain;
        let composite_present_render_pass = if can_present {
            Some(vulkano::single_pass_renderpass!(
                device.clone(),
                attachments: {
                    color: {
                        format: Format::B8G8R8A8_SRGB,
                        samples: 1,
                        load_op: Clear,
                        store_op: Store,
                        final_layout: ImageLayout::PresentSrc,
                    }
                },
                pass: {
                    color: [color],
                    depth_stencil: {}
                }
            )?)
        } else {
            None
        };

        let composite_pass = CompositePass::new(device.clone(), composite_render_pass.clone())?;
        let debug_view_pass = DebugViewPass::new(device.clone(), composite_render_pass.clone())?;

        let bloom_pass = BloomPass::new(device.clone(), allocator.clone(), width, height)?;

        let luminance_pass = LuminancePass::new(device.clone(), allocator.clone())?;

        let hdr_target = create_hdr_target(allocator.clone(), width, height)?;

        // For the grid, the outline and the debug lines, over the finished picture: it is in
        // the layout that the pass before left it in, and stays in it.
        let over_picture = |layout| {
            use vulkano::render_pass::{
                AttachmentDescription, AttachmentLoadOp, AttachmentReference, AttachmentStoreOp,
                RenderPassCreateInfo, SubpassDescription,
            };
            let picture = AttachmentDescription {
                format: Format::B8G8R8A8_SRGB,
                load_op: AttachmentLoadOp::Load,
                store_op: AttachmentStoreOp::Store,
                initial_layout: layout,
                final_layout: layout,
                ..Default::default()
            };
            let subpass = SubpassDescription {
                color_attachments: vec![Some(AttachmentReference {
                    attachment: 0,
                    layout: ImageLayout::ColorAttachmentOptimal,
                    ..Default::default()
                })],
                ..Default::default()
            };
            RenderPass::new(
                device.clone(),
                RenderPassCreateInfo {
                    attachments: vec![picture],
                    subpasses: vec![subpass],
                    ..Default::default()
                },
            )
        };
        let overlay_render_pass = over_picture(ImageLayout::ShaderReadOnlyOptimal)?;
        let overlay_present_render_pass = match can_present {
            true => Some(over_picture(ImageLayout::PresentSrc)?),
            false => None,
        };

        let still_depth_pass = StillDepthPass::new(device.clone(), geometry_pass.layout())?;
        let grid_pass = GridPass::new(device.clone(), overlay_render_pass.clone())?;
        let outline_pass = OutlinePass::new(
            device.clone(),
            geometry_pass.layout().set_layouts()[0].clone(),
            overlay_render_pass.clone(),
        )?;
        let debug_draw_pass = DebugDrawPass::new(device.clone(), overlay_render_pass.clone())?;

        let ssao_pass = SsaoPass::new(
            device.clone(),
            allocator.clone(),
            descriptor_set_allocator.clone(),
            command_buffer_allocator.clone(),
            queue.clone(),
            width,
            height,
        )?;

        let ssao_sampler = Sampler::new(
            device.clone(),
            SamplerCreateInfo {
                mag_filter: Filter::Nearest,
                min_filter: Filter::Nearest,
                address_mode: [SamplerAddressMode::ClampToEdge; 3],
                ..Default::default()
            },
        )?;

        let ssao_fallback = create_ssao_fallback(
            allocator.clone(),
            command_buffer_allocator.clone(),
            queue.clone(),
        )?;

        let plankton_system = PlanktonSystem::new(
            device.clone(),
            queue.clone(),
            allocator.clone(),
            command_buffer_allocator.clone(),
            descriptor_set_allocator.clone(),
        )?;

        // --- Pipeline Registry ---
        let mut pipeline_registry = PipelineRegistry::new();

        let geometry = [
            (
                PipelineId::Geometry,
                Some(geometry_pipelines.filled),
                "deferred/gbuffer.frag",
                PolygonMode::Fill,
            ),
            (
                PipelineId::GeometryWireframe,
                geometry_pipelines.wireframe,
                "deferred/wireframe.frag",
                PolygonMode::Line,
            ),
        ];
        #[cfg_attr(not(feature = "editor"), allow(unused_variables))]
        for (id, pipeline, fragment, polygon_mode) in geometry {
            let Some(pipeline) = pipeline else {
                continue;
            };
            #[cfg(feature = "editor")]
            let (gbuffer_rp, layout) = (gbuffer.render_pass.clone(), geometry_pass.layout());

            pipeline_registry.register(
                id,
                pipeline,
                #[cfg(feature = "editor")]
                // Every other pass reads the same uniforms, some the normals, and the cull and the
                // shadows the same props.
                ShaderSources::new("deferred/gbuffer.vert", fragment).with_fixed(&[
                    "deferred/frame_uniforms.glsl",
                    "deferred/normals.glsl",
                    "props.glsl",
                ]),
                #[cfg(feature = "editor")]
                Box::new(move |device, vs, fs| {
                    GeometryPass::create_pipeline_from_spirv(
                        device.clone(),
                        gbuffer_rp.clone(),
                        layout.clone(),
                        vs,
                        fs,
                        polygon_mode,
                    )
                    .map_err(|e| PipelineError::Vulkan(e.to_string()))
                }),
            );
        }

        {
            #[cfg(feature = "editor")]
            let (lighting_rp, layout) = (lighting_pass.render_pass(), lighting_pass.layout());

            pipeline_registry.register(
                PipelineId::Lighting,
                lighting_pipeline,
                #[cfg(feature = "editor")]
                // `light_clusters.comp` writes what this reads, and has to find the same place
                // for a pixel. `sky_view.comp`, `sky_light.comp` and
                // `hearth_light.comp` share the last ones.
                ShaderSources::new("deferred/lighting.vert", "deferred/lighting.frag").with_fixed(
                    &[
                        "deferred/local_lights.glsl",
                        "deferred/frame_uniforms.glsl",
                        "deferred/normals.glsl",
                        "deferred/sky.glsl",
                        "deferred/sky_light.glsl",
                        "deferred/hearth.glsl",
                    ],
                ),
                #[cfg(feature = "editor")]
                Box::new(move |device, vs, fs| {
                    LightingPass::create_pipeline_from_spirv(
                        device.clone(),
                        lighting_rp.clone(),
                        layout.clone(),
                        vs,
                        fs,
                    )
                    .map_err(|e| PipelineError::Vulkan(e.to_string()))
                }),
            );
        }

        let mesh_sets = MeshSetCache::new(&allocator)?;
        let cull = GpuCull::new(
            device.clone(),
            allocator.clone(),
            descriptor_set_allocator.clone(),
            FRAME_SLOTS,
        )?;
        let frame_set = FrameSetRing::new(&allocator)?;
        let ssao_frame_sets =
            frame_set.sets(&descriptor_set_allocator, ssao_pass.ssao_layout(), 2)?;
        let sky_pass = SkyPass::new(device.clone(), &frame_set, &descriptor_set_allocator)?;
        let light_cluster_pass = LightClusterPass::new(device.clone())?;
        let light_cluster_frame_sets =
            frame_set.sets(&descriptor_set_allocator, light_cluster_pass.layout(), 0)?;
        let lighting_frame_sets =
            frame_set.sets(&descriptor_set_allocator, &lighting_pass.layout(), 3)?;
        let debug_view_frame_sets =
            frame_set.sets(&descriptor_set_allocator, &debug_view_pass.layout(), 1)?;
        let grid_frame_sets = frame_set.sets(&descriptor_set_allocator, &grid_pass.layout(), 0)?;
        let debug_draw_frame_sets =
            frame_set.sets(&descriptor_set_allocator, &debug_draw_pass.layout(), 0)?;
        let plankton_frame_sets = frame_set.sets(
            &descriptor_set_allocator,
            plankton_system.render_layout(),
            2,
        )?;

        let scene_depth_set = DescriptorSet::new(
            descriptor_set_allocator.clone(),
            outline_pass.mask_layout().set_layouts()[1].clone(),
            [scene_depth(&gbuffer, &ssao_sampler)],
            [],
        )?;

        let mut renderer = Self {
            gbuffer,
            geometry_pass,
            still_depth_pass,
            light_cluster_pass,
            sky_pass,
            hearth_pass: None,
            lighting_pass,
            pipeline_registry: Arc::new(pipeline_registry),
            shadow_pass,
            ssao_pass,
            bloom_pass,
            luminance_pass,
            composite_pass,
            debug_view_pass,
            grid_pass,
            outline_pass,
            debug_draw_pass,
            device,
            queue,
            allocator,
            command_buffer_allocator,
            descriptor_set_allocator,
            render_counters: RenderCounters::default(),
            ssao_sampler,
            ssao_fallback,
            picture: hdr_target.clone(),
            hdr_target,
            output: [width, height],
            render_percent: 100,
            is_fit: true,
            composite_render_pass,
            composite_present_render_pass,
            framebuffer_cache: HashMap::new(),
            overlay_render_pass,
            overlay_present_render_pass,
            scene_depth_set,
            plankton_system,
            mesh_sets,
            cull,
            frame_set,
            ssao_frame_sets,
            light_cluster_frame_sets,
            lighting_frame_sets,
            debug_view_frame_sets,
            grid_frame_sets,
            debug_draw_frame_sets,
            plankton_frame_sets,
            last_frame: LastFrame::default(),
            resolve: None,
            supersample: None,
        };

        // Populate every pass's descriptor sets / framebuffers (same loop
        // that runs after each resize).
        renderer.rebind_passes()?;

        Ok(renderer)
    }

    /// All deferred passes, in frame execution order. This is the single
    /// registration point the resize/rebind loops iterate — adding a pass
    /// means: implement `DeferredPass` on it, construct it in `new`, and
    /// list it here.
    ///
    /// Execution order for reference (resize correctness does not depend on
    /// it — see `pass.rs`): shadow → geometry → still_depth → ssao (+blur) →
    /// lighting → plankton → bloom → luminance → composite or debug_view →
    /// grid → outline → debug_draw.
    fn passes_mut(&mut self) -> [&mut dyn DeferredPass; 13] {
        [
            &mut self.shadow_pass,
            &mut self.geometry_pass,
            &mut self.still_depth_pass,
            &mut self.ssao_pass,
            &mut self.lighting_pass,
            &mut self.plankton_system,
            &mut self.bloom_pass,
            &mut self.luminance_pass,
            &mut self.composite_pass,
            &mut self.debug_view_pass,
            &mut self.grid_pass,
            &mut self.outline_pass,
            &mut self.debug_draw_pass,
        ]
    }

    /// Snapshot the shared resources and cross-pass outputs that `rebind`
    /// implementations consume. Must be taken *after* all passes resized.
    fn pass_inputs(&self) -> PassInputs {
        PassInputs {
            descriptor_set_allocator: self.descriptor_set_allocator.clone(),
            gbuffer_normal: self.gbuffer.normal.clone(),
            gbuffer_albedo: self.gbuffer.albedo.clone(),
            gbuffer_material: self.gbuffer.material.clone(),
            gbuffer_emissive: self.gbuffer.emissive.clone(),
            gbuffer_velocity: self.gbuffer.velocity.clone(),
            gbuffer_depth: self.gbuffer.depth.clone(),
            hdr_target: self.hdr_target.clone(),
            picture: self.picture.clone(),
            shadow_map: self.shadow_pass.shadow_map(),
            shadow_sampler: self.shadow_pass.shadow_sampler(),
            ssao_blurred: self.ssao_pass.ssao_blurred(),
            ssao_fallback: self.ssao_fallback.clone(),
            ssao_sampler: self.ssao_sampler.clone(),
            bloom_result: self.bloom_pass.bloom_result(),
            luminance_1x1: self.luminance_pass.persistent_1x1(),
        }
    }

    /// Rebind phase: every pass recreates the descriptor sets / framebuffers
    /// that reference shared resources or other passes' outputs.
    fn rebind_passes(&mut self) -> Result<(), RenderError> {
        let inputs = self.pass_inputs();
        for pass in self.passes_mut() {
            let name = pass.name();
            pass.rebind(&inputs).map_err(|e| RenderError::PassRebind {
                pass: name,
                message: e.to_string(),
            })?;
        }
        Ok(())
    }

    fn get_or_create_framebuffer(
        &mut self,
        target_image: Arc<Image>,
        present: bool,
    ) -> Result<Arc<Framebuffer>, Box<dyn std::error::Error>> {
        let cache_key = Arc::as_ptr(&target_image) as usize;

        if let Some(fb) = self.framebuffer_cache.get(&cache_key) {
            return Ok(fb.clone());
        }

        let render_pass = if present {
            self.composite_present_render_pass
                .clone()
                .ok_or(NO_SWAPCHAIN)?
        } else {
            self.composite_render_pass.clone()
        };
        let target_view = ImageView::new_default(target_image)?;
        let framebuffer = Framebuffer::new(
            render_pass,
            FramebufferCreateInfo {
                attachments: vec![target_view],
                ..Default::default()
            },
        )?;

        self.framebuffer_cache
            .insert(cache_key, framebuffer.clone());
        Ok(framebuffer)
    }

    pub fn clear_framebuffer_cache(&mut self) {
        self.framebuffer_cache.clear();
    }

    /// The size of the finished picture.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), RenderError> {
        self.fit([width, height], self.render_percent)
    }

    /// Recreate all size-dependent GPU state. Runs in three steps:
    /// shared resources (G-buffer, HDR target) → per-pass `resize` →
    /// per-pass `rebind` against a fresh input snapshot. Errors carry the
    /// failing pass's name and propagate to the caller (the render thread
    /// forwards them to the main thread as `RenderEvent::RenderError`).
    fn fit(&mut self, output: [u32; 2], percent: u32) -> Result<(), RenderError> {
        let is_same = (self.output, self.render_percent) == (output, percent);
        if output.contains(&0) || (is_same && self.is_fit) {
            return Ok(());
        }
        (self.output, self.render_percent, self.is_fit) = (output, percent, false);
        let [width, height] = render_size(output, percent);

        self.last_frame.forget();
        self.resolve = None;
        self.supersample = None;

        // Shared resources every pass samples from: recreate first.
        let gbuffer = GBuffer::new(self.device.clone(), self.allocator.clone(), width, height)?;
        self.scene_depth_set = DescriptorSet::new(
            self.descriptor_set_allocator.clone(),
            self.scene_depth_set.layout().clone(),
            [scene_depth(&gbuffer, &self.ssao_sampler)],
            [],
        )
        .map_err(|e| RenderError::from(Box::<dyn std::error::Error>::from(e)))?;
        self.gbuffer = gbuffer;
        self.hdr_target = create_hdr_target(self.allocator.clone(), width, height)?;
        self.picture = match output == [width, height] {
            true => self.hdr_target.clone(),
            false => create_hdr_target(self.allocator.clone(), output[0], output[1])?,
        };

        // Phase 1: each pass recreates its own size-dependent targets.
        let ctx = PassResizeContext {
            allocator: self.allocator.clone(),
            width,
            height,
            output,
        };
        for pass in self.passes_mut() {
            let name = pass.name();
            pass.resize(&ctx).map_err(|e| RenderError::PassResize {
                pass: name,
                message: e.to_string(),
            })?;
        }

        // Phase 2: rebind cross-pass references against the new resources.
        self.rebind_passes()?;

        // They are of target images of the old size.
        self.framebuffer_cache.clear();

        self.is_fit = true;
        Ok(())
    }

    /// Pick the frame's ring slot, write its uniforms, which every scene pass
    /// reads, and record the cull of `views`: first the camera, then the shadow
    /// box if there is one. Safe to write: the caller's fence discipline
    /// guarantees the slot's previous GPU use was reclaimed (render thread
    /// reclaims the slot fence before calling `render`).
    fn prepare_frame(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        palette: Option<&SkinnedPaletteFrame>,
        uniforms: FrameUniforms,
        camera_position: Vec3,
        sky: Option<&DrawnSky>,
        local_lights: &[LocalLight],
        has_clusters: bool,
        meshes: &[DrawnMesh],
        props: Option<&FrameProps>,
        paint: Option<&FramePaint>,
        views: &[CullView],
    ) -> Result<PreparedFrame, Box<dyn std::error::Error>> {
        let (region, instances, slot, last) = match palette {
            Some(p) => {
                self.mesh_sets.saw_palette_frame = true;
                (
                    p.region.clone(),
                    p.instances.clone(),
                    p.slot,
                    p.last.clone(),
                )
            }
            None => {
                // Tests/tools only — shipping hosts always send `Some`.
                // `fallback_slot` rotates independently of the fence ring, so
                // a `None` frame after palette frames could rewrite uniforms
                // still referenced by an in-flight frame 1-3 slots back.
                debug_assert!(
                    !self.mesh_sets.saw_palette_frame,
                    "palette-less frame after palette-bearing frames: \
                     fallback slot rotation is not fence-synchronized"
                );
                self.mesh_sets.fallback_slot = (self.mesh_sets.fallback_slot + 1) % FRAME_SLOTS;
                (
                    self.mesh_sets.identity_region.clone(),
                    self.mesh_sets.identity_instances.clone(),
                    self.mesh_sets.fallback_slot,
                    None,
                )
            }
        };
        // Something has to be bound; nothing reads it without a last frame.
        let last = last.unwrap_or_else(|| FrameRegions {
            palette: region.clone(),
            instances: instances.clone(),
        });
        self.frame_set.write(slot, uniforms)?;
        self.frame_set.write_sky(slot, sky)?;
        self.render_counters.lights =
            self.frame_set
                .write_local_lights(slot, camera_position, local_lights, has_clusters)?
                as u32;
        let draws = self
            .cull
            .record(builder, slot, &instances, meshes, views, props)?;

        let arena = [
            props.map(FrameProps::world_id),
            paint.map(FramePaint::world_id),
        ];
        if arena != self.mesh_sets.arena {
            self.mesh_sets.geometry = PassMeshSet::default();
            self.mesh_sets.shadow = Default::default();
            self.mesh_sets.arena = arena;
        }
        let camera_visible = draws
            .visible(CAMERA_VIEW)
            .ok_or("the camera's view was not culled")?;
        let uniforms = self.frame_set.buffer(slot).as_bytes();
        let (palette, instances) = (region.as_bytes(), instances.as_bytes());
        let paint_texels = paint.map_or(&self.mesh_sets.no_paint, |paint| &paint.buffer);
        let geometry_set = self.mesh_sets.geometry.bind(
            &self.descriptor_set_allocator,
            self.geometry_pass.layout().set_layouts()[0].clone(),
            slot,
            &MeshBindings {
                palette,
                uniforms,
                instances,
                visible: camera_visible.as_bytes(),
                props: &draws.props,
                prop_materials: Some(&draws.prop_materials),
                paint: Some(paint_texels.as_bytes()),
                last: Some(&last),
            },
        )?;
        let mut shadow_sets = Vec::new();
        for (view, sets) in (FIRST_CASCADE_VIEW..).zip(&mut self.mesh_sets.shadow) {
            let Some(visible) = draws.visible(view) else {
                break;
            };
            shadow_sets.push(sets.bind(
                &self.descriptor_set_allocator,
                self.shadow_pass.layout().set_layouts()[0].clone(),
                slot,
                &MeshBindings {
                    palette,
                    uniforms,
                    instances,
                    visible: visible.as_bytes(),
                    props: &draws.props,
                    prop_materials: None,
                    paint: None,
                    last: None,
                },
            )?);
        }
        Ok(PreparedFrame {
            slot,
            draws,
            geometry_set,
            shadow_sets,
        })
    }

    /// Before a frame is drawn, and once for each: decides whether it goes on from the last
    /// one.
    pub fn begin_frame(&mut self, number: u64, shot: Shot, palette: Option<&SkinnedPaletteFrame>) {
        let has_last_places = palette.is_some_and(|palette| palette.last.is_some());
        if self.last_frame.begin(number, shot, has_last_places) {
            // Vulkano takes the first recording that uses an image for the one that gave it
            // its layout, and the GPU never got that one.
            self.is_fit = false;
        }
    }

    /// The frame is anti-aliased, and goes on from the last one or not. Returns its jitter.
    fn begin_resolve(&mut self, has_last: bool) -> Result<Vec2, RenderError> {
        let resolve = match self.resolve.take() {
            Some(resolve) => resolve,
            None => Resolve::new(
                &self.device,
                &self.allocator,
                &self.descriptor_set_allocator,
                &self.frame_set,
                &self.hdr_target,
                &self.picture,
                &self.gbuffer.velocity,
                &self.gbuffer.depth,
            )?,
        };
        Ok(self.resolve.insert(resolve).begin(has_last))
    }

    /// The work of the frame that gives these probes their light, or `None` without any. Once for
    /// a frame in samples, which are all of the same light.
    fn prepare_probes(
        &mut self,
        probes: Option<&[Arc<Packed>]>,
        sample: Option<u32>,
    ) -> Result<Option<Work>, RenderError> {
        // Once the GPU got a frame without them they are gone, whatever comes next.
        let is_gone = self.hearth_pass.as_ref().is_some_and(HearthPass::is_unused);
        if is_gone || (probes.is_some() && self.hearth_pass.is_none()) {
            self.hearth_pass = None;
            self.frame_set.set_probes(None);
            let sets = &self.descriptor_set_allocator;
            let pass = probes.map(|_| {
                let frame = &mut self.frame_set;
                HearthPass::new(&self.device, &self.allocator, sets, frame)
            });
            let pass = pass.transpose()?;
            let of = |layout: &_, index| self.frame_set.sets(sets, layout, index);
            let lighting = of(&self.lighting_pass.layout(), 3)?;
            let debug_view = of(&self.debug_view_pass.layout(), 1)?;
            let plankton = of(self.plankton_system.render_layout(), 2)?;
            self.lighting_frame_sets = lighting;
            self.debug_view_frame_sets = debug_view;
            self.plankton_frame_sets = plankton;
            // Only now: without these sets the next frame begins here again.
            self.hearth_pass = pass;
        }
        let Some(hearth) = &mut self.hearth_pass else {
            return Ok(None);
        };
        let Some(probes) = probes else {
            hearth.skip(true);
            return Ok(None);
        };
        Ok(Some(match sample.unwrap_or(0) {
            0 => hearth.plan(probes)?,
            _ => {
                // The GPU has done the first one, whatever becomes of the rest.
                hearth.submitted();
                Work::default()
            }
        }))
    }

    /// The GPU got the commands of the last [`render`](Self::render), and nothing about the
    /// frame failed. The next one goes on from it only then.
    pub fn frame_submitted(&mut self) {
        self.last_frame.submit();
        if let Some(hearth) = &mut self.hearth_pass {
            hearth.submitted();
        }
    }

    /// Whoever submits the command buffer keeps `materials` until the GPU is
    /// done: the buffer does not hold the textures. The same goes for `meshes`.
    /// `probes` are the cells that have their light from Hearth, the nearest first; without any
    /// list, or with `indirect_light` off in the settings, the sky's light is everywhere.
    /// With `every_light` a pixel goes through all of `local_lights` rather than those of
    /// its cluster: to compare with.
    ///
    /// Of a frame in samples only the picture is of use: the velocity of a new page of props is
    /// right in the first alone.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        meshes: &[DrawnMesh],
        props: Option<&FrameProps>,
        paint: Option<&FramePaint>,
        materials: &MaterialTable,
        light: &SceneLight,
        sky: Option<&DrawnSky>,
        probes: Option<&[Arc<Packed>]>,
        local_lights: &[LocalLight],
        every_light: bool,
        target: RenderTarget,
        wireframe: bool,
        grid_visible: bool,
        camera: &CameraView,
        debug_draw: &DebugDrawData,
        settings: &PostProcessingSettings,
        shadows: &ShadowSettings,
        debug_view: DebugView,
        outline: &Outline,
        plankton_emitters: &[crate::engine::rendering::frame_packet::PlanktonEmitterFrameData],
        palette: Option<&SkinnedPaletteFrame>,
        drawing: Drawing,
        mut timer: Option<&mut GpuTimer>,
    ) -> Result<RecordedFrame, RenderError> {
        crate::profile_function!();

        self.render_counters.reset();

        let Drawing { jitter, sample } = drawing;
        // A debug view shows values, of which there is no mean, and lines have no velocity.
        let is_picture = debug_view == DebugView::None && !wireframe;
        let resolves = settings.anti_aliasing && sample.is_none() && is_picture;
        // Only the resolve makes a larger picture of a smaller one.
        let percent = match resolves {
            true => (settings.render_scale_percent)
                .clamp(*RENDER_SCALE_PERCENT.start(), *RENDER_SCALE_PERCENT.end()),
            false => 100,
        };
        self.fit(self.output, percent)?;
        let render_size = UVec2::from(render_size(self.output, percent)).as_vec2();
        let output_size = UVec2::from(self.output).as_vec2();
        self.last_frame.record(camera);
        let last_camera = self.last_frame.camera().copied();
        let jitter = match resolves {
            true => self.begin_resolve(last_camera.is_some())?,
            false => {
                self.resolve = None;
                jitter
            }
        };
        self.render_counters.has_last_frame = last_camera.is_some().into();
        // The jitter goes into every pass of the scene, so that what they draw agrees with
        // the depth (`FrameUniforms::new` puts it into the mesh passes' own).
        let camera_pos = camera.position;
        let clip_from_relative =
            camera.jittered_projection(jitter, render_size) * camera.camera_from_relative;
        // Once, for the shadow passes and the cull alike.
        let cascades = (light.shadow_enabled > 0.5).then(|| {
            let direction = light.directional_light_dir.into();
            let up = sky.map_or_else(|| shadow_up(direction), |sky| sky.light.path.axis);
            cascades_around(direction, up, camera_pos, shadows)
        });
        let has_outline = !outline.is_empty();

        if has_outline {
            self.outline_pass.make_mask(
                &self.allocator,
                &self.descriptor_set_allocator,
                self.output,
            )?;
        }

        // What is drawn over the picture has no jitter and all of its pixels. Where that is not
        // true of the scene, it needs a depth of which it is.
        let over_scene = grid_visible || has_outline || debug_draw.can_be_hidden();
        let is_still = jitter == Vec2::ZERO && render_size == output_size;
        let needs_still_depth = over_scene && is_picture && !is_still;
        if needs_still_depth {
            self.still_depth_pass.make_target(
                &self.allocator,
                &self.descriptor_set_allocator,
                self.scene_depth_set.layout(),
                &self.ssao_sampler,
                self.output,
            )?;
        }

        // Another debug view has no sky that they could be lit with. They stay as they are
        // meanwhile.
        let shows_light = matches!(debug_view, DebugView::None | DebugView::Indirect);
        let probes = probes.filter(|_| settings.indirect_light);
        let hearth_work = match shows_light {
            true => self.prepare_probes(probes, sample)?,
            false => {
                if let Some(hearth) = &mut self.hearth_pass {
                    hearth.skip(false);
                }
                None
            }
        };

        let (target_framebuffer, overlay_render_pass, mut builder) = {
            crate::profile_scope!("command_buffer_setup");
            let present = matches!(target, RenderTarget::Swapchain { .. });
            let target_framebuffer =
                self.get_or_create_framebuffer(target.image().clone(), present)?;
            let overlay_render_pass = match present {
                true => (self.overlay_present_render_pass.clone()).ok_or(NO_SWAPCHAIN)?,
                false => self.overlay_render_pass.clone(),
            };
            let builder = AutoCommandBufferBuilder::primary(
                self.command_buffer_allocator.clone(),
                self.queue.queue_family_index(),
                CommandBufferUsage::OneTimeSubmit,
            )?;
            (target_framebuffer, overlay_render_pass, builder)
        };

        let mut views = cull_views(
            clip_from_relative,
            output_size.y,
            camera_pos,
            cascades.as_ref(),
        );
        if !is_still {
            views[0].frustum = frustum_with_border(camera, render_size);
        }
        let uniforms = FrameUniforms::new(
            camera,
            jitter,
            cascades.as_ref(),
            last_camera.as_ref(),
            render_size,
            output_size,
        )
        .with_paint(paint)
        .with_probes(hearth_work.is_some());
        // Whether the pass that writes the clusters runs, for the picture or the view of
        // them. The shader has to know: without it they are those of an older frame.
        let has_clusters = !local_lights.is_empty()
            && match debug_view {
                DebugView::None => !every_light,
                view => view == DebugView::Lights,
            };
        let PreparedFrame {
            slot,
            draws,
            geometry_set,
            shadow_sets,
        } = {
            crate::profile_scope!("cull");
            self.prepare_frame(
                &mut builder,
                palette,
                uniforms,
                camera_pos,
                sky,
                local_lights,
                has_clusters,
                meshes,
                props,
                paint,
                &views,
            )?
        };
        if let Some(timer) = timer.as_deref_mut() {
            timer.mark(&mut builder, "cull")?;
        }
        let outline_draws = has_outline
            .then(|| {
                let pass = &mut self.outline_pass;
                let camera = &views[CAMERA_VIEW as usize];
                pass.write_draws(&self.allocator, slot, outline, meshes, camera)
            })
            .transpose()?;

        // Particles are emitted and moved before the graph runs. Without an emitter too:
        // the pools of those that are gone are let go in time.
        // Once a frame, or they would move while it is drawn.
        if sample.unwrap_or(0) == 0 {
            self.plankton_system.update_frame(
                &mut builder,
                plankton_emitters,
                camera,
                light,
                sky,
            )?;
        }
        if !plankton_emitters.is_empty() {
            if let Some(timer) = timer.as_deref_mut() {
                timer.mark(&mut builder, "plankton_simulate")?;
            }
        }

        if sample.is_some() && self.supersample.is_none() {
            self.supersample = Some(Supersample::new(
                &self.device,
                self.allocator.clone(),
                &self.descriptor_set_allocator,
                &self.hdr_target,
            )?);
        }

        // Counters move into a RefCell during recording: multiple pass
        // executors (geometry, shadow) bump them while the graph's closures
        // hold shared borrows of `self`. Restored right after execution.
        let counters = std::cell::RefCell::new(std::mem::take(&mut self.render_counters));
        let counters_ref = &counters;
        // Executor closures are `move`: the ResourceIds they capture are
        // locals of the setup scope below, so by-ref capture would dangle.
        // Shared state enters as Copy references instead.
        let this: &Self = &*self;
        let target_fb_ref = &target_framebuffer;
        // What is drawn over the picture begins with this.
        let over_picture = &RenderPassBeginInfo {
            render_pass: overlay_render_pass,
            clear_values: vec![None],
            ..RenderPassBeginInfo::framebuffer(target_framebuffer.clone())
        };
        let draws_ref = &draws;
        let geometry_set_ref = &geometry_set;
        let shadow_sets_ref = &shadow_sets;
        let still_depth = this.still_depth_pass.target().filter(|_| needs_still_depth);
        // The depth that the grid, the outline and the lines read, as they bind it.
        let over_depth = still_depth.map_or(&this.scene_depth_set, |still| &still.set);

        let has_sky = sky.is_some() && shows_light;

        let mut graph = RenderGraph::new();
        {
            crate::profile_scope!("graph_setup");

            let gbuffer_normal = graph.declare_virtual("gbuffer_normal");
            let gbuffer_albedo = graph.declare_virtual("gbuffer_albedo");
            let gbuffer_material = graph.declare_virtual("gbuffer_material");
            let gbuffer_emissive = graph.declare_virtual("gbuffer_emissive");
            let gbuffer_velocity = graph.declare_virtual("gbuffer_velocity");
            let gbuffer_depth = graph.declare_virtual("gbuffer_depth");
            let target_res = graph.declare_virtual("target");
            let ssao_raw_res = graph.declare_virtual("ssao_raw");
            let ssao_blurred_res = graph.declare_virtual("ssao_blurred");
            let bloom_res = graph.declare_virtual("bloom_result");
            let lum_res = graph.declare_virtual("luminance_result");

            let light_clusters_res = graph.declare_virtual("light_clusters");
            let sky_res = graph.declare_virtual("sky");
            let hearth_res = graph.declare_virtual("hearth");
            let shadow_map_res = graph.import_image("shadow_map", self.shadow_pass.shadow_map());
            let hdr_res = graph.import_image("hdr_target", self.hdr_target.clone());
            // The resolved one.
            let picture_res = match self.resolve {
                Some(_) => graph.import_image("picture", self.picture.clone()),
                None => hdr_res,
            };

            let gbuffer_color = [
                gbuffer_normal,
                gbuffer_albedo,
                gbuffer_material,
                gbuffer_emissive,
            ];
            let shows_occlusion = debug_view == DebugView::Occlusion;
            let ssao_enabled = settings.ssao_enabled || shows_occlusion;

            // Each pass is registered with its declaration AND its executor in
            // one place — the graph owns dispatch (no name-based match), and
            // an executor-less pass is a hard error at execute time.
            graph.add_pass_with(
                "geometry",
                |b| {
                    for id in gbuffer_color {
                        b.write(id);
                    }
                    b.write(gbuffer_velocity);
                    b.write(gbuffer_depth);
                },
                move |ctx| {
                    for id in gbuffer_color {
                        ctx.mark_write(id);
                    }
                    ctx.mark_write(gbuffer_velocity);
                    ctx.mark_write(gbuffer_depth);
                    this.record_geometry_pass(
                        ctx.builder,
                        draws_ref,
                        materials,
                        geometry_set_ref,
                        wireframe,
                        counters_ref,
                    )
                },
            );

            let over_depth_res = match still_depth {
                Some(still) => {
                    let still_res = graph.declare_virtual("still_depth");
                    graph.add_pass_with(
                        "still_depth",
                        |b| {
                            b.write(still_res);
                        },
                        move |ctx| {
                            ctx.mark_write(still_res);
                            this.record_still_depth_pass(
                                ctx.builder,
                                still,
                                draws_ref,
                                materials,
                                geometry_set_ref,
                                counters_ref,
                            )
                        },
                    );
                    still_res
                }
                None => gbuffer_depth,
            };

            if light.shadow_enabled > 0.5 {
                graph.add_pass_with(
                    "shadow",
                    |b| {
                        b.write(shadow_map_res);
                    },
                    move |ctx| {
                        ctx.mark_write(shadow_map_res);
                        this.record_shadow_pass(
                            ctx.builder,
                            draws_ref,
                            shadow_sets_ref,
                            counters_ref,
                        )
                    },
                );
            }

            if ssao_enabled {
                graph.add_pass_with(
                    "ssao",
                    |b| {
                        b.read(gbuffer_depth);
                        b.read(gbuffer_normal);
                        b.write(ssao_raw_res);
                    },
                    move |ctx| {
                        ctx.mark_read(gbuffer_depth);
                        ctx.mark_read(gbuffer_normal);
                        ctx.mark_write(ssao_raw_res);
                        this.record_ssao_pass(ctx.builder, slot, settings)
                    },
                );

                graph.add_pass_with(
                    "ssao_blur",
                    |b| {
                        b.read(ssao_raw_res);
                        b.write(ssao_blurred_res);
                    },
                    move |ctx| {
                        ctx.mark_read(ssao_raw_res);
                        ctx.mark_write(ssao_blurred_res);
                        this.record_ssao_blur_pass(ctx.builder)
                    },
                );
            }

            if has_clusters {
                graph.add_pass_with(
                    "light_clusters",
                    |b| {
                        b.write(light_clusters_res);
                    },
                    move |ctx| {
                        ctx.mark_write(light_clusters_res);
                        let set = this.light_cluster_frame_sets[slot].clone();
                        this.light_cluster_pass.record(ctx.builder, set, camera)
                    },
                );
            }

            if has_sky {
                graph.add_pass_with(
                    "sky",
                    |b| {
                        b.write(sky_res);
                    },
                    move |ctx| {
                        ctx.mark_write(sky_res);
                        this.sky_pass.record(ctx.builder, slot)
                    },
                );
            }

            let hearth = this.hearth_pass.as_ref().zip(hearth_work.as_ref());
            if let Some((hearth, work)) = hearth {
                graph.add_pass_with(
                    "hearth",
                    |b| {
                        if has_sky {
                            b.read(sky_res);
                        }
                        b.write(hearth_res);
                    },
                    move |ctx| {
                        if has_sky {
                            ctx.mark_read(sky_res);
                        }
                        ctx.mark_write(hearth_res);
                        let (above, below) = (light.ambient_above, light.ambient_below);
                        hearth.record(ctx.builder, slot, work, above, below)
                    },
                );
            }

            graph.add_pass_with(
                "lighting",
                |b| {
                    for id in gbuffer_color {
                        b.read(id);
                    }
                    b.read(gbuffer_depth);
                    b.read(shadow_map_res);
                    // The lighting shader samples the blurred SSAO texture when
                    // SSAO is on. This read was previously undeclared — the
                    // culler saw no consumer of ssao_blurred and removed the
                    // SSAO passes entirely, and ordering relied on the
                    // insertion-order tiebreak.
                    if ssao_enabled {
                        b.read(ssao_blurred_res);
                    }
                    if has_clusters {
                        b.read(light_clusters_res);
                    }
                    if has_sky {
                        b.read(sky_res);
                    }
                    if hearth.is_some() {
                        b.read(hearth_res);
                    }
                    b.write(hdr_res);
                },
                move |ctx| {
                    for id in gbuffer_color {
                        ctx.mark_read(id);
                    }
                    ctx.mark_read(gbuffer_depth);
                    ctx.mark_read(shadow_map_res);
                    if ssao_enabled {
                        ctx.mark_read(ssao_blurred_res);
                    }
                    if has_clusters {
                        ctx.mark_read(light_clusters_res);
                    }
                    if has_sky {
                        ctx.mark_read(sky_res);
                    }
                    if hearth.is_some() {
                        ctx.mark_read(hearth_res);
                    }
                    ctx.mark_write(hdr_res);
                    this.record_lighting_pass(ctx.builder, light, slot, ssao_enabled)
                },
            );

            if self.plankton_system.has_pending_draws() {
                graph.add_pass_with(
                    "plankton",
                    |b| {
                        b.read(gbuffer_depth);
                        if has_sky {
                            b.read(sky_res);
                        }
                        if hearth.is_some() {
                            b.read(hearth_res);
                        }
                        b.modify(hdr_res);
                    },
                    move |ctx| {
                        crate::profile_scope!("plankton_pass");
                        ctx.mark_read(gbuffer_depth);
                        if has_sky {
                            ctx.mark_read(sky_res);
                        }
                        if hearth.is_some() {
                            ctx.mark_read(hearth_res);
                        }
                        // Blends over existing HDR content: read + write = modify.
                        ctx.mark_read(hdr_res);
                        ctx.mark_write(hdr_res);
                        let frame_set = &this.plankton_frame_sets[slot];
                        this.plankton_system
                            .render_particles(ctx.builder, frame_set)
                    },
                );
            }

            if let (Some(sample), Some(supersample)) = (sample, &this.supersample) {
                graph.add_pass_with(
                    "supersample",
                    |b| {
                        b.modify(hdr_res);
                    },
                    move |ctx| {
                        ctx.mark_read(hdr_res);
                        ctx.mark_write(hdr_res);
                        supersample.record(ctx.builder, sample)
                    },
                );
            }

            if let Some(resolve) = &this.resolve {
                graph.add_pass_with(
                    "resolve",
                    |b| {
                        b.read(gbuffer_velocity);
                        b.read(gbuffer_depth);
                        b.read(hdr_res);
                        b.write(picture_res);
                    },
                    move |ctx| {
                        ctx.mark_read(gbuffer_velocity);
                        ctx.mark_read(gbuffer_depth);
                        ctx.mark_read(hdr_res);
                        ctx.mark_write(picture_res);
                        resolve.record(ctx.builder, slot)
                    },
                );
            }

            if settings.bloom_enabled {
                graph.add_pass_with(
                    "bloom",
                    |b| {
                        b.read(picture_res);
                        b.write(bloom_res);
                    },
                    move |ctx| {
                        ctx.mark_read(picture_res);
                        ctx.mark_write(bloom_res);
                        this.record_bloom_pass(ctx.builder, settings)
                    },
                );
            }

            if matches!(settings.exposure_mode, ExposureMode::Auto) {
                graph.add_pass_with(
                    "luminance",
                    |b| {
                        b.read(picture_res);
                        b.write(lum_res);
                    },
                    move |ctx| {
                        ctx.mark_read(picture_res);
                        ctx.mark_write(lum_res);
                        this.record_luminance_pass(ctx.builder)
                    },
                );
            }

            if debug_view == DebugView::None {
                graph.add_pass_with(
                    "composite",
                    |b| {
                        b.read(picture_res);
                        b.read(bloom_res);
                        b.read(lum_res);
                        b.write(target_res);
                    },
                    move |ctx| {
                        ctx.mark_read(picture_res);
                        ctx.mark_read(bloom_res);
                        ctx.mark_read(lum_res);
                        ctx.mark_write(target_res);
                        this.record_composite_pass(ctx.builder, target_fb_ref, settings)
                    },
                );
            } else {
                // Nothing reads the lit picture then: the culler drops the
                // passes that make it.
                let shown = [
                    gbuffer_normal,
                    gbuffer_albedo,
                    gbuffer_material,
                    gbuffer_velocity,
                    gbuffer_depth,
                ];
                graph.add_pass_with(
                    "debug_view",
                    |b| {
                        for id in shown {
                            b.read(id);
                        }
                        if shows_occlusion {
                            b.read(ssao_blurred_res);
                        }
                        if has_clusters {
                            b.read(light_clusters_res);
                        }
                        if has_sky {
                            b.read(sky_res);
                        }
                        if hearth.is_some() {
                            b.read(hearth_res);
                        }
                        b.write(target_res);
                    },
                    move |ctx| {
                        for id in shown {
                            ctx.mark_read(id);
                        }
                        if shows_occlusion {
                            ctx.mark_read(ssao_blurred_res);
                        }
                        if has_clusters {
                            ctx.mark_read(light_clusters_res);
                        }
                        if has_sky {
                            ctx.mark_read(sky_res);
                        }
                        if hearth.is_some() {
                            ctx.mark_read(hearth_res);
                        }
                        ctx.mark_write(target_res);
                        this.record_debug_view_pass(
                            ctx.builder,
                            target_fb_ref,
                            debug_view,
                            camera,
                            light,
                            slot,
                        )
                    },
                );
            }

            if grid_visible {
                graph.add_pass_with(
                    "grid",
                    |b| {
                        b.read(over_depth_res);
                        b.modify(target_res);
                    },
                    move |ctx| {
                        ctx.mark_read(over_depth_res);
                        // Alpha-blends over the composited target: modify.
                        ctx.mark_read(target_res);
                        ctx.mark_write(target_res);
                        this.record_grid_pass(ctx.builder, over_picture, over_depth, slot)
                    },
                );
            }

            if let Some(outline_draws) = &outline_draws {
                let mask_res = graph.declare_virtual("outline_mask");
                graph.add_pass_with(
                    "outline_mask",
                    |b| {
                        b.read(over_depth_res);
                        b.write(mask_res);
                    },
                    move |ctx| {
                        ctx.mark_read(over_depth_res);
                        ctx.mark_write(mask_res);
                        this.record_outline_mask_pass(
                            ctx.builder,
                            meshes,
                            outline_draws,
                            geometry_set_ref,
                            over_depth,
                            counters_ref,
                        )
                    },
                );
                graph.add_pass_with(
                    "outline",
                    |b| {
                        b.read(mask_res);
                        b.modify(target_res);
                    },
                    move |ctx| {
                        ctx.mark_read(mask_res);
                        // Alpha-blends over the composited target: modify.
                        ctx.mark_read(target_res);
                        ctx.mark_write(target_res);
                        this.record_outline_pass(ctx.builder, over_picture, outline)
                    },
                );
            }

            if !debug_draw.is_empty() {
                graph.add_pass_with(
                    "debug_draw",
                    |b| {
                        b.read(over_depth_res);
                        b.modify(target_res);
                    },
                    move |ctx| {
                        ctx.mark_read(over_depth_res);
                        // Alpha-blends over the composited target: modify.
                        ctx.mark_read(target_res);
                        ctx.mark_write(target_res);
                        this.record_debug_draw_pass(
                            ctx.builder,
                            over_picture,
                            over_depth,
                            debug_draw,
                            slot,
                        )
                    },
                );
            }

            graph.mark_output(target_res);
            graph.enable_culling();
            graph.compile()?;
        }

        graph.execute(&mut builder, timer)?;
        drop(graph);
        self.render_counters = counters.into_inner();
        if let Some(resolve) = &mut self.resolve {
            resolve.end();
        }
        self.render_counters.gpu_memory_bytes = self.allocator.live_bytes();

        let commands = {
            crate::profile_scope!("command_buffer_build");
            builder.build()?
        };

        let clusters = has_clusters.then(|| DrawnClusters {
            clusters: self.frame_set.clusters(slot).clone(),
            depth: self.gbuffer.depth.image().clone(),
            uniforms,
        });
        Ok(RecordedFrame {
            commands,
            draws,
            views,
            clusters,
        })
    }

    pub fn render_counters(&self) -> &RenderCounters {
        &self.render_counters
    }

    /// For [`MaterialStore::new`](crate::engine::rendering::rendering_3d::MaterialStore::new).
    /// A rebuilt geometry pipeline keeps it.
    pub fn material_layout(&self) -> Arc<DescriptorSetLayout> {
        self.geometry_pass.layout().set_layouts()[MATERIAL_SET].clone()
    }

    /// The pipelines this renderer draws with. The editor's main thread
    /// rebuilds one when its shader changes: the next frame takes the new one.
    #[cfg(feature = "editor")]
    pub fn pipelines(&self) -> &Arc<PipelineRegistry> {
        &self.pipeline_registry
    }

    fn record_shadow_pass(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        draws: &IndirectDraws,
        skin_sets: &[Arc<DescriptorSet>],
        counters: &std::cell::RefCell<RenderCounters>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        crate::profile_scope!("shadow_pass");

        let shadow_viewport = vulkano::pipeline::graphics::viewport::Viewport {
            offset: [0.0, 0.0],
            extent: [SHADOW_MAP_SIZE as f32; 2],
            depth_range: 0.0..=1.0,
        };
        let shadow_scissor = vulkano::pipeline::graphics::viewport::Scissor {
            offset: [0, 0],
            extent: [SHADOW_MAP_SIZE; 2],
        };

        let layout = self.shadow_pass.layout();
        builder
            .bind_pipeline_graphics(self.shadow_pass.pipeline())?
            .set_viewport(0, smallvec![shadow_viewport])?
            .set_scissor(0, smallvec![shadow_scissor])?;
        for (cascade, skin_set) in skin_sets.iter().enumerate() {
            builder
                .begin_render_pass(
                    RenderPassBeginInfo {
                        clear_values: vec![Some(1.0.into())],
                        ..RenderPassBeginInfo::framebuffer(self.shadow_pass.framebuffer(cascade))
                    },
                    SubpassBeginInfo {
                        contents: SubpassContents::Inline,
                        ..Default::default()
                    },
                )?
                .bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    layout.clone(),
                    0,
                    skin_set.clone(),
                )?
                .push_constants(
                    layout.clone(),
                    0,
                    shadow_vs::Target {
                        cascade: cascade as u32,
                    },
                )?;
            // SAFETY: the pass, its pipeline and its set, which has this cascade's
            // list, are bound above.
            let calls = unsafe { draws.draw(builder, FIRST_CASCADE_VIEW + cascade as u32) }?;
            builder.end_render_pass(SubpassEndInfo::default())?;
            let mut counters = counters.borrow_mut();
            counters.draw_calls += calls;
            counters.shadow_indirect_draws[cascade] += calls;
        }
        Ok(())
    }

    fn record_geometry_pass(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        draws: &IndirectDraws,
        materials: &MaterialTable,
        skin_set: &Arc<DescriptorSet>,
        wireframe: bool,
        counters: &std::cell::RefCell<RenderCounters>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        crate::profile_scope!("geometry_pass");

        let pipeline = self
            .geometry_pass
            .pipeline(&self.pipeline_registry, wireframe);

        let gbuffer_extent = self.gbuffer.framebuffer.extent();
        let viewport = vulkano::pipeline::graphics::viewport::Viewport {
            offset: [0.0, 0.0],
            extent: [gbuffer_extent[0] as f32, gbuffer_extent[1] as f32],
            depth_range: 0.0..=1.0,
        };
        let scissor = vulkano::pipeline::graphics::viewport::Scissor {
            offset: [0, 0],
            extent: [gbuffer_extent[0], gbuffer_extent[1]],
        };

        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![
                        Some([0.0, 0.0, 0.0, 1.0].into()),
                        Some([0.0, 0.0, 0.0, 1.0].into()),
                        Some([0.0, 0.0, 0.0, 1.0].into()),
                        Some([0.0, 0.0, 0.0, 0.0].into()), // emissive
                        Some([0.0, 0.0].into()),           // velocity
                        Some(SCENE_DEPTH_CLEAR.into()),
                    ],
                    ..RenderPassBeginInfo::framebuffer(self.gbuffer.framebuffer.clone())
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..Default::default()
                },
            )?
            .bind_pipeline_graphics(pipeline)?
            .set_viewport(0, smallvec![viewport])?
            .set_scissor(0, smallvec![scissor])?;

        {
            crate::profile_scope!("mesh_loop");
            let mut counters = counters.borrow_mut();
            let geom_layout = self.geometry_pass.layout();
            builder.bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                geom_layout.clone(),
                0,
                (skin_set.clone(), materials.set().clone()),
            )?;
            counters.material_changes += 1;
            // SAFETY: the pass, its pipeline and both sets, the first with the
            // camera's list, are bound above, and the packet holds the materials
            // until the frame is done.
            let calls = unsafe { draws.draw(builder, CAMERA_VIEW) }?;
            counters.draw_calls += calls;
            counters.geometry_indirect_draws += calls;
        }

        builder.end_render_pass(SubpassEndInfo::default())?;
        Ok(())
    }

    /// The geometry pass's meshes again, with its sets, for their depth alone.
    fn record_still_depth_pass(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        still: &StillDepth,
        draws: &IndirectDraws,
        materials: &MaterialTable,
        skin_set: &Arc<DescriptorSet>,
        counters: &std::cell::RefCell<RenderCounters>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        crate::profile_scope!("still_depth_pass");

        let (viewport, scissor) = whole(&still.framebuffer);
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![Some(SCENE_DEPTH_CLEAR.into())],
                    ..RenderPassBeginInfo::framebuffer(still.framebuffer.clone())
                },
                SubpassBeginInfo::default(),
            )?
            .bind_pipeline_graphics(self.still_depth_pass.pipeline())?
            .set_viewport(0, smallvec![viewport])?
            .set_scissor(0, smallvec![scissor])?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                self.geometry_pass.layout(),
                0,
                (skin_set.clone(), materials.set().clone()),
            )?;
        // SAFETY: the pass, its pipeline and both sets, as the geometry pass binds them,
        // are bound above.
        let calls = unsafe { draws.draw(builder, CAMERA_VIEW) }?;
        counters.borrow_mut().draw_calls += calls;
        builder.end_render_pass(SubpassEndInfo::default())?;
        Ok(())
    }

    fn record_lighting_pass(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        light: &SceneLight,
        slot: usize,
        ssao_enabled: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        crate::profile_scope!("lighting_pass");

        let hdr_framebuffer = self
            .lighting_pass
            .hdr_framebuffer()
            .ok_or("lighting hdr framebuffer not prepared")?
            .clone();
        let gbuffer_set = self
            .lighting_pass
            .gbuffer_set()
            .ok_or("lighting gbuffer set not prepared")?
            .clone();
        let shadow_set = self
            .lighting_pass
            .shadow_set()
            .ok_or("lighting shadow set not prepared")?
            .clone();
        let ssao_set = if ssao_enabled {
            self.lighting_pass.ssao_set()
        } else {
            self.lighting_pass.ssao_fallback_set()
        }
        .ok_or("lighting ssao set not prepared")?
        .clone();

        let hdr_extent = hdr_framebuffer.extent();
        let hdr_viewport = vulkano::pipeline::graphics::viewport::Viewport {
            offset: [0.0, 0.0],
            extent: [hdr_extent[0] as f32, hdr_extent[1] as f32],
            depth_range: 0.0..=1.0,
        };
        let hdr_scissor = vulkano::pipeline::graphics::viewport::Scissor {
            offset: [0, 0],
            extent: [hdr_extent[0], hdr_extent[1]],
        };

        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![Some([0.0, 0.0, 0.0, 1.0].into())],
                    ..RenderPassBeginInfo::framebuffer(hdr_framebuffer)
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..Default::default()
                },
            )?
            .bind_pipeline_graphics(self.lighting_pass.pipeline(&self.pipeline_registry))?
            .set_viewport(0, smallvec![hdr_viewport])?
            .set_scissor(0, smallvec![hdr_scissor])?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                self.lighting_pass.layout(),
                0,
                gbuffer_set,
            )?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                self.lighting_pass.layout(),
                1,
                shadow_set,
            )?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                self.lighting_pass.layout(),
                2,
                ssao_set,
            )?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                self.lighting_pass.layout(),
                3,
                self.lighting_frame_sets[slot].clone(),
            )?
            .push_constants(self.lighting_pass.layout(), 0, *light)?;
        unsafe {
            builder.draw(3, 1, 0, 0)?;
        }
        builder.end_render_pass(SubpassEndInfo::default())?;
        Ok(())
    }

    fn record_composite_pass(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        target_framebuffer: &Arc<Framebuffer>,
        settings: &PostProcessingSettings,
    ) -> Result<(), Box<dyn std::error::Error>> {
        crate::profile_scope!("composite_pass");

        let composite_set = self
            .composite_pass
            .descriptor_set()
            .ok_or("composite set not prepared")?
            .clone();

        let target_extent = target_framebuffer.extent();
        let target_viewport = vulkano::pipeline::graphics::viewport::Viewport {
            offset: [0.0, 0.0],
            extent: [target_extent[0] as f32, target_extent[1] as f32],
            depth_range: 0.0..=1.0,
        };
        let target_scissor = vulkano::pipeline::graphics::viewport::Scissor {
            offset: [0, 0],
            extent: [target_extent[0], target_extent[1]],
        };

        let exposure_val = match settings.exposure_mode {
            ExposureMode::Manual(v) => v,
            ExposureMode::Auto => 1.0,
        };
        let composite_push = CompositePushConstants {
            exposure: exposure_val,
            bloom_intensity: if settings.bloom_enabled {
                settings.bloom_intensity
            } else {
                0.0
            },
            vignette_intensity: settings.vignette_intensity,
            tone_map_mode: match settings.tone_map_mode {
                ToneMapMode::Reinhard => 0.0,
                ToneMapMode::AcesFilmic => 1.0,
            },
            exposure_mode: match settings.exposure_mode {
                ExposureMode::Auto => 0.0,
                ExposureMode::Manual(_) => 1.0,
            },
            _pad0: 0.0,
            _pad1: 0.0,
            _pad2: 0.0,
        };

        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![Some([0.0, 0.0, 0.0, 1.0].into())],
                    ..RenderPassBeginInfo::framebuffer(target_framebuffer.clone())
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..Default::default()
                },
            )?
            .bind_pipeline_graphics(self.composite_pass.pipeline())?
            .set_viewport(0, smallvec![target_viewport])?
            .set_scissor(0, smallvec![target_scissor])?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                self.composite_pass.layout(),
                0,
                composite_set,
            )?
            .push_constants(self.composite_pass.layout(), 0, composite_push)?;
        unsafe {
            builder.draw(3, 1, 0, 0)?;
        }
        builder.end_render_pass(SubpassEndInfo::default())?;
        Ok(())
    }

    fn record_debug_view_pass(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        target_framebuffer: &Arc<Framebuffer>,
        view: DebugView,
        camera: &CameraView,
        light: &SceneLight,
        slot: usize,
    ) -> Result<(), Box<dyn std::error::Error>> {
        crate::profile_scope!("debug_view_pass");

        let pass = &self.debug_view_pass;
        let set = pass.descriptor_set().ok_or("debug view set not prepared")?;
        let extent = target_framebuffer.extent();
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![Some([0.0, 0.0, 0.0, 1.0].into())],
                    ..RenderPassBeginInfo::framebuffer(target_framebuffer.clone())
                },
                SubpassBeginInfo::default(),
            )?
            .bind_pipeline_graphics(pass.pipeline())?
            .set_viewport(
                0,
                smallvec![vulkano::pipeline::graphics::viewport::Viewport {
                    offset: [0.0, 0.0],
                    extent: [extent[0] as f32, extent[1] as f32],
                    depth_range: 0.0..=1.0,
                }],
            )?
            .set_scissor(
                0,
                smallvec![vulkano::pipeline::graphics::viewport::Scissor {
                    offset: [0, 0],
                    extent: [extent[0], extent[1]],
                }],
            )?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                pass.layout(),
                0,
                (set.clone(), self.debug_view_frame_sets[slot].clone()),
            )?
            .push_constants(
                pass.layout(),
                0,
                debug_view_fs::DebugViewParams {
                    view: view as u32,
                    near: camera.near,
                    far: camera.far.into(),
                    ambient_above: light.ambient_above.into(),
                    ambient_below: light.ambient_below,
                },
            )?;
        unsafe {
            builder.draw(3, 1, 0, 0)?;
        }
        builder.end_render_pass(SubpassEndInfo::default())?;
        Ok(())
    }

    fn record_grid_pass(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        over_picture: &RenderPassBeginInfo,
        depth: &Arc<DescriptorSet>,
        slot: usize,
    ) -> Result<(), Box<dyn std::error::Error>> {
        crate::profile_scope!("grid_pass");

        let (viewport, scissor) = whole(&over_picture.framebuffer);
        let sets = [&self.grid_frame_sets[slot], depth].map(Clone::clone);
        builder
            .begin_render_pass(over_picture.clone(), SubpassBeginInfo::default())?
            .bind_pipeline_graphics(self.grid_pass.pipeline())?
            .set_viewport(0, smallvec![viewport])?
            .set_scissor(0, smallvec![scissor])?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                self.grid_pass.layout(),
                0,
                sets.to_vec(),
            )?;
        unsafe {
            builder.draw(4, 1, 0, 0)?;
        }
        builder.end_render_pass(SubpassEndInfo::default())?;
        Ok(())
    }

    /// Every instance, whether the camera's view has it or not: at most what is selected.
    fn record_outline_mask_pass(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        meshes: &[DrawnMesh],
        outlined: &OutlineDraws,
        mesh_set: &Arc<DescriptorSet>,
        depth: &Arc<DescriptorSet>,
        counters: &std::cell::RefCell<RenderCounters>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        crate::profile_scope!("outline_mask_pass");

        let pass = &self.outline_pass;
        let mask = pass.mask().ok_or("outline mask not made")?;
        let (viewport, scissor) = whole(&mask.framebuffer);
        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![Some([0.0; 4].into())],
                    ..RenderPassBeginInfo::framebuffer(mask.framebuffer.clone())
                },
                SubpassBeginInfo::default(),
            )?
            .bind_pipeline_graphics(pass.mask_pipeline())?
            .set_viewport(0, smallvec![viewport])?
            .set_scissor(0, smallvec![scissor])?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                pass.mask_layout(),
                0,
                (mesh_set.clone(), depth.clone()),
            )?
            .bind_vertex_buffers(1, outlined.instances.clone())?;
        let mut bound = None;
        for draw in &outlined.draws {
            let mesh = meshes
                .get(draw.mesh as usize)
                .ok_or("an outline of a mesh that the frame does not draw")?;
            let block = Some(mesh.geometry.range().block_number);
            if bound != block {
                mesh.geometry.bind(builder)?;
                bound = block;
            }
            let params = mask_fs::OutlineMaskParams {
                is_first: draw.is_first.into(),
            };
            builder.push_constants(pass.mask_layout(), 0, params)?;
            mesh.geometry
                .draw_bound(builder, draw.level, draw.instances.clone())?;
        }
        counters.borrow_mut().draw_calls += outlined.draws.len() as u32;
        builder.end_render_pass(SubpassEndInfo::default())?;
        Ok(())
    }

    fn record_outline_pass(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        over_picture: &RenderPassBeginInfo,
        outline: &Outline,
    ) -> Result<(), Box<dyn std::error::Error>> {
        crate::profile_scope!("outline_pass");

        let pass = &self.outline_pass;
        let mask = pass.mask().ok_or("outline mask not made")?;
        let (viewport, scissor) = whole(&over_picture.framebuffer);
        let [r, g, b] = outline.first_color;
        let [other_r, other_g, other_b] = outline.others_color;
        builder
            .begin_render_pass(over_picture.clone(), SubpassBeginInfo::default())?
            .bind_pipeline_graphics(pass.pipeline())?
            .set_viewport(0, smallvec![viewport])?
            .set_scissor(0, smallvec![scissor])?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                pass.layout(),
                0,
                mask.set.clone(),
            )?
            .push_constants(
                pass.layout(),
                0,
                outline_fs::OutlineParams {
                    first: [r, g, b, 1.0],
                    others: [other_r, other_g, other_b, 1.0],
                    scale: outline.scale,
                },
            )?;
        unsafe {
            builder.draw(3, 1, 0, 0)?;
        }
        builder.end_render_pass(SubpassEndInfo::default())?;
        Ok(())
    }

    fn record_debug_draw_pass(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        over_picture: &RenderPassBeginInfo,
        depth: &Arc<DescriptorSet>,
        lines: &DebugDrawData,
        slot: usize,
    ) -> Result<(), Box<dyn std::error::Error>> {
        crate::profile_scope!("debug_draw_pass");

        let pass = &self.debug_draw_pass;
        let (viewport, scissor) = whole(&over_picture.framebuffer);
        let sets = [&self.debug_draw_frame_sets[slot], depth].map(Clone::clone);
        builder
            .begin_render_pass(over_picture.clone(), SubpassBeginInfo::default())?
            .bind_pipeline_graphics(pass.pipeline())?
            .set_viewport(0, smallvec![viewport])?
            .set_scissor(0, smallvec![scissor])?
            .bind_descriptor_sets(PipelineBindPoint::Graphics, pass.layout(), 0, sets.to_vec())?;
        for (vertices, count, is_hidden) in [
            (&lines.depth_buffer, lines.depth_vertex_count, true),
            (
                &lines.static_depth_buffer,
                lines.static_depth_vertex_count,
                true,
            ),
            (&lines.overlay_buffer, lines.overlay_vertex_count, false),
        ] {
            let Some(vertices) = vertices else { continue };
            let params = debug_lines_fs::DebugLineParams {
                is_hidden: is_hidden.into(),
            };
            builder
                .push_constants(pass.layout(), 0, params)?
                .bind_vertex_buffers(0, vertices.clone())?;
            unsafe {
                builder.draw(count, 1, 0, 0)?;
            }
        }
        builder.end_render_pass(SubpassEndInfo::default())?;
        Ok(())
    }

    fn record_ssao_pass(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        slot: usize,
        settings: &PostProcessingSettings,
    ) -> Result<(), Box<dyn std::error::Error>> {
        crate::profile_scope!("ssao_pass");

        let fb = self.ssao_pass.ssao_raw_framebuffer();
        let extent = fb.extent();
        let viewport = vulkano::pipeline::graphics::viewport::Viewport {
            offset: [0.0, 0.0],
            extent: [extent[0] as f32, extent[1] as f32],
            depth_range: 0.0..=1.0,
        };
        let scissor = vulkano::pipeline::graphics::viewport::Scissor {
            offset: [0, 0],
            extent: [extent[0], extent[1]],
        };

        let ssao_desc = self
            .ssao_pass
            .ssao_gbuffer_set()
            .ok_or("ssao gbuffer set not prepared")?
            .clone();
        let kernel_desc = self
            .ssao_pass
            .ssao_kernel_set()
            .ok_or("ssao kernel set not prepared")?
            .clone();

        let push = SsaoPushConstants {
            screen_size: [extent[0] as f32, extent[1] as f32],
            radius: settings.ssao_radius,
            bias: settings.ssao_bias,
        };

        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![None],
                    ..RenderPassBeginInfo::framebuffer(fb)
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..Default::default()
                },
            )?
            .bind_pipeline_graphics(self.ssao_pass.ssao_pipeline())?
            .set_viewport(0, smallvec![viewport])?
            .set_scissor(0, smallvec![scissor])?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                self.ssao_pass.ssao_layout().clone(),
                0,
                ssao_desc,
            )?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                self.ssao_pass.ssao_layout().clone(),
                1,
                kernel_desc,
            )?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                self.ssao_pass.ssao_layout().clone(),
                2,
                self.ssao_frame_sets[slot].clone(),
            )?
            .push_constants(self.ssao_pass.ssao_layout().clone(), 0, push)?;
        unsafe {
            builder.draw(3, 1, 0, 0)?;
        }
        builder.end_render_pass(SubpassEndInfo::default())?;
        Ok(())
    }

    fn record_ssao_blur_pass(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        crate::profile_scope!("ssao_blur_pass");

        let fb = self.ssao_pass.ssao_blur_framebuffer();
        let extent = fb.extent();
        let viewport = vulkano::pipeline::graphics::viewport::Viewport {
            offset: [0.0, 0.0],
            extent: [extent[0] as f32, extent[1] as f32],
            depth_range: 0.0..=1.0,
        };
        let scissor = vulkano::pipeline::graphics::viewport::Scissor {
            offset: [0, 0],
            extent: [extent[0], extent[1]],
        };

        let blur_desc = self
            .ssao_pass
            .blur_set()
            .ok_or("ssao blur set not prepared")?
            .clone();

        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![None],
                    ..RenderPassBeginInfo::framebuffer(fb)
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..Default::default()
                },
            )?
            .bind_pipeline_graphics(self.ssao_pass.blur_pipeline())?
            .set_viewport(0, smallvec![viewport])?
            .set_scissor(0, smallvec![scissor])?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                self.ssao_pass.blur_layout().clone(),
                0,
                blur_desc,
            )?;
        unsafe {
            builder.draw(3, 1, 0, 0)?;
        }
        builder.end_render_pass(SubpassEndInfo::default())?;
        Ok(())
    }

    fn record_luminance_pass(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        crate::profile_scope!("luminance_pass");

        let level_count = self.luminance_pass.level_count();
        let level_fbs = self.luminance_pass.level_framebuffers();
        let level_sizes = self.luminance_pass.level_sizes();

        for i in 0..level_count {
            let size = level_sizes[i];
            let viewport = vulkano::pipeline::graphics::viewport::Viewport {
                offset: [0.0, 0.0],
                extent: [size as f32, size as f32],
                depth_range: 0.0..=1.0,
            };
            let scissor = vulkano::pipeline::graphics::viewport::Scissor {
                offset: [0, 0],
                extent: [size, size],
            };

            let desc = self
                .luminance_pass
                .level_set(i)
                .ok_or("luminance level set not prepared")?
                .clone();

            let push = LuminancePush {
                is_first_pass: if i == 0 { 1.0 } else { 0.0 },
                _pad0: 0.0,
                _pad1: 0.0,
                _pad2: 0.0,
            };

            builder
                .begin_render_pass(
                    RenderPassBeginInfo {
                        clear_values: vec![None],
                        ..RenderPassBeginInfo::framebuffer(level_fbs[i].clone())
                    },
                    SubpassBeginInfo {
                        contents: SubpassContents::Inline,
                        ..Default::default()
                    },
                )?
                .bind_pipeline_graphics(self.luminance_pass.pipeline())?
                .set_viewport(0, smallvec![viewport])?
                .set_scissor(0, smallvec![scissor])?
                .bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    self.luminance_pass.layout().clone(),
                    0,
                    desc,
                )?
                .push_constants(self.luminance_pass.layout().clone(), 0, push)?;
            unsafe {
                builder.draw(3, 1, 0, 0)?;
            }
            builder.end_render_pass(SubpassEndInfo::default())?;
        }

        Ok(())
    }

    fn record_bloom_pass(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        settings: &PostProcessingSettings,
    ) -> Result<(), Box<dyn std::error::Error>> {
        crate::profile_scope!("bloom_pass");

        // The mip chain is allocated at its full depth; the setting only
        // limits how far down the downsample/upsample walk goes.
        let mip_count = (settings.bloom_mip_count as usize).clamp(1, self.bloom_pass.mip_count());
        let mip_sizes = self.bloom_pass.mip_sizes();
        let mip_fbs = self.bloom_pass.mip_framebuffers();
        let additive_fbs = self.bloom_pass.additive_framebuffers();

        // Threshold: HDR → mip[0]
        {
            let size = mip_sizes[0];
            let viewport = vulkano::pipeline::graphics::viewport::Viewport {
                offset: [0.0, 0.0],
                extent: [size[0] as f32, size[1] as f32],
                depth_range: 0.0..=1.0,
            };
            let scissor = vulkano::pipeline::graphics::viewport::Scissor {
                offset: [0, 0],
                extent: [size[0], size[1]],
            };

            let desc = self
                .bloom_pass
                .threshold_set()
                .ok_or("bloom threshold set not prepared")?
                .clone();

            builder
                .begin_render_pass(
                    RenderPassBeginInfo {
                        clear_values: vec![None],
                        ..RenderPassBeginInfo::framebuffer(mip_fbs[0].clone())
                    },
                    SubpassBeginInfo {
                        contents: SubpassContents::Inline,
                        ..Default::default()
                    },
                )?
                .bind_pipeline_graphics(self.bloom_pass.threshold_pipeline())?
                .set_viewport(0, smallvec![viewport])?
                .set_scissor(0, smallvec![scissor])?
                .bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    self.bloom_pass.threshold_layout().clone(),
                    0,
                    desc,
                )?
                .push_constants(
                    self.bloom_pass.threshold_layout().clone(),
                    0,
                    BloomThresholdPush {
                        threshold: settings.bloom_threshold,
                        _pad0: 0.0,
                        _pad1: 0.0,
                        _pad2: 0.0,
                    },
                )?;
            unsafe {
                builder.draw(3, 1, 0, 0)?;
            }
            builder.end_render_pass(SubpassEndInfo::default())?;
        }

        // Downsample: mip[i-1] → mip[i]
        for i in 1..mip_count {
            let size = mip_sizes[i];
            let src_size = mip_sizes[i - 1];
            let viewport = vulkano::pipeline::graphics::viewport::Viewport {
                offset: [0.0, 0.0],
                extent: [size[0] as f32, size[1] as f32],
                depth_range: 0.0..=1.0,
            };
            let scissor = vulkano::pipeline::graphics::viewport::Scissor {
                offset: [0, 0],
                extent: [size[0], size[1]],
            };

            let desc = self
                .bloom_pass
                .downsample_set(i - 1)
                .ok_or("bloom downsample set not prepared")?
                .clone();

            builder
                .begin_render_pass(
                    RenderPassBeginInfo {
                        clear_values: vec![None],
                        ..RenderPassBeginInfo::framebuffer(mip_fbs[i].clone())
                    },
                    SubpassBeginInfo {
                        contents: SubpassContents::Inline,
                        ..Default::default()
                    },
                )?
                .bind_pipeline_graphics(self.bloom_pass.downsample_pipeline())?
                .set_viewport(0, smallvec![viewport])?
                .set_scissor(0, smallvec![scissor])?
                .bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    self.bloom_pass.downsample_layout().clone(),
                    0,
                    desc,
                )?
                .push_constants(
                    self.bloom_pass.downsample_layout().clone(),
                    0,
                    BloomSamplePush {
                        texel_size: [1.0 / src_size[0] as f32, 1.0 / src_size[1] as f32],
                        is_first_pass: if i == 1 { 1.0 } else { 0.0 },
                        _pad: 0.0,
                    },
                )?;
            unsafe {
                builder.draw(3, 1, 0, 0)?;
            }
            builder.end_render_pass(SubpassEndInfo::default())?;
        }

        // Upsample: mip[i] → mip[i-1] (additive)
        for i in (0..mip_count - 1).rev() {
            let size = mip_sizes[i];
            let src_size = mip_sizes[i + 1];
            let viewport = vulkano::pipeline::graphics::viewport::Viewport {
                offset: [0.0, 0.0],
                extent: [size[0] as f32, size[1] as f32],
                depth_range: 0.0..=1.0,
            };
            let scissor = vulkano::pipeline::graphics::viewport::Scissor {
                offset: [0, 0],
                extent: [size[0], size[1]],
            };

            let desc = self
                .bloom_pass
                .upsample_set(i)
                .ok_or("bloom upsample set not prepared")?
                .clone();

            builder
                .begin_render_pass(
                    RenderPassBeginInfo {
                        clear_values: vec![None],
                        ..RenderPassBeginInfo::framebuffer(additive_fbs[i].clone())
                    },
                    SubpassBeginInfo {
                        contents: SubpassContents::Inline,
                        ..Default::default()
                    },
                )?
                .bind_pipeline_graphics(self.bloom_pass.upsample_pipeline())?
                .set_viewport(0, smallvec![viewport])?
                .set_scissor(0, smallvec![scissor])?
                .bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    self.bloom_pass.upsample_layout().clone(),
                    0,
                    desc,
                )?
                .push_constants(
                    self.bloom_pass.upsample_layout().clone(),
                    0,
                    BloomSamplePush {
                        texel_size: [1.0 / src_size[0] as f32, 1.0 / src_size[1] as f32],
                        is_first_pass: 0.0,
                        _pad: 0.0,
                    },
                )?;
            unsafe {
                builder.draw(3, 1, 0, 0)?;
            }
            builder.end_render_pass(SubpassEndInfo::default())?;
        }

        Ok(())
    }
}

/// The scene's light for one frame, and the push constants of `lighting.frag`.
/// The light falls along the direction, which need not have unit length.
#[repr(C)]
#[derive(Clone, Copy, Debug, vulkano::buffer::BufferContents)]
pub struct SceneLight {
    pub directional_light_dir: [f32; 3],
    /// `DirectionalLight::shadow_normal_offset`.
    pub shadow_normal_offset: f32,
    pub directional_light_color: [f32; 3],
    pub directional_light_intensity: f32,
    /// The light from everywhere else, for what faces up and what faces down, in a scene
    /// without a sky.
    pub ambient_above: [f32; 3],
    pub shadow_enabled: f32,
    pub ambient_below: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ExposureMode {
    Auto,
    Manual(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ToneMapMode {
    Reinhard,
    AcesFilmic,
}

/// What [`PostProcessingSettings::render_scale_percent`] may be.
pub const RENDER_SCALE_PERCENT: std::ops::RangeInclusive<u32> = 50..=100;

/// Post-processing knobs consumed by the deferred renderer each frame.
///
/// Reaches the render thread as `FramePacket::post_processing`. The packet
/// builders use `Default`, and a quality preset replaces it
/// (`rendering::quality`). A future settings page (Editor Preferences /
/// Project Settings) plugs in the same way, before the packet is sent.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostProcessingSettings {
    /// Each frame joins the mean of the last ones ([`Resolve`](super::resolve_pass::Resolve)).
    pub anti_aliasing: bool,
    /// The scene is drawn at so many percent of the picture's size each way, and the resolve
    /// makes the rest of the pixels. Without anti-aliasing it is 100.
    pub render_scale_percent: u32,
    /// Light comes around corners and into rooms only as far as it gets there, for a frame that
    /// has probes. Without it the sky's light is the same everywhere.
    pub indirect_light: bool,
    pub bloom_enabled: bool,
    pub bloom_intensity: f32,
    pub bloom_threshold: f32,
    /// How many mips of the bloom chain to walk (clamped to the allocated
    /// chain depth, currently 6). Fewer mips = tighter, cheaper bloom.
    pub bloom_mip_count: u32,
    pub ssao_enabled: bool,
    /// Where occluders are looked for around a point, in metres. Something further
    /// from it along the view counts less.
    pub ssao_radius: f32,
    /// How far something must rise out of a surface to occlude it, in metres.
    pub ssao_bias: f32,
    pub exposure_mode: ExposureMode,
    pub vignette_intensity: f32,
    pub tone_map_mode: ToneMapMode,
}

impl Default for PostProcessingSettings {
    fn default() -> Self {
        Self {
            anti_aliasing: true,
            render_scale_percent: 100,
            indirect_light: true,
            bloom_enabled: true,
            bloom_intensity: 0.04,
            bloom_threshold: 1.0,
            bloom_mip_count: 6,
            // Disabled by default: current blur/noise produces visible
            // tile-aligned banding. Re-enable once blur kernel is widened.
            ssao_enabled: false,
            ssao_radius: 0.5,
            ssao_bias: 0.025,
            // Manual default avoids the "darker when close" snap from the
            // instant auto-exposure path. Scene brightness should be driven by
            // light intensity; users can opt into Auto for adaptive behavior.
            exposure_mode: ExposureMode::Manual(1.0),
            vignette_intensity: 0.0,
            tone_map_mode: ToneMapMode::Reinhard,
        }
    }
}

#[cfg(test)]
mod tests {
    // Children, so that they reach the renderer's passes and `Stage` as this module does.
    mod far_away;
    mod ground;
    mod hearth_light;
    mod light;
    mod local_lights;
    mod overlays;
    mod paint;
    mod particles;
    mod points;
    mod resolve;
    mod shadow;
    mod sky;
    mod sky_light;
    mod supersample;
    mod textures;

    use super::super::supersample::SAMPLES;
    use super::*;
    use crate::engine::camera::Camera3D;
    use crate::engine::math::Aabb;
    use crate::engine::rendering::common::readback::read_back;
    use crate::engine::rendering::common::GpuContext;
    use crate::engine::rendering::frame_packet::PlanktonEmitterFrameData;
    use crate::engine::rendering::rendering_3d::gpu_cull::{
        CullCheck, DrawInstance, DrawnInstance, SeenByView,
    };
    use crate::engine::rendering::rendering_3d::material::{solid_texture, Material};
    use crate::engine::rendering::rendering_3d::{
        create_cube, DrawList, GpuMesh, MaterialStore, Owner, SkinningBackend, Vertex3D,
        PALETTE_RING_SLOTS,
    };

    #[test]
    fn the_shaders_see_what_the_cpu_writes() {
        use super::super::{
            geometry_pass::{gbuffer_fs, gbuffer_vs},
            lighting_pass::lighting_fs::LightData,
            ssao_pass::ssao_fs::SsaoParams,
        };
        use crate::engine::rendering::rendering_3d::material::MaterialParams;
        use std::mem::offset_of;
        // An array's elements are a multiple of 16 bytes apart (std430, with a
        // vec4 in them); vulkano leaves that out of the struct's size.
        macro_rules! same_offsets {
            ($rust:ty, $shader:ty, $align:literal: $($field:ident)*) => {
                $(assert_eq!(offset_of!($rust, $field), offset_of!($shader, $field));)*
                assert_eq!(size_of::<$rust>(), size_of::<$shader>().next_multiple_of($align));
            };
        }
        same_offsets!(SceneLight, LightData, 4: directional_light_dir shadow_normal_offset
            directional_light_color directional_light_intensity
            ambient_above shadow_enabled ambient_below);
        same_offsets!(SsaoPushConstants, SsaoParams, 4: screen_size radius bias);
        same_offsets!(MaterialParams, gbuffer_fs::Material, 16: base_color_factor
            emissive_factor metallic_factor roughness_factor
            albedo normal metallic_roughness ao);
        same_offsets!(InstanceData, gbuffer_vs::InstanceData, 16: model palette_base material
            mesh rank last shadows paint);
    }

    /// A renderer with what it needs to draw a scene to a picture.
    struct Stage {
        gpu: Arc<GpuContext>,
        renderer: DeferredRenderer,
        materials: MaterialStore,
        target: Arc<Image>,
        skinning: SkinningBackend,
        list: DrawList,
        props: Option<FrameProps>,
        paint: Option<FramePaint>,
        /// `InstanceData::paint` of those that are painted ground.
        painted: Vec<(hecs::Entity, [u32; 2])>,
        settings: PostProcessingSettings,
        shadows: ShadowSettings,
        debug_view: DebugView,
        /// Of the things, by their place.
        outline: Outline,
        light: SceneLight,
        sky: Option<DrawnSky>,
        probes: Option<Vec<Arc<Packed>>>,
        local_lights: Vec<LocalLight>,
        every_light: bool,
        emitters: Vec<PlanktonEmitterFrameData>,
        grid: bool,
        lines: DebugDrawData,
        shot: Shot,
        jitter: Vec2,
        /// Draws a frame in samples, each with this jitter, as the render thread does.
        supersample: Option<fn(u32) -> Vec2>,
        /// What everything is made of.
        material: u32,
        /// Those with a switch off (`MeshRenderer`).
        not_casting: Vec<hecs::Entity>,
        not_receiving: Vec<hecs::Entity>,
        frame: u64,
        /// Of the last frame, in the rings.
        slot: usize,
        /// The last frame, and what it was made of.
        last: Option<(RecordedFrame, Vec<DrawnMesh>, Vec<InstanceData>)>,
    }

    /// One mesh in the scene. An empty palette is a mesh that is not skinned.
    #[derive(Clone, Copy)]
    struct Thing<'a> {
        entity: hecs::Entity,
        mesh: &'a GpuMesh,
        model: Mat4,
        palette: &'a [Mat4],
    }

    const SIZE: [u32; 2] = [320, 180];

    impl Stage {
        fn new() -> Option<Self> {
            let gpu = GpuContext::for_tests()?;
            let renderer = DeferredRenderer::new(
                gpu.device.clone(),
                gpu.queue.clone(),
                gpu.memory_allocator.clone(),
                gpu.command_buffer_allocator.clone(),
                gpu.descriptor_set_allocator.clone(),
                SIZE[0],
                SIZE[1],
            )
            .expect("renderer");
            let materials =
                MaterialStore::new(gpu.clone(), renderer.material_layout()).expect("materials");
            Some(Self {
                target: Self::target(&gpu, SIZE),
                skinning: SkinningBackend::new(gpu.memory_allocator.clone()).expect("rings"),
                list: DrawList::default(),
                props: None,
                paint: None,
                painted: Vec::new(),
                // Without a jitter, for values pixel by pixel.
                settings: PostProcessingSettings {
                    anti_aliasing: false,
                    ..Default::default()
                },
                shadows: ShadowSettings::default(),
                debug_view: DebugView::None,
                outline: Outline::default(),
                light: SceneLight {
                    directional_light_dir: [0.0, 0.0, -1.0],
                    shadow_normal_offset: 0.0,
                    directional_light_color: [1.0; 3],
                    directional_light_intensity: 1.0,
                    ambient_above: [0.0; 3],
                    shadow_enabled: 0.0,
                    ambient_below: [0.0; 3],
                },
                sky: None,
                probes: None,
                local_lights: Vec::new(),
                every_light: false,
                emitters: Vec::new(),
                grid: false,
                lines: DebugDrawData::empty(),
                shot: Shot::default(),
                jitter: Vec2::ZERO,
                supersample: None,
                material: 0,
                not_casting: Vec::new(),
                not_receiving: Vec::new(),
                frame: 0,
                slot: 0,
                last: None,
                gpu,
                renderer,
                materials,
            })
        }

        fn target(gpu: &GpuContext, size: [u32; 2]) -> Arc<Image> {
            Image::new(
                gpu.memory_allocator.clone(),
                ImageCreateInfo {
                    format: Format::B8G8R8A8_SRGB,
                    extent: [size[0], size[1], 1],
                    usage: ImageUsage::COLOR_ATTACHMENT
                        | ImageUsage::SAMPLED
                        | ImageUsage::TRANSFER_SRC,
                    ..Default::default()
                },
                AllocationCreateInfo::default(),
            )
            .expect("target")
        }

        fn mesh(&self, vertices: &[Vertex3D], indices: &[u32]) -> GpuMesh {
            let bounds = Aabb::from_points(vertices.iter().map(|v| v.position.into()));
            let radius = bounds.max.distance(bounds.min) / 2.0;
            let center = (bounds.max + bounds.min) / 2.0;
            GpuMesh::new(
                &self.gpu.geometry,
                vertices,
                indices,
                center,
                radius,
                bounds.min,
                bounds.max,
            )
            .expect("a mesh")
        }

        /// Cubes of 1 m in one mesh, each at a place and moved by a joint.
        fn cubes(&self, cubes: &[(Vec3, u32)]) -> GpuMesh {
            let (mut vertices, mut indices) = (Vec::new(), Vec::new());
            for &(at, joint) in cubes {
                let (cube, cube_indices) = create_cube();
                indices.extend(cube_indices.iter().map(|i| i + vertices.len() as u32));
                vertices.extend(cube.into_iter().map(|v| Vertex3D {
                    position: (Vec3::from(v.position) + at).into(),
                    joint_indices: [joint, 0, 0, 0],
                    joint_weights: [1.0, 0.0, 0.0, 0.0],
                    ..v
                }));
            }
            self.mesh(&vertices, &indices)
        }

        /// Draws a frame and waits for it.
        fn draw(&mut self, camera: &CameraView, things: &[Thing]) {
            self.record(camera, things);
            let (recorded, ..) = self.last.as_ref().expect("a frame");
            Self::submit(&self.gpu, recorded);
            self.renderer.frame_submitted();
        }

        fn submit(gpu: &GpuContext, recorded: &RecordedFrame) {
            use vulkano::sync::GpuFuture;
            vulkano::sync::now(gpu.device.clone())
                .then_execute(gpu.queue.clone(), recorded.commands.clone())
                .expect("submitted")
                .then_signal_fence_and_flush()
                .expect("flushed")
                .wait(None)
                .expect("drawn");
        }

        /// Whoever submits it waits for it, before the next one.
        fn record(&mut self, camera: &CameraView, things: &[Thing]) {
            self.gpu.upload().expect("uploaded");
            self.skinning.begin_frame(self.frame).expect("a region");
            for (index, thing) in things.iter().enumerate() {
                let palette_base = self
                    .skinning
                    .write_palette(index as u64, self.frame, thing.palette)
                    .expect("a palette");
                // The same mesh has the same index, whatever comes before it.
                let mesh_index = things
                    .iter()
                    .position(|t| std::ptr::eq(t.mesh, thing.mesh))
                    .expect("itself at least");
                let owner = Owner {
                    entity: thing.entity,
                    palette_len: thing.palette.len(),
                };
                let mut painted = self.painted.iter();
                let painted = painted.find(|(entity, _)| *entity == thing.entity);
                self.list.add(
                    Some(owner),
                    mesh_index,
                    thing.mesh,
                    DrawInstance {
                        palette_base,
                        material: self.material,
                        casts_shadows: !self.not_casting.contains(&thing.entity),
                        receives_shadows: !self.not_receiving.contains(&thing.entity),
                        paint: painted.map_or(NO_PAINT, |(_, paint)| *paint),
                        ..DrawInstance::new(thing.model)
                    },
                );
            }
            let drawn = self.list.finish();
            self.skinning
                .write_instances(drawn.instances())
                .expect("written");
            let palette = self.skinning.end_frame();
            self.slot = palette.slot;
            self.renderer
                .begin_frame(self.frame, self.shot, Some(&palette));
            let mut render = |jitter, sample| {
                let recorded = self.renderer.render(
                    &drawn.meshes,
                    self.props.as_ref(),
                    self.paint.as_ref(),
                    self.materials.table(),
                    &self.light,
                    self.sky.as_ref(),
                    self.probes.as_deref(),
                    &self.local_lights,
                    self.every_light,
                    RenderTarget::Texture {
                        image: self.target.clone(),
                    },
                    false,
                    self.grid,
                    camera,
                    &self.lines,
                    &self.settings,
                    &self.shadows,
                    self.debug_view,
                    &self.outline,
                    &self.emitters,
                    Some(&palette),
                    Drawing { jitter, sample },
                    None,
                );
                recorded.expect("recorded")
            };
            let recorded = match self.supersample {
                None => render(self.jitter, None),
                Some(of) => {
                    let mut render = |sample| render(of(sample), Some(sample));
                    for sample in 0..SAMPLES - 1 {
                        Self::submit(&self.gpu, &render(sample));
                    }
                    render(SAMPLES - 1)
                }
            };
            let fence_slot = (self.frame % PALETTE_RING_SLOTS as u64) as usize;
            self.skinning.sync().mark_done(fence_slot, self.frame);
            self.frame += 1;
            self.last = Some((recorded, drawn.meshes.clone(), drawn.instances().to_vec()));
        }

        /// What each view of the last frame saw, by the GPU and the CPU alike.
        fn seen(&self) -> Vec<SeenByView> {
            let (frame, meshes, instances) = self.last.as_ref().expect("a frame");
            let check = CullCheck {
                instances: instances.clone(),
                hashes: vec![0; instances.len()],
            };
            let seen = frame.draws.check(&self.gpu, meshes, &frame.views, &check);
            seen.expect("the GPU culls as the CPU does")
        }

        fn depth(&self) -> Vec<f32> {
            let depth = read_back(&self.gpu, self.renderer.gbuffer.depth.image());
            bytemuck::pod_collect_to_vec(&depth.expect("depth"))
        }

        fn velocity(&self) -> Vec<Vec2> {
            let velocity = read_back(&self.gpu, self.renderer.gbuffer.velocity.image());
            let velocity: Vec<[u16; 2]> = bytemuck::pod_collect_to_vec(&velocity.expect("read"));
            velocity
                .into_iter()
                .map(|[x, y]| Vec2::new(half(x), half(y)))
                .collect()
        }

        /// The light before exposure and tone mapping.
        fn hdr(&self) -> Vec<Vec3> {
            let hdr = read_back(&self.gpu, self.renderer.picture.image());
            let hdr: Vec<[u16; 4]> = bytemuck::pod_collect_to_vec(&hdr.expect("read"));
            hdr.into_iter()
                .map(|[r, g, b, _]| Vec3::new(half(r), half(g), half(b)))
                .collect()
        }

        fn picture(&self) -> Vec<[u8; 4]> {
            let picture = read_back(&self.gpu, &self.target).expect("the picture");
            bytemuck::pod_collect_to_vec(&picture)
        }
    }

    /// The number that a half float is.
    fn half(bits: u16) -> f32 {
        let (exponent, mantissa) = (i32::from(bits >> 10 & 31), f32::from(bits & 1023));
        let size = match exponent {
            0 => mantissa * 2f32.powi(-24),
            31 if mantissa == 0.0 => f32::INFINITY,
            31 => f32::NAN,
            _ => (1024.0 + mantissa) * 2f32.powi(exponent - 25),
        };
        if bits >> 15 == 1 {
            -size
        } else {
            size
        }
    }

    /// Far from the origin, where a world position has no digits to spare.
    const PLACE: Vec3 = Vec3::new(2000.0, 3000.0, 50.0);

    /// Looks at [`PLACE`] from 10 m away; a metre there is about 22 pixels.
    fn front() -> Camera3D {
        let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
        camera.look_at(PLACE - Vec3::X * 10.0, PLACE);
        camera
    }

    fn some_entities<const N: usize>() -> [hecs::Entity; N] {
        let mut world = hecs::World::new();
        std::array::from_fn(|_| world.spawn(()))
    }

    /// Where the CPU puts a point of a mesh on screen, in pixels.
    fn on_screen(camera: &Camera3D, model: Mat4, point: Vec3) -> Vec2 {
        let relative = model.transform_vector3(point) + (model.w_axis.truncate() - camera.position);
        let ndc = camera.view().clip_from_relative().project_point3(relative);
        (ndc.truncate() + 1.0) / 2.0 * Vec2::new(SIZE[0] as f32, SIZE[1] as f32)
    }

    #[test]
    fn a_pixel_has_the_velocity_of_the_point_it_shows() {
        let Some(mut stage) = Stage::new() else {
            return;
        };
        let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
        // A body, and an arm beside it.
        let figure = stage.cubes(&[(Vec3::ZERO, 0), (Vec3::Y * 1.5, 1)]);
        let at = Mat4::from_translation(PLACE);
        let turned = at * Mat4::from_translation(Vec3::new(-1.0, 1.5, -0.7));
        let turned = turned * Mat4::from_rotation_z(-0.3) * Mat4::from_scale(Vec3::splat(1.3));
        let rest = [Mat4::IDENTITY; 2];
        let arm_up = [Mat4::IDENTITY, Mat4::from_translation(Vec3::Z * 0.8)];
        let mut beside = front();
        let from = beside.position + Vec3::new(-1.0, 0.6, 0.5);
        beside.look_at(from, PLACE + Vec3::Y * 1.2);

        // The mesh, where it is and how its joints are in both frames, the
        // cameras, and the middle of a face that is seen, with its joint.
        type Case<'a> = (
            &'a str,
            &'a GpuMesh,
            [(Mat4, &'a [Mat4]); 2],
            [Camera3D; 2],
            Vec3,
            usize,
            bool,
        );
        let body = Vec3::X * -0.5;
        let arm = Vec3::new(-0.5, 1.5, 0.0);
        let cases: [Case; 4] = [
            (
                "a moving box",
                &cube,
                [(at, &[]), (turned, &[])],
                [front(), front()],
                body,
                0,
                true,
            ),
            (
                "a raised arm",
                &figure,
                [(at, &rest), (at, &arm_up)],
                [front(), front()],
                arm,
                1,
                true,
            ),
            (
                "the body it is on",
                &figure,
                [(at, &rest), (at, &arm_up)],
                [front(), front()],
                body,
                0,
                false,
            ),
            (
                "a moving camera",
                &cube,
                [(at, &[]), (at, &[])],
                [front(), beside],
                body,
                0,
                true,
            ),
        ];
        let [entity, other] = some_entities();
        for (what, mesh, places, cameras, middle, joint, moves) in cases {
            for (camera, (model, palette)) in cameras.iter().zip(places) {
                let thing = Thing {
                    entity,
                    mesh,
                    model,
                    palette,
                };
                let beside = Thing {
                    entity: other,
                    model: Mat4::from_translation(PLACE - Vec3::Y * 4.0),
                    ..thing
                };
                // They change places, so that neither has its last index.
                match stage.frame % 2 {
                    0 => stage.draw(&camera.view(), &[beside, thing]),
                    _ => stage.draw(&camera.view(), &[thing, beside]),
                }
            }
            let velocity = stage.velocity();
            for corner in [
                Vec3::ZERO,
                Vec3::new(0.0, 0.3, 0.3),
                Vec3::new(0.0, -0.3, 0.2),
            ] {
                let [last, now] = [0, 1].map(|frame: usize| {
                    let (model, palette) = places[frame];
                    let bone = palette.get(joint).copied().unwrap_or(Mat4::IDENTITY);
                    on_screen(
                        &cameras[frame],
                        model,
                        bone.transform_point3(middle + corner),
                    )
                });
                let moved = now - last;
                assert_eq!(moved.length() > 8.0, moves, "{what}: {moved}");
                let pixel = now.as_uvec2();
                let there = velocity[(pixel.y * SIZE[0] + pixel.x) as usize];
                assert!(
                    (there - moved).length() < 0.5,
                    "{what}: {there}, not {moved}"
                );
            }
            // The next case is another scene.
            stage.shot.cut += 1;
        }
    }

    /// The most pixels that anything moved, right or down. A NaN or an infinity in the
    /// target is 65536 and more here, as `Stage::velocity` decodes it.
    fn longest(velocity: &[Vec2]) -> f32 {
        let along = velocity.iter().map(|v| v.abs().max_element());
        along.fold(0.0, f32::max)
    }

    #[test]
    fn a_point_behind_or_at_the_last_camera_has_a_velocity_that_can_be_used() {
        let Some(mut stage) = Stage::new() else {
            return;
        };
        let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
        let [entity] = some_entities();
        let thing = Thing {
            entity,
            mesh: &cube,
            model: Mat4::from_translation(PLACE),
            palette: &[],
        };
        let mut velocity_after = |last: Camera3D| {
            stage.shot.cut += 1;
            stage.draw(&last.view(), &[thing]);
            stage.draw(&front().view(), &[thing]);
            assert_eq!(stage.renderer.render_counters().has_last_frame, 1);
            assert!(stage.depth().iter().any(|depth| *depth != 0.0), "drawn");
            stage.velocity()
        };

        let mut away = front();
        away.direction = -Vec3::X;
        assert_eq!(longest(&velocity_after(away)), 0.0);

        // The front of the cube was half a millimetre before the camera and 5 m
        // to its side: millions of pixels, more than a half float holds.
        let mut close = front();
        close.position = PLACE + Vec3::new(-0.5005, 5.0, 0.0);
        close.direction = Vec3::X;
        let velocity = velocity_after(close);
        assert_eq!(longest(&velocity), 65504.0);
    }

    /// Each time something moves, so a velocity would show.
    #[test]
    fn what_has_no_last_frame_has_no_velocity() {
        let Some(mut stage) = Stage::new() else {
            return;
        };
        let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
        let [entity, other, late] = some_entities();
        let camera = front().view();
        let mut offset = 0.0;
        let mut moves = move |stage: &mut Stage, camera: &CameraView, entities: &[hecs::Entity]| {
            offset += 0.5;
            let thing = |(row, &entity): (usize, &hecs::Entity)| Thing {
                entity,
                mesh: &cube,
                model: Mat4::from_translation(PLACE + Vec3::new(0.0, offset, row as f32 * 1.5)),
                palette: &[],
            };
            let things: Vec<_> = entities.iter().enumerate().map(thing).collect();
            stage.draw(camera, &things);
            assert!(stage.depth().iter().any(|depth| *depth != 0.0), "drawn");
            // By pixel: which moved, and that the frame says so.
            let velocity = stage.velocity();
            let has_last = stage.renderer.render_counters().has_last_frame;
            assert!(
                has_last == 1 || longest(&velocity) == 0.0,
                "{}",
                longest(&velocity)
            );
            // Of the rows of the picture, the ones in which something moves.
            let rows = velocity.chunks(SIZE[0] as usize);
            let moving = rows.map(|row| row.iter().any(|v| *v != Vec2::ZERO));
            (has_last, moving.collect::<Vec<bool>>())
        };
        let still = |(has_last, rows): &(u32, Vec<bool>)| *has_last == 0 && !rows.contains(&true);
        let both = [entity, other];

        assert!(still(&moves(&mut stage, &camera, &both)), "the first frame");
        let (has_last, usual) = moves(&mut stage, &camera, &both);
        assert!(has_last == 1 && usual.contains(&true), "then they move");

        stage.shot.camera = Some(other);
        assert!(still(&moves(&mut stage, &camera, &both)), "another camera");
        assert!(!still(&moves(&mut stage, &camera, &both)));
        stage.shot.cut += 1;
        assert!(still(&moves(&mut stage, &camera, &both)), "another cut");
        assert!(!still(&moves(&mut stage, &camera, &both)));

        stage.renderer.resize(SIZE[0], 200).expect("resized");
        stage.renderer.resize(SIZE[0], SIZE[1]).expect("resized");
        assert!(still(&moves(&mut stage, &camera, &both)), "another size");
        assert!(!still(&moves(&mut stage, &camera, &both)));
        stage.record(&camera, &[]);
        assert!(still(&moves(&mut stage, &camera, &both)), "a lost frame");
        assert!(!still(&moves(&mut stage, &camera, &both)));
        // One that the renderer was not told about.
        let fence_slot = (stage.frame % PALETTE_RING_SLOTS as u64) as usize;
        stage.skinning.sync().mark_done(fence_slot, stage.frame);
        stage.frame += 1;
        assert!(still(&moves(&mut stage, &camera, &both)), "a gap");
        assert!(!still(&moves(&mut stage, &camera, &both)));

        // A new one in the upper row; the lower one goes on.
        let (has_last, rows) = moves(&mut stage, &camera, &[entity, late]);
        assert_eq!(has_last, 1);
        let first = rows.iter().position(|moving| *moving);
        let (upper, lower) = usual.split_at(first.expect("the lower one moves"));
        assert!(upper.contains(&true) && lower.contains(&true));
    }

    #[test]
    fn a_jitter_of_one_pixel_moves_the_picture_by_one_pixel() {
        let Some(mut stage) = Stage::new() else {
            return;
        };
        stage.settings = PostProcessingSettings {
            bloom_enabled: false,
            ..stage.settings
        };
        stage.light.directional_light_dir = Vec3::new(0.6, -0.4, -1.0).normalize().into();
        stage.light.shadow_normal_offset = 4.0;
        stage.light.shadow_enabled = 1.0;
        stage.light.ambient_above = [0.2; 3];
        stage.light.ambient_below = [0.2; 3];
        let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
        let [ground, low, high] = some_entities();
        let thing = |entity, at: Vec3, size: Vec3| Thing {
            entity,
            mesh: &cube,
            model: Mat4::from_translation(PLACE + at)
                * Mat4::from_rotation_z(-0.5)
                * Mat4::from_scale(size),
            palette: &[],
        };
        let things = [
            thing(ground, Vec3::Z * -2.0, Vec3::new(12.0, 12.0, 0.5)),
            thing(low, Vec3::new(0.0, -1.0, -1.0), Vec3::ONE),
            thing(high, Vec3::new(-1.0, 1.0, 0.5), Vec3::new(0.7, 0.7, 2.0)),
        ];
        let mut camera = front();
        camera.look_at(PLACE + Vec3::new(-10.0, 1.0, 3.0), PLACE);
        let camera = camera.view();
        stage.draw(&camera, &things);
        let plain = stage.picture();
        assert!(plain.iter().any(|p| *p != plain[0]), "there is a picture");

        let [width, height] = SIZE.map(|n| n as usize);
        for (x, y) in [(1, 0), (0, 1)] {
            stage.jitter = Vec2::new(x as f32, y as f32);
            stage.draw(&camera, &things);
            assert_eq!(stage.renderer.render_counters().has_last_frame, 1);
            assert_eq!(longest(&stage.velocity()), 0.0);
            let picture = stage.picture();
            // All but the border.
            let shown = (y..height).flat_map(|row| (x..width).map(move |column| (row, column)));
            let off = |(row, column): &(usize, usize)| {
                let now = picture[row * width + column];
                let before = plain[(row - y) * width + column - x];
                now.iter().zip(before).any(|(a, b)| a.abs_diff(b) > 2)
            };
            let off = shown.filter(off).count();
            assert!(
                off * 2000 <= width * height,
                "{x}, {y}: {off} pixels differ"
            );
            assert_ne!(picture, plain);
        }
    }

    /// What M14.2 promises: positions rebuilt from the depth target, with the
    /// formula and the matrix that `lighting.frag` and `ssao.frag` use, are
    /// within 1 cm of the surface at about 500 m. A GPU may round a triangle's
    /// corners to a grid inside the pixel before it works out depth, and a pixel
    /// covers 2.3 m here: 4.5 mm on an RTX 5080, so hardware gets the 1 cm.
    /// A software rasterizer (device type `Cpu`; lavapipe on CI shows 0.12 mm)
    /// is held to 1 mm, so that a loss of precision shows on CI before it
    /// reaches the limit.
    #[test]
    fn a_position_rebuilt_from_depth_is_on_its_surface() {
        use glam::Vec4Swizzles;
        use vulkano::device::physical::PhysicalDeviceType;

        let Some(mut stage) = Stage::new() else {
            return;
        };
        let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
        camera.position = Vec3::new(-7.0, 3.0, 2.0);
        camera.direction = Vec3::new(1.0, 0.3, -0.1).normalize();
        let camera = camera.view();
        let ahead = camera.position + Vec3::new(1.0, 0.3, -0.1).normalize() * 500.0;
        let properties = stage.gpu.device.physical_device().properties();
        let software = properties.device_type == PhysicalDeviceType::Cpu;
        let bound = if software { 0.001 } else { 0.01 };
        // Printed only, so a failure on an unknown device is readable.
        let grid_bits = properties.sub_pixel_precision_bits;

        const RIGID: [f32; 4] = [1.0, 0.0, 0.0, 0.0];
        // As a mesh file may have them; the sum is divided out.
        const NOT_ONE: [f32; 4] = [0.5, 0.25, 0.0, 0.0];
        for (normal, joint_weights) in [
            (Vec3::NEG_X, RIGID),
            (Vec3::new(-0.7, 0.6, 0.2).normalize(), RIGID),
            (Vec3::new(-0.1, 0.0, 1.0).normalize(), RIGID),
            (Vec3::NEG_X, NOT_ONE),
        ] {
            let (u, v) = normal.any_orthonormal_pair();
            let corner = |a: f32, b: f32| Vertex3D {
                position: (ahead + (u * a + v * b) * 300.0).into(),
                normal: normal.into(),
                tangent: u.extend(1.0).into(),
                joint_weights,
                ..Default::default()
            };
            let vertices = [
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(1.0, 1.0),
                corner(-1.0, 1.0),
            ];
            let mesh = stage.mesh(&vertices, &[0, 2, 1, 0, 3, 2]);
            let [entity] = some_entities();
            let thing = Thing {
                entity,
                mesh: &mesh,
                model: Mat4::IDENTITY,
                palette: &[],
            };
            stage.draw(&camera, &[thing]);
            let depth = stage.depth();

            let size = Vec2::new(SIZE[0] as f32, SIZE[1] as f32);
            let uniforms = FrameUniforms::new(&camera, Vec2::ZERO, None, None, size, size);
            let relative_from_clip = Mat4::from_cols_array_2d(&uniforms.relative_from_clip);
            let surface = ahead - camera.position;
            let (mut seen, mut worst) = (0, 0.0f32);
            for (i, &depth) in depth.iter().enumerate().filter(|(_, d)| **d != 0.0) {
                let pixel = Vec2::new((i as u32 % SIZE[0]) as f32, (i as u32 / SIZE[0]) as f32);
                let uv = (pixel + 0.5) / Vec2::new(SIZE[0] as f32, SIZE[1] as f32);
                let p = relative_from_clip * (uv * 2.0 - 1.0).extend(depth).extend(1.0);
                let relative = p.xyz() / p.w;
                if (400.0..=600.0).contains(&relative.length()) {
                    seen += 1;
                    worst = worst.max((relative - surface).dot(normal).abs());
                }
            }
            assert!(seen > 1000, "{normal}: only {seen} pixels");
            eprintln!("{normal}: {seen} pixels, at most {worst} m off, {grid_bits} bits of grid");
            assert!(worst < bound, "{normal}: {worst} m off, {bound} m allowed");
        }
    }

    /// Each view shows the value of a small scene, as the byte it is: a floor
    /// with a box on it, seen from above at an angle. The box moves.
    #[test]
    fn a_debug_view_shows_the_values_of_the_scene() {
        let Some(mut stage) = Stage::new() else {
            return;
        };
        let texture =
            |texel| solid_texture(&stage.gpu, texel, Format::R8G8B8A8_UNORM).expect("a texture");
        let material = Material {
            albedo: texture([255; 4]),
            metallic_roughness: texture([255; 4]),
            ao: texture([51; 4]),
            base_color_factor: [0.5, 0.25, 1.0, 1.0],
            metallic_factor: 0.25,
            roughness_factor: 0.75,
            ..stage.materials.fallback().clone()
        };
        stage.materials.insert("a", Some(material), Vec::new());
        stage.materials.update().expect("a table");
        stage.material = stage.materials.index("a").expect("in the table");
        let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
        let [floor, a_box] = some_entities();
        let mut eye = front();
        eye.look_at(PLACE + Vec3::new(-6.0, 0.0, 6.0), PLACE);
        let camera = eye.view();
        let box_at = |y: f32| Mat4::from_translation(PLACE + Vec3::new(0.0, y, 0.5));
        let things = |y: f32| {
            let thing = |entity, model| Thing {
                entity,
                mesh: &cube,
                model,
                palette: &[],
            };
            let wide = Mat4::from_translation(PLACE - Vec3::Z * 0.5)
                * Mat4::from_scale(Vec3::new(8.0, 8.0, 1.0));
            [thing(floor, wide), thing(a_box, box_at(y))]
        };
        stage.settings.exposure_mode = ExposureMode::Auto;
        stage.light.ambient_above = [1.0; 3];
        stage.light.ambient_below = [1.0; 3];
        let views = DebugView::ALL.map(|(view, _, _)| view);
        let pictures = views.map(|view| {
            stage.debug_view = view;
            stage.shot.cut += 1;
            stage.draw(&camera, &things(0.0));
            stage.draw(&camera, &things(0.2));
            stage.picture()
        });
        // The first frame after a view has all of the picture again.
        stage.debug_view = DebugView::None;
        stage.draw(&camera, &things(0.2));
        assert!(stage.picture() == pictures[DebugView::None as usize]);

        let shown = |view: DebugView, pixel: Vec2| {
            let at = pixel.as_uvec2();
            let [b, g, r, _] = pictures[view as usize][(at.y * SIZE[0] + at.x) as usize];
            [r, g, b]
        };
        let near = |what: &str, view, pixel, expected: [f32; 3]| {
            let shown = shown(view, pixel);
            let off = (0..3).map(|i| (f32::from(shown[i]) - expected[i]).abs());
            assert!(
                off.fold(0.0, f32::max) <= 1.5,
                "{what} in {view:?}: {shown:?}, not {expected:?}"
            );
        };

        let on_floor = PLACE + Vec3::new(-1.5, -2.0, 0.0);
        let on_top = PLACE + Vec3::new(0.2, 0.3, 1.0);
        let floor_pixel = on_screen(&eye, Mat4::IDENTITY, on_floor);
        let top_pixel = on_screen(&eye, Mat4::IDENTITY, on_top);
        let front_pixel = on_screen(&eye, box_at(0.2), Vec3::X * -0.5);
        let sky = Vec2::new(4.0, 4.0);

        // The same light from everywhere, and as a colour half of the scale.
        for pixel in [floor_pixel, top_pixel, front_pixel] {
            near("light", DebugView::Indirect, pixel, [187.5; 3]);
        }
        near(
            "the floor",
            DebugView::Normal,
            floor_pixel,
            [127.5, 127.5, 255.0],
        );
        near(
            "the box's front",
            DebugView::Normal,
            front_pixel,
            [0.0, 127.5, 127.5],
        );
        near("the sky", DebugView::Normal, sky, [0.0; 3]);
        near("the sky", DebugView::Material, sky, [0.0; 3]);
        // 0.5, 0.25 and 1 as sRGB.
        near(
            "the floor",
            DebugView::Albedo,
            floor_pixel,
            [187.5, 137.0, 255.0],
        );
        near(
            "the floor",
            DebugView::Material,
            floor_pixel,
            [63.75, 51.0, 191.25],
        );

        let forward = (PLACE - eye.position).normalize();
        for (what, point, pixel) in [
            ("the floor", on_floor, floor_pixel),
            ("the box's top", on_top, top_pixel),
        ] {
            let distance = (point - eye.position).dot(forward);
            let share = (distance / camera.near).ln() / (camera.far / camera.near).ln();
            near(what, DebugView::Depth, pixel, [share * 255.0; 3]);
        }
        near("the sky", DebugView::Depth, sky, [255.0; 3]);

        let middle = |y: f32| on_screen(&eye, box_at(y), Vec3::X * -0.5);
        let moved = (middle(0.2) - middle(0.0)) / 64.0 + 0.5;
        assert!(moved.x > 0.52, "the box moves to the right: {moved}");
        near(
            "the box's front",
            DebugView::Velocity,
            front_pixel,
            [moved.x * 255.0, moved.y * 255.0, 127.5],
        );
        near("the floor", DebugView::Velocity, floor_pixel, [127.5; 3]);

        // The settings have occlusion off: the view makes it all the same.
        assert!(!stage.settings.ssao_enabled);
        let corner = on_screen(&eye, box_at(0.2), Vec3::new(-0.55, 0.0, -0.5));
        let [corner, open] = [corner, floor_pixel].map(|at| shown(DebugView::Occlusion, at)[0]);
        assert!(corner < 220, "the corner is darker: {corner}");
        assert!(open > 250, "the open floor is not: {open}");
    }

    /// Two boxes, and a low wall in front of the lower half of the first.
    #[test]
    fn an_outline_is_around_an_object_and_pale_behind_another() {
        let Some(mut stage) = Stage::new() else {
            return;
        };
        let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
        let [wall, first, other] = some_entities();
        let eye = front();
        let camera = eye.view();
        let at = |offset| Mat4::from_translation(PLACE + offset);
        // Its bone puts the first one back in its place.
        let palette = [Mat4::from_translation(-Vec3::Y)];
        let thing = |entity, model, palette| Thing {
            entity,
            mesh: &cube,
            model,
            palette,
        };
        let things = [
            thing(
                wall,
                at(Vec3::new(-3.0, 0.0, -0.5)) * Mat4::from_scale(Vec3::new(0.2, 3.0, 1.0)),
                &[],
            ),
            thing(first, at(Vec3::Y), &palette[..]),
            thing(other, at(Vec3::Y * 3.0), &[]),
        ];
        let instance = |instance| DrawnInstance {
            instance,
            mesh: 0,
            model: things[instance as usize].model,
        };
        let outline = Outline {
            first: vec![instance(1)],
            others: vec![instance(2)],
            first_color: [0.0, 1.0, 0.0],
            others_color: [1.0, 0.0, 0.0],
            scale: 1.0,
        };

        stage.draw(&camera, &things);
        let plain = stage.picture();
        let mut lined = |scale| {
            stage.outline = Outline {
                scale,
                ..outline.clone()
            };
            stage.draw(&camera, &things);
            stage.picture()
        };
        let (thin, thick) = (lined(1.0), lined(2.0));

        // On the right edge of a box's front, and `pixels` further right.
        let beside = |picture: &[[u8; 4]], y: f32, z: f32, pixels: f32| {
            let edge = at(Vec3::new(-0.5, y + 0.5, z));
            let pixel = on_screen(&eye, edge, Vec3::ZERO) + Vec2::X * pixels;
            let pixel = pixel.round().as_uvec2();
            let [b, g, r, _] = picture[(pixel.y * SIZE[0] + pixel.x) as usize];
            [r, g, b]
        };
        let [r, g, b] = beside(&thin, 0.0, 0.25, 0.0);
        assert!(g > 240 && r < 60 && b < 60, "the line: {r} {g} {b}");
        let [r, g, b] = beside(&thin, 3.0, 0.25, 0.0);
        assert!(r > 240 && g < 60 && b < 60, "the other line: {r} {g} {b}");
        // The wall's front is black, and half of the green is 188 of 255 as sRGB.
        let [r, g, b] = beside(&thin, 0.0, -0.25, 0.0);
        assert!(g.abs_diff(188) < 12, "behind the wall: {r} {g} {b}");

        for (what, y, z, pixels) in [
            ("inside", 0.0, 0.25, -2.0),
            ("inside, behind the wall", 0.0, -0.25, -2.0),
            ("a few pixels outside", 0.0, 0.25, 5.0),
        ] {
            let before = beside(&plain, y, z, pixels);
            assert_eq!(beside(&thin, y, z, pixels), before, "{what}");
        }
        let [_, g, _] = beside(&thick, 0.0, 0.25, 2.0);
        assert!(g > 240, "thicker at a larger scale: {g}");
    }

    #[test]
    fn an_outline_has_no_gap_around_a_thin_object_and_sees_what_is_just_in_front() {
        let Some(mut stage) = Stage::new() else {
            return;
        };
        let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
        let [pole, wall] = some_entities();
        // 100 m away, where a pixel is 45 cm: the pole is in the middle of one.
        let mut eye = front();
        eye.position = PLACE - Vec3::X * 100.0;
        let thing = |entity, at: Vec3, size: Vec3| Thing {
            entity,
            mesh: &cube,
            model: Mat4::from_translation(PLACE + at) * Mat4::from_scale(size),
            palette: &[],
        };
        let pole = thing(pole, Vec3::Y * 0.22, Vec3::new(0.5, 0.5, 30.0));
        // Its front is 5 cm nearer than that of the pole.
        let wall = thing(wall, Vec3::Z * -8.0, Vec3::new(0.6, 10.0, 10.0));
        stage.outline = Outline {
            first: vec![DrawnInstance {
                instance: 0,
                mesh: 0,
                model: pole.model,
            }],
            first_color: [0.0, 1.0, 0.0],
            scale: 2.0,
            ..Default::default()
        };
        stage.draw(&eye.view(), &[pole, wall]);
        let picture = stage.picture();
        let greens = |z: f32| {
            let middle = on_screen(&eye, pole.model, Vec3::Z * z / 30.0).as_uvec2();
            [-3, -2, -1, 1, 2, 3].map(|x: i32| {
                let x = middle.x.wrapping_add_signed(x);
                picture[(middle.y * SIZE[0] + x) as usize][1]
            })
        };
        let seen = greens(6.0);
        assert!(seen[1..5].iter().all(|&g| g > 200), "a gap: {seen:?}");
        let hidden = greens(-8.0);
        assert!(
            hidden.iter().all(|&g| g < 200) && hidden.iter().any(|&g| g > 150),
            "behind the wall: {hidden:?}"
        );
    }

    #[test]
    fn an_outline_is_drawn_after_a_frame_that_was_not_submitted() {
        let Some(mut stage) = Stage::new() else {
            return;
        };
        let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
        let [entity] = some_entities();
        let things = [Thing {
            entity,
            mesh: &cube,
            model: Mat4::from_translation(PLACE),
            palette: &[],
        }];
        let camera = front().view();
        stage.settings.anti_aliasing = true;
        stage.draw(&camera, &things);
        let plain = stage.picture();
        stage.outline = Outline {
            first: vec![DrawnInstance {
                instance: 0,
                mesh: 0,
                model: things[0].model,
            }],
            first_color: [0.0, 1.0, 0.0],
            scale: 1.0,
            ..Default::default()
        };
        let images = |stage: &Stage| {
            let mask = stage.renderer.outline_pass.mask().expect("a mask");
            let depth = stage.renderer.still_depth_pass.target().expect("a depth");
            [mask.framebuffer.clone(), depth.framebuffer.clone()]
        };
        stage.record(&camera, &things);
        let lost = images(&stage);
        stage.draw(&camera, &things);
        // Only Vulkan's validation layer sees what is wrong with a kept one.
        for (lost, now) in lost.iter().zip(&images(&stage)) {
            assert!(!Arc::ptr_eq(lost, now));
        }
        assert!(stage.picture() != plain);
    }

    /// The same scene and settings from near and far, at the size of the floor
    /// preset: at 100 m the radius is 5 pixels of that.
    #[test]
    fn occlusion_is_the_same_at_any_distance() {
        const LARGE: u32 = 6;
        let Some(mut stage) = Stage::new() else {
            return;
        };
        let size = SIZE.map(|n| n * LARGE);
        stage.renderer.resize(size[0], size[1]).expect("resized");
        stage.target = Stage::target(&stage.gpu, size);
        stage.debug_view = DebugView::Occlusion;
        let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
        let [floor, a_box] = some_entities();
        let thing = |entity, at: Vec3, size: Vec3| Thing {
            entity,
            mesh: &cube,
            model: Mat4::from_translation(PLACE + at) * Mat4::from_scale(size),
            palette: &[],
        };
        let floor = thing(floor, Vec3::Z * -0.5, Vec3::new(2000.0, 2000.0, 1.0));
        let a_box = thing(a_box, Vec3::Z * 0.5, Vec3::ONE);
        let camera = |distance: f32, degrees: f32| {
            let (up, back) = degrees.to_radians().sin_cos();
            let mut camera = front();
            camera.look_at(PLACE + Vec3::new(-back, 0.0, up) * distance, PLACE);
            camera
        };
        let mut occlusion = |camera: &Camera3D, things: &[Thing]| {
            stage.draw(&camera.view(), things);
            let picture = stage.picture();
            picture.iter().map(|p| p[0]).collect::<Vec<u8>>()
        };

        for distance in [2.0, 20.0, 100.0] {
            for degrees in [45.0, 10.0] {
                let picture = occlusion(&camera(distance, degrees), &[floor]);
                let darkest = picture.iter().min().copied();
                assert!(
                    darkest >= Some(253),
                    "{distance} m, {degrees}°: {darkest:?}"
                );
            }
            let camera = camera(distance, 45.0);
            let picture = occlusion(&camera, &[floor, a_box]);
            let beside = PLACE + Vec3::new(-0.6, 0.0, 0.0);
            let pixel = (on_screen(&camera, Mat4::IDENTITY, beside) * LARGE as f32).as_uvec2();
            let there = picture[(pixel.y * size[0] + pixel.x) as usize];
            assert!((195..=215).contains(&there), "{distance} m: {there}");
        }

        // With the lower corner of the box this far right of the left edge.
        let middle = camera(5.0, 45.0);
        let corner = PLACE + Vec3::new(-0.5, 0.5, 0.0);
        let moved = |pixels: f32| {
            let x = |point| on_screen(&middle, Mat4::IDENTITY, point).x * LARGE as f32;
            let aside = Vec3::Y * ((x(corner) - pixels) / (x(corner + Vec3::Y) - x(corner)));
            let mut camera = camera(5.0, 45.0);
            camera.position += aside;
            camera
        };
        // The floor beside it. With only a strip of the box in the picture, most
        // samples that it hides are beyond the edge, and occlude nothing.
        let beside = PLACE + Vec3::new(-0.4, 0.55, 0.0);
        let mut there = |pixels: f32| {
            let camera = moved(pixels);
            let picture = occlusion(&camera, &[floor, a_box]);
            let at = (on_screen(&camera, Mat4::IDENTITY, beside) * LARGE as f32).as_uvec2();
            picture[(at.y * size[0] + at.x) as usize]
        };
        let [whole, strip] = [900.0, 8.0].map(&mut there);
        assert!(
            strip > whole + 15,
            "{strip} beside a strip, {whole} beside the box"
        );

        // A box over the left edge darkens nothing at the right one.
        let picture = occlusion(&moved(100.0), &[floor, a_box]);
        let column = |x: u32| picture.iter().skip(x as usize).step_by(size[0] as usize);
        let [left, right] = [0, size[0] - 1].map(|x| column(x).min().copied());
        assert!(
            left < Some(200) && right >= Some(253),
            "{left:?}, {right:?}"
        );
    }
}
