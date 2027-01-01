//! G-Buffer setup for deferred rendering

use crate::engine::rendering::common::GpuAllocator;
use std::sync::Arc;
use vulkano::device::Device;
use vulkano::format::Format;
use vulkano::image::view::ImageView;
use vulkano::image::{Image, ImageCreateInfo, ImageType, ImageUsage};
use vulkano::memory::allocator::AllocationCreateInfo;
use vulkano::render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass};

/// The colour attachments' formats, in the order of the outputs of
/// `gbuffer.frag`.
const COLOR_FORMATS: [Format; 5] = [
    Format::R16G16B16A16_SFLOAT,
    Format::R8G8B8A8_UNORM,
    Format::R8G8B8A8_UNORM,
    Format::B10G11R11_UFLOAT_PACK32,
    Format::R16G16_SFLOAT,
];

/// G-Buffer attachments
pub struct GBuffer {
    pub normal: Arc<ImageView>,   // two world normals (`normals.glsl`)
    pub albedo: Arc<ImageView>,   // albedo + roughness
    pub material: Arc<ImageView>, // metallic, AO, whether it receives shadows
    pub emissive: Arc<ImageView>,
    /// How far what the pixel shows has moved on screen since the last frame,
    /// in render pixels: right and down are positive. It leaves jitter out.
    /// Zero where nothing is known of the last frame, and where there is no
    /// mesh (depth 0): the camera's own motion there follows from its matrices.
    pub velocity: Arc<ImageView>,
    pub depth: Arc<ImageView>,
    pub framebuffer: Arc<Framebuffer>,
    pub render_pass: Arc<RenderPass>,
}

impl GBuffer {
    pub fn new(
        device: Arc<Device>,
        allocator: Arc<GpuAllocator>,
        width: u32,
        height: u32,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        // Create render pass for G-Buffer
        let render_pass = create_gbuffer_render_pass(device.clone())?;

        // A test copies the colors and the velocities back.
        let read_back = if cfg!(test) {
            ImageUsage::TRANSFER_SRC
        } else {
            ImageUsage::empty()
        };
        let attachment = |format, usage| {
            let image = Image::new(
                allocator.clone(),
                ImageCreateInfo {
                    image_type: ImageType::Dim2d,
                    format,
                    extent: [width, height, 1],
                    usage: usage | ImageUsage::SAMPLED,
                    ..Default::default()
                },
                AllocationCreateInfo::default(),
            )?;
            ImageView::new_default(image).map_err(Box::<dyn std::error::Error>::from)
        };
        let color = ImageUsage::COLOR_ATTACHMENT;
        let [normal, albedo, material, emissive, velocity] = COLOR_FORMATS;
        let normal = attachment(normal, color)?;
        let albedo = attachment(albedo, color | read_back)?;
        let material = attachment(material, color)?;
        let emissive = attachment(emissive, color)?;
        let velocity = attachment(velocity, color | read_back)?;
        // `TRANSFER_SRC`: a captured frame's lights are checked with it.
        let depth = attachment(
            Format::D32_SFLOAT,
            ImageUsage::DEPTH_STENCIL_ATTACHMENT | ImageUsage::TRANSFER_SRC,
        )?;

        // Create framebuffer
        let framebuffer = Framebuffer::new(
            render_pass.clone(),
            FramebufferCreateInfo {
                attachments: vec![
                    normal.clone(),
                    albedo.clone(),
                    material.clone(),
                    emissive.clone(),
                    velocity.clone(),
                    depth.clone(),
                ],
                ..Default::default()
            },
        )?;

        Ok(Self {
            normal,
            albedo,
            material,
            emissive,
            velocity,
            depth,
            framebuffer,
            render_pass,
        })
    }
}

/// The colour attachments, then depth.
fn create_gbuffer_render_pass(
    device: Arc<Device>,
) -> Result<Arc<RenderPass>, Box<dyn std::error::Error>> {
    use vulkano::image::{ImageLayout, SampleCount};
    use vulkano::render_pass::{
        AttachmentDescription, AttachmentReference, RenderPassCreateInfo, SubpassDependency,
        SubpassDescription,
    };
    use vulkano::render_pass::{AttachmentLoadOp, AttachmentStoreOp};
    use vulkano::sync::{AccessFlags, PipelineStages};

    let attachment = |format, final_layout| AttachmentDescription {
        format,
        samples: SampleCount::Sample1,
        load_op: AttachmentLoadOp::Clear,
        store_op: AttachmentStoreOp::Store,
        initial_layout: ImageLayout::Undefined,
        final_layout,
        ..Default::default()
    };
    let mut attachments: Vec<_> = COLOR_FORMATS
        .map(|format| attachment(format, ImageLayout::ShaderReadOnlyOptimal))
        .into();
    // Read-only, so that later passes (grid shader) can sample it.
    let depth_layout = ImageLayout::DepthStencilReadOnlyOptimal;
    attachments.push(attachment(Format::D32_SFLOAT, depth_layout));

    let reference = |attachment: usize, layout| {
        Some(AttachmentReference {
            attachment: attachment as u32,
            layout,
            ..Default::default()
        })
    };
    let color_attachment_refs = (0..COLOR_FORMATS.len())
        .map(|i| reference(i, ImageLayout::ColorAttachmentOptimal))
        .collect();
    let depth_attachment_ref = reference(
        COLOR_FORMATS.len(),
        ImageLayout::DepthStencilAttachmentOptimal,
    );

    let subpass = SubpassDescription {
        color_attachments: color_attachment_refs,
        depth_stencil_attachment: depth_attachment_ref,
        ..Default::default()
    };

    let everything = SubpassDependency {
        src_stages: PipelineStages::ALL_COMMANDS,
        dst_stages: PipelineStages::ALL_COMMANDS,
        src_access: AccessFlags::MEMORY_WRITE,
        dst_access: AccessFlags::MEMORY_READ | AccessFlags::MEMORY_WRITE,
        ..Default::default()
    };
    Ok(RenderPass::new(
        device,
        RenderPassCreateInfo {
            attachments,
            subpasses: vec![subpass],
            dependencies: vec![
                // vulkano does not know the materials' textures
                // (`MaterialTable`), so it has no barrier between their upload
                // and this pass. The attachments' first transition waits for
                // the frame before, as it does without a dependency.
                SubpassDependency {
                    src_subpass: None,
                    dst_subpass: Some(0),
                    dst_stages: PipelineStages::ALL_GRAPHICS,
                    ..everything
                },
                // The passes that sample the attachments wait for their last
                // transition. The barrier of vulkano's does not reach it.
                SubpassDependency {
                    src_subpass: Some(0),
                    src_stages: PipelineStages::ALL_GRAPHICS,
                    dst_subpass: None,
                    ..everything
                },
            ],
            ..Default::default()
        },
    )?)
}
