//! Mesh editor panel — 3D preview viewport + per-submesh material slot details.

use std::sync::Arc;

use super::asset_docs::facts::Users;
use crate::engine::camera::look_at;
use crate::engine::rendering::common::GpuAllocator;
use glam::{Mat4, Quat, Vec3};
use vulkano::command_buffer::allocator::StandardCommandBufferAllocator;
use vulkano::command_buffer::{
    AutoCommandBufferBuilder, CommandBufferUsage, RenderPassBeginInfo, SubpassBeginInfo,
    SubpassContents, SubpassEndInfo,
};
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::device::{Device, DeviceOwned, Queue};
use vulkano::format::Format;
use vulkano::image::view::ImageView;
use vulkano::image::{Image, ImageCreateInfo, ImageType, ImageUsage};
use vulkano::memory::allocator::AllocationCreateInfo;
use vulkano::pipeline::graphics::color_blend::{ColorBlendAttachmentState, ColorBlendState};
use vulkano::pipeline::graphics::depth_stencil::{DepthState, DepthStencilState};
use vulkano::pipeline::graphics::input_assembly::InputAssemblyState;
use vulkano::pipeline::graphics::multisample::MultisampleState;
use vulkano::pipeline::graphics::rasterization::RasterizationState;
use vulkano::pipeline::graphics::vertex_input::{Vertex as VertexTrait, VertexDefinition};
use vulkano::pipeline::graphics::viewport::{Viewport, ViewportState as VkViewportState};
use vulkano::pipeline::graphics::GraphicsPipelineCreateInfo;
use vulkano::pipeline::layout::PipelineDescriptorSetLayoutCreateInfo;
use vulkano::pipeline::{
    DynamicState, GraphicsPipeline, Pipeline, PipelineLayout, PipelineShaderStageCreateInfo,
};
use vulkano::render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass};

use super::edit_stack::{EditStack, ReversibleEdit};
use super::viewport_texture::ViewportTexture;
use crate::engine::assets::asset_source::AssetFiles;
use crate::engine::assets::import::ImportFile;
use crate::engine::assets::mesh_import::{MaterialSlot, MeshImportSettings};
use crate::engine::assets::model_loader::Model;
use crate::engine::rendering::frame_packet::PreviewPass;
use crate::engine::rendering::rendering_3d::SkinningBackend;
use crate::engine::rendering::rendering_3d::Vertex3D;
use crate::engine::rendering::rendering_3d::{MeshGeometry, MeshManager};
use vulkano::pipeline::PipelineBindPoint;

// ---------------------------------------------------------------------------
// Shader modules (reuse the same GLSL files as the thumbnail renderer)
// ---------------------------------------------------------------------------

mod preview_vs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/thumbnail.vert.spv",
    }
}

mod preview_fs {
    vulkano_shaders::shader! {
        bytes: "src/engine/rendering/shaders/spirv/thumbnail.frag.spv",
    }
}

// ---------------------------------------------------------------------------
// MeshPreviewRenderer — forward pipeline (created once, shared across editors)
// ---------------------------------------------------------------------------

pub struct MeshPreviewRenderer {
    queue: Arc<Queue>,
    memory_allocator: Arc<GpuAllocator>,
    command_buffer_allocator: Arc<StandardCommandBufferAllocator>,
    descriptor_set_allocator: Arc<StandardDescriptorSetAllocator>,
    render_pass: Arc<RenderPass>,
    pipeline: Arc<GraphicsPipeline>,
}

impl MeshPreviewRenderer {
    pub fn new(
        device: Arc<Device>,
        queue: Arc<Queue>,
        memory_allocator: Arc<GpuAllocator>,
        command_buffer_allocator: Arc<StandardCommandBufferAllocator>,
        descriptor_set_allocator: Arc<StandardDescriptorSetAllocator>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        // Use the single_pass_renderpass! macro which defaults final_layout
        // to ColorAttachmentOptimal. The preview and the UI are chained
        // in the same submission, so vulkano's AutoCommandBufferBuilder
        // detects the layout mismatch (ColorAttachmentOptimal →
        // ShaderReadOnlyOptimal) and inserts a pipeline barrier with
        // COLOR_ATTACHMENT_WRITE → SHADER_READ access flags — guaranteeing
        // memory visibility for the UI fragment shader.
        let render_pass = vulkano::single_pass_renderpass!(
            device.clone(),
            attachments: {
                color: {
                    format: Format::B8G8R8A8_SRGB,
                    samples: 1,
                    load_op: Clear,
                    store_op: Store,
                },
                depth_stencil: {
                    format: Format::D32_SFLOAT,
                    samples: 1,
                    load_op: Clear,
                    store_op: DontCare,
                },
            },
            pass: {
                color: [color],
                depth_stencil: {depth_stencil},
            },
        )?;

        let vs = preview_vs::load(device.clone())?
            .entry_point("main")
            .ok_or("Missing vertex shader entry point")?;
        let fs = preview_fs::load(device.clone())?
            .entry_point("main")
            .ok_or("Missing fragment shader entry point")?;

        let vertex_input_state = Vertex3D::per_vertex().definition(&vs)?;

        let stages = [
            PipelineShaderStageCreateInfo::new(vs),
            PipelineShaderStageCreateInfo::new(fs),
        ];

        let layout = PipelineLayout::new(
            device.clone(),
            PipelineDescriptorSetLayoutCreateInfo::from_stages(&stages)
                .into_pipeline_layout_create_info(device.clone())?,
        )?;

        let pipeline = GraphicsPipeline::new(
            device,
            None,
            GraphicsPipelineCreateInfo {
                stages: stages.into_iter().collect(),
                vertex_input_state: Some(vertex_input_state),
                input_assembly_state: Some(InputAssemblyState::default()),
                viewport_state: Some(VkViewportState::default()),
                rasterization_state: Some(RasterizationState::default()),
                multisample_state: Some(MultisampleState::default()),
                depth_stencil_state: Some(DepthStencilState {
                    depth: Some(DepthState::simple()),
                    ..Default::default()
                }),
                color_blend_state: Some(ColorBlendState::with_attachment_states(
                    1,
                    ColorBlendAttachmentState::default(),
                )),
                dynamic_state: [DynamicState::Viewport].into_iter().collect(),
                subpass: Some(render_pass.clone().first_subpass().into()),
                ..GraphicsPipelineCreateInfo::layout(layout)
            },
        )?;

        Ok(Self {
            queue,
            memory_allocator,
            command_buffer_allocator,
            descriptor_set_allocator,
            render_pass,
            pipeline,
        })
    }

    pub fn render_pass(&self) -> &Arc<RenderPass> {
        &self.render_pass
    }

    pub fn memory_allocator(&self) -> &Arc<GpuAllocator> {
        &self.memory_allocator
    }

    /// Render mesh submeshes into the given framebuffer with this frame's
    /// pose `palette` (identity when `None` — a static mesh). Builds the one
    /// set-0 descriptor set (palette SSBO + view-projection UBO) per call.
    /// Returns the recorded pass (not executed).
    ///
    /// A mesh the GPU does not have yet is left out: the pass may be
    /// submitted before the frame that uploads it.
    pub fn render(
        &self,
        framebuffer: &Arc<Framebuffer>,
        width: u32,
        height: u32,
        meshes: Vec<Arc<MeshGeometry>>,
        view_projection: Mat4,
        palette: Option<&[Mat4]>,
    ) -> Result<PreviewPass, Box<dyn std::error::Error>> {
        let meshes: Vec<_> = meshes
            .into_iter()
            .filter(|mesh| mesh.is_uploaded())
            .collect();
        let frame_set = SkinningBackend::create_preview_set(
            &self.memory_allocator,
            &self.descriptor_set_allocator,
            self.pipeline.layout().set_layouts()[0].clone(),
            palette.unwrap_or(&[]),
            view_projection,
        )?;
        let mut builder = AutoCommandBufferBuilder::primary(
            self.command_buffer_allocator.clone(),
            self.queue.queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )?;

        // The pane supplies the background, including the blend space floor.
        builder.begin_render_pass(
            RenderPassBeginInfo {
                clear_values: vec![
                    Some([0.0_f32; 4].into()),
                    Some(1.0f32.into()), // depth
                ],
                ..RenderPassBeginInfo::framebuffer(framebuffer.clone())
            },
            SubpassBeginInfo {
                contents: SubpassContents::Inline,
                ..Default::default()
            },
        )?;

        builder.set_viewport(
            0,
            [Viewport {
                offset: [0.0, 0.0],
                extent: [width as f32, height as f32],
                depth_range: 0.0..=1.0,
            }]
            .into_iter()
            .collect(),
        )?;

        builder.bind_pipeline_graphics(self.pipeline.clone())?;

        builder.bind_descriptor_sets(
            PipelineBindPoint::Graphics,
            self.pipeline.layout().clone(),
            0,
            frame_set,
        )?;

        let model_matrix = Mat4::IDENTITY;
        let push_data = preview_vs::PushConstants {
            model: model_matrix.to_cols_array_2d(),
            palette_base: 0,
        };
        builder.push_constants(self.pipeline.layout().clone(), 0, push_data)?;

        for mesh in &meshes {
            mesh.draw(&mut builder)?;
        }

        builder.end_render_pass(SubpassEndInfo::default())?;

        Ok(PreviewPass {
            commands: builder.build()?,
            meshes,
        })
    }
}

// ---------------------------------------------------------------------------
// MeshPreviewState — per-editor preview (texture, framebuffer, orbit camera)
// ---------------------------------------------------------------------------

/// Imported positions and bounds are already in the bind pose. At bind,
/// each bone's model transform cancels its inverse bind. The shader still
/// indexes *every* joint, so one identity for the whole skeleton is invalid.
pub struct BindPose {
    pub palette: Vec<Mat4>,
    pub skeleton: Vec<(Vec3, Vec3, String)>,
    pub vertices: usize,
    pub triangles: usize,
    pub size: Vec3,
    center: Vec3,
}

impl BindPose {
    pub fn from_model(model: &Model) -> Option<Self> {
        let first = model.meshes.first()?;
        let mut min = first.aabb_min;
        let mut max = first.aabb_max;
        for mesh in &model.meshes {
            min = min.min(mesh.aabb_min);
            max = max.max(mesh.aabb_max);
        }
        Some(Self {
            palette: vec![Mat4::IDENTITY; model.bones.len()],
            skeleton: model
                .bones
                .iter()
                .filter_map(|bone| {
                    let parent = model.bones.get(bone.parent_index?)?;
                    let joint = |matrix: Mat4| matrix.inverse().transform_point3(Vec3::ZERO);
                    Some((
                        joint(parent.inverse_bind_matrix),
                        joint(bone.inverse_bind_matrix),
                        bone.name.clone(),
                    ))
                })
                .collect(),
            vertices: model.meshes.iter().map(|m| m.vertices.len()).sum(),
            triangles: model.meshes.iter().map(|m| m.indices.len() / 3).sum(),
            size: max - min,
            center: (min + max) * 0.5,
        })
    }

    fn scale(&mut self, by: f32) {
        self.size *= by;
        self.center *= by;
        for (from, to, _) in &mut self.skeleton {
            *from *= by;
            *to *= by;
        }
    }
}

/// Fit all corners in both dimensions, including the ones nearest the camera.
fn fit_distance(size: Vec3, view: Mat4, aspect: f32) -> f32 {
    let slope = (22.5_f32.to_radians()).tan();
    let mut distance = 0.001_f32;
    for i in 0..8 {
        let sign = |mask| if i & mask == 0 { -0.5 } else { 0.5 };
        let p = view.transform_vector3(size * Vec3::new(sign(1), sign(2), sign(4)));
        let edge = (p.x.abs() / aspect.max(0.01)).max(p.y.abs());
        distance = distance.max(p.z + edge / slope);
    }
    distance * 1.1
}

pub struct MeshPreviewState {
    pub texture: ViewportTexture,
    pub depth_image: Arc<Image>,
    pub depth_view: Arc<ImageView>,
    pub framebuffer: Arc<Framebuffer>,
    pub size: (u32, u32),
    // Orbit camera
    pub orbit_yaw: f32,
    pub orbit_pitch: f32,
    pub orbit_distance: f32,
    pub orbit_target: Vec3,
    /// How the lights of a material preview are turned.
    pub light: Quat,
    // Mesh references
    pub mesh_indices: Vec<usize>,
    pub mesh_center: Vec3,
    pub mesh_radius: f32,
    pub bind: Option<BindPose>,
    /// How high the floor is under one without a [`bind`](Self::bind) pose.
    pub floor: f32,
    /// The scale that the file was read with, and the one that it is shown with.
    import_scales: Option<[f32; 2]>,
}

impl MeshPreviewState {
    pub fn new(
        renderer: &MeshPreviewRenderer,
        mesh_manager: &MeshManager,
        mesh_path: &str,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let indices = mesh_manager
            .indices_for_path(mesh_path)
            .map(|s| s.to_vec())
            .unwrap_or_default();

        // Compute combined bounding sphere
        let (center, radius) = if indices.is_empty() {
            (Vec3::ZERO, 1.0)
        } else {
            let mut centers = Vec::new();
            let mut radii = Vec::new();
            for &idx in &indices {
                if let Some(gm) = mesh_manager.get(idx) {
                    centers.push(gm.center);
                    radii.push(gm.radius);
                }
            }
            if centers.is_empty() {
                (Vec3::ZERO, 1.0)
            } else if centers.len() == 1 {
                (centers[0], radii[0])
            } else {
                let avg: Vec3 = centers.iter().copied().sum::<Vec3>() / centers.len() as f32;
                let r = centers
                    .iter()
                    .zip(radii.iter())
                    .map(|(c, r)| (*c - avg).length() + r)
                    .fold(0.0f32, f32::max);
                (avg, r)
            }
        };

        let radius = if radius < 0.001 { 1.0 } else { radius };

        // Orbit camera defaults
        let fov = 45.0_f32.to_radians();
        let distance = radius / (fov / 2.0).sin() * 1.3;

        // Use a small placeholder; the real size comes from the GUI panel on
        // the next frame and triggers a resize + first render at full resolution.
        let init_w: u32 = 4;
        let init_h: u32 = 4;

        let device = renderer.memory_allocator.device().clone();
        let texture = ViewportTexture::new(
            device.clone(),
            renderer.memory_allocator.clone(),
            init_w,
            init_h,
        )?;

        let (depth_image, depth_view) =
            Self::create_depth(renderer.memory_allocator(), init_w, init_h)?;

        let framebuffer =
            Self::create_framebuffer(renderer.render_pass(), &texture.image_view(), &depth_view)?;

        Ok(Self {
            texture,
            depth_image,
            depth_view,
            framebuffer,
            // Start at 0x0 so the first render waits for GUI to set the real size.
            size: (0, 0),
            orbit_yaw: 45.0_f32.to_radians(),
            orbit_pitch: 30.0_f32.to_radians(),
            orbit_distance: distance,
            orbit_target: center,
            light: Quat::IDENTITY,
            mesh_indices: indices,
            mesh_center: center,
            mesh_radius: radius,
            bind: None,
            floor: 0.0,
            import_scales: None,
        })
    }

    pub fn set_bind_pose(&mut self, model: &Model) {
        self.bind = BindPose::from_model(model);
        if let Some(bind) = &self.bind {
            self.mesh_center = bind.center;
            self.mesh_radius = (bind.size.length() * 0.5).max(0.001);
            self.orbit_yaw = 20.0_f32.to_radians();
            self.orbit_pitch = 8.0_f32.to_radians();
        }
    }

    /// Shows the model as large as an import with the scale `now` makes it, `read` being that of
    /// its file when this preview began. The camera goes along, so that it stays in the view.
    /// Returns whether it is another one than before.
    pub fn show_scale(&mut self, read: f32, now: f32) -> bool {
        let [_, shown] = self.import_scales.get_or_insert([read, read]);
        let by = now / *shown;
        if by == 1.0 || !by.is_finite() || by <= 0.0 {
            return false;
        }
        *shown = now;
        self.mesh_center *= by;
        self.mesh_radius *= by;
        self.orbit_target *= by;
        self.orbit_distance *= by;
        if let Some(bind) = &mut self.bind {
            bind.scale(by);
        }
        true
    }

    /// The scale of the import that it is shown with, if it is that of an import.
    pub fn import_scale(&self) -> Option<f32> {
        self.import_scales.map(|[_, shown]| shown)
    }

    /// What the mesh on the GPU is to be multiplied by.
    pub fn model_scale(&self) -> f32 {
        self.import_scales.map_or(1.0, |[read, shown]| shown / read)
    }

    pub fn frame(&mut self) {
        self.orbit_target = self.mesh_center;
        let aspect = self.size.0 as f32 / self.size.1.max(1) as f32;
        let view = look_at(self.camera_position(), self.orbit_target, Vec3::Z);
        if let Some(bind) = &self.bind {
            self.orbit_distance = fit_distance(bind.size, view, aspect);
        } else {
            // Animated previews know only their bounding sphere.
            let slope = 22.5_f32.to_radians().tan() * aspect.clamp(0.01, 1.0);
            self.orbit_distance = self.mesh_radius * 1.1 / slope.atan().sin();
        }
    }

    pub fn camera_position(&self) -> Vec3 {
        let (yaw_sin, yaw_cos) = self.orbit_yaw.sin_cos();
        let (pitch_sin, pitch_cos) = self.orbit_pitch.sin_cos();
        let from_target = Vec3::new(-pitch_cos * yaw_cos, pitch_cos * yaw_sin, pitch_sin);
        self.orbit_target + from_target * self.orbit_distance
    }

    pub fn compute_view_projection(&self, aspect: f32) -> Mat4 {
        let fov = 45.0_f32.to_radians();
        let camera_pos = self.camera_position();
        let near = self.orbit_distance * 0.01;
        let far = self.orbit_distance * 10.0;
        let view = look_at(camera_pos, self.orbit_target, Vec3::Z);
        let mut proj = Mat4::perspective_rh(fov, aspect, near, far);
        // Vulkan NDC Y-flip (clip-space Y is inverted vs OpenGL)
        proj.y_axis.y *= -1.0;
        proj * view
    }

    pub fn resize(
        &mut self,
        renderer: &MeshPreviewRenderer,
        new_w: u32,
        new_h: u32,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        // Compare against actual GPU texture dimensions, NOT self.size.
        // self.size is set by the GUI each frame (show_preview_panel), so it
        // may already reflect the desired size before resize() is called.
        if new_w == self.texture.width() && new_h == self.texture.height() {
            return Ok(false);
        }
        if new_w == 0 || new_h == 0 {
            return Ok(false);
        }

        self.texture.resize(new_w, new_h)?;
        let (depth_image, depth_view) =
            Self::create_depth(renderer.memory_allocator(), new_w, new_h)?;
        self.depth_image = depth_image;
        self.depth_view = depth_view.clone();
        self.framebuffer = Self::create_framebuffer(
            renderer.render_pass(),
            &self.texture.image_view(),
            &depth_view,
        )?;
        self.size = (new_w, new_h);
        Ok(true)
    }

    fn create_depth(
        allocator: &Arc<GpuAllocator>,
        w: u32,
        h: u32,
    ) -> Result<(Arc<Image>, Arc<ImageView>), Box<dyn std::error::Error>> {
        let image = Image::new(
            allocator.clone(),
            ImageCreateInfo {
                image_type: ImageType::Dim2d,
                format: Format::D32_SFLOAT,
                extent: [w, h, 1],
                usage: ImageUsage::DEPTH_STENCIL_ATTACHMENT,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )?;
        let view = ImageView::new_default(image.clone())?;
        Ok((image, view))
    }

    fn create_framebuffer(
        render_pass: &Arc<RenderPass>,
        color_view: &Arc<ImageView>,
        depth_view: &Arc<ImageView>,
    ) -> Result<Arc<Framebuffer>, Box<dyn std::error::Error>> {
        Ok(Framebuffer::new(
            render_pass.clone(),
            FramebufferCreateInfo {
                attachments: vec![color_view.clone(), depth_view.clone()],
                ..Default::default()
            },
        )?)
    }
}

// ---------------------------------------------------------------------------
// MeshEditorData
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum MeshView {
    #[default]
    Material,
    Clay,
    Wireframe,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct MeshChanges {
    pub slots: Vec<MaterialSlot>,
    pub settings: MeshImportSettings,
}

pub struct MeshEdit {
    before: MeshChanges,
    after: MeshChanges,
}

impl ReversibleEdit for MeshEdit {
    type Doc = MeshChanges;
    fn apply(&self, doc: &mut Self::Doc) {
        doc.clone_from(&self.after);
    }
    fn revert(&self, doc: &mut Self::Doc) {
        doc.clone_from(&self.before);
    }
    fn description(&self) -> String {
        if self.before.settings != self.after.settings {
            return "Change import settings".into();
        }
        match self.before.slots.len().cmp(&self.after.slots.len()) {
            std::cmp::Ordering::Less => "Add material slot",
            std::cmp::Ordering::Greater => "Remove material slot",
            std::cmp::Ordering::Equal => "Change material",
        }
        .into()
    }
}

/// Per-mesh editor state, loaded from the `.import` file of the mesh.
pub struct MeshEditorData {
    /// Content-relative path (e.g. "Defeated.fbx").
    pub mesh_path: String,
    pub changes: MeshChanges,
    pub original: MeshChanges,
    pub stack: EditStack<MeshEdit>,
    scrubbing: bool,
    pub view: MeshView,
    pub has_clips: bool,
    pub highlight: Option<usize>,
    pub show_skeleton: bool,
    pub import_error: Option<String>,
    pub show_bounds: bool,
    pub used_by: Users,
    /// Unsaved changes flag.
    pub dirty: bool,
    /// Ctrl+S in a window of its own. The host saves, and shows what went wrong.
    pub save_requested: bool,
    /// 3D preview state (lazily initialized).
    pub preview: Option<MeshPreviewState>,
    /// Whether the editor window is open (false = user closed it).
    pub open: bool,
    /// Whether the orbit camera changed and the preview needs re-rendering.
    pub preview_dirty: bool,
}

impl MeshEditorData {
    pub fn new(mesh_path: String, import: ImportFile) -> Self {
        let changes = MeshChanges {
            slots: import.materials,
            settings: import.settings,
        };
        Self {
            mesh_path,
            original: changes.clone(),
            changes,
            stack: EditStack::new(),
            scrubbing: false,
            view: MeshView::Material,
            has_clips: !import.clips.is_empty(),
            highlight: None,
            show_skeleton: false,
            import_error: None,
            dirty: false,
            preview: None,
            preview_dirty: true,
            save_requested: false,
            open: true,
            show_bounds: false,
            used_by: Users::default(),
        }
    }

    pub fn refresh(&mut self, import: ImportFile) {
        self.has_clips = !import.clips.is_empty();
        let changes = MeshChanges {
            slots: import.materials,
            settings: import.settings,
        };
        if changes != self.changes {
            self.original = changes.clone();
            self.changes = changes;
            self.stack = EditStack::new();
        }
    }

    pub fn edit(&mut self, after: MeshChanges) {
        self.edit_settings(after, false);
    }

    /// Keep a continuous scale drag in one undo step.
    pub fn edit_settings(&mut self, after: MeshChanges, held: bool) {
        if after == self.changes {
            self.scrubbing &= held;
            return;
        }
        let dragging = held && after.settings.scale != self.changes.settings.scale;
        let before = std::mem::replace(&mut self.changes, after.clone());
        if let Some(last) = self
            .stack
            .last_unsaved()
            .filter(|_| dragging && self.scrubbing)
        {
            last.after = after;
        } else {
            self.stack.record(MeshEdit { before, after });
        }
        self.scrubbing = dragging;
        self.changed();
    }

    /// Whether a save reads the file again, as its settings are others.
    pub fn reimports_on_save(&self) -> bool {
        self.changes.settings != self.original.settings
    }

    fn changed(&mut self) {
        self.dirty = self.changes != self.original;
        self.preview_dirty = true;
        self.import_error = None;
    }

    pub fn undo(&mut self) {
        self.stack.undo(&mut self.changes);
        self.changed();
    }
    pub fn redo(&mut self) {
        self.stack.redo(&mut self.changes);
        self.changed();
    }

    pub fn text(&self) -> Result<String, String> {
        ron::to_string(&self.changes).map_err(|e| e.to_string())
    }

    pub fn restore(&mut self, text: &str) -> Result<(), String> {
        // Older recovery files contain only the slots.
        let changes = ron::from_str(text)
            .or_else(|_| {
                ron::from_str(text).map(|slots| MeshChanges {
                    slots,
                    settings: self.original.settings.clone(),
                })
            })
            .map_err(|e| e.to_string())?;
        self.edit(changes);
        self.stack.mark_unsaved();
        (self.dirty, self.preview_dirty) = (true, true);
        Ok(())
    }

    /// Keep unrelated edits, including clip events, in the same import file.
    pub fn save(&mut self) -> Result<bool, Box<dyn std::error::Error>> {
        let reimport = self.reimports_on_save();
        ImportFile::edit(&AssetFiles::game(), &self.mesh_path, |import| {
            if self.changes.slots != self.original.slots {
                import.materials.clone_from(&self.changes.slots);
            }
            if reimport {
                import.settings.clone_from(&self.changes.settings);
            }
        })?;
        self.original.clone_from(&self.changes);
        self.stack.mark_saved();
        self.dirty = false;
        Ok(reimport)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn material_edits_undo_through_save_and_branch() {
        let mut data = MeshEditorData::new("test".into(), ImportFile::default());
        let slot = MaterialSlot {
            name: "Body".into(),
            material_path: "Red.material".into(),
        };
        data.edit(MeshChanges {
            slots: vec![slot.clone()],
            ..data.changes.clone()
        });
        data.original.clone_from(&data.changes);
        data.stack.mark_saved();
        data.edit(MeshChanges {
            slots: vec![],
            ..data.changes.clone()
        });
        data.undo();
        assert_eq!(data.changes.slots, [slot]);
        assert!(!data.dirty);
        data.undo();
        assert!(data.dirty);
        data.redo();
        assert!(!data.dirty);
        data.edit(MeshChanges {
            slots: vec![],
            ..data.changes.clone()
        });
        assert!(!data.stack.can_redo());
    }

    #[test]
    fn one_scale_drag_takes_one_undo() {
        let mut data = MeshEditorData::new("test".into(), ImportFile::default());
        let initial = data.changes.clone();
        let mut edits = initial.clone();
        for scale in [0.2, 0.4, 0.5] {
            edits.settings.scale = scale;
            data.edit_settings(edits.clone(), true);
        }
        data.edit_settings(edits.clone(), false);
        edits.settings.scale = 0.75;
        data.edit_settings(edits, true);
        data.undo();
        assert_eq!(data.changes.settings.scale, 0.5);
        data.undo();
        assert!(data.changes == initial && !data.dirty);
    }

    #[test]
    fn settings_survive_recovery_and_undo_after_reimport() {
        let mut data = MeshEditorData::new("x.obj".into(), ImportFile::default());
        let mut changed = data.changes.clone();
        changed.settings.scale = 0.01;
        data.edit(changed.clone());
        let text = data.text().unwrap();
        data.original.clone_from(&data.changes);
        data.stack.mark_saved();
        data.undo();
        assert_eq!(data.changes.settings.scale, 1.0);
        assert!(data.dirty);
        data.redo();
        assert!(!data.dirty);
        data.restore("[]").unwrap();
        let mut fresh = MeshEditorData::new("x.obj".into(), ImportFile::default());
        fresh.restore(&text).unwrap();
        assert_eq!(fresh.changes.settings, changed.settings);
        assert!(fresh.dirty);
    }

    #[test]
    fn fit_accounts_for_depth_and_portrait_windows() {
        let size = Vec3::new(1.0, 3.0, 2.0);
        let view = look_at(Vec3::new(2.0, 1.0, 1.0), Vec3::ZERO, Vec3::Z);
        let wide = fit_distance(size, view, 2.0);
        let narrow = fit_distance(size, view, 0.5);
        assert!(narrow > wide);
        for aspect in [0.5, 2.0] {
            let distance = fit_distance(size, view, aspect);
            let proj = Mat4::perspective_rh(45.0_f32.to_radians(), aspect, 0.01, 100.0);
            for corner in [Vec3::new(0.5, 1.5, 1.0), Vec3::new(0.5, -1.5, 1.0)] {
                let ndc = proj.project_point3(view.transform_vector3(corner) - Vec3::Z * distance);
                assert!(ndc.abs().max_element() < 1.0);
            }
        }
    }
}
