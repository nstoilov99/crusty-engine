//! Frame packet types for cross-thread render data transfer.
//!
//! `FramePacket` is the sole data interface between the main thread
//! (game logic, ECS, crusty-gui layout) and the render thread (command
//! recording, GPU submission). All fields are owned/cloned — no
//! shared mutable state crosses the boundary.

use crate::engine::camera::{CameraView, Shot};
use crate::engine::debug_draw::DebugDrawData;
#[cfg(feature = "editor")]
use crate::engine::rendering::pipeline_registry::PipelineRegistry;
use crate::engine::rendering::rendering_3d::shadow::ShadowSettings;
use crate::engine::rendering::rendering_3d::{
    CullCheck, DebugView, DrawnMesh, DrawnSky, FramePaint, FrameProps, LocalLight, MaterialTable,
    Outline, PostProcessingSettings, SceneLight, SkinnedPaletteFrame,
};
use hearth::Packed;
use std::sync::Arc;
use vulkano::descriptor_set::layout::DescriptorSetLayout;
#[cfg(feature = "editor")]
use vulkano::image::view::ImageView;

/// What Hearth's probes see in some cells, one after another.
pub type ProbeCells = Arc<[Arc<Packed>]>;

/// The render mode determines which code path the render thread uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderMode {
    Standalone,
    #[cfg(feature = "editor")]
    Editor,
}

/// Emission parameters for a single plankton emitter frame.
#[derive(Debug, Clone)]
pub struct EmissionParameters {
    pub shape_type: u32,
    pub shape_params: [f32; 4],
    pub emission_rate: f32,
    pub burst_count: u32,
    pub burst_interval: f32,
    pub velocity_base: [f32; 3],
    pub velocity_variance: f32,
    pub lifetime_min: f32,
    pub lifetime_max: f32,
}

/// Force parameters for a single plankton emitter.
#[derive(Debug, Clone)]
pub struct ForceParameters {
    pub gravity: [f32; 3],
    pub drag: f32,
    pub wind: [f32; 3],
    pub turbulence_strength: f32,
    pub turbulence_scale: f32,
    pub turbulence_speed: f32,
}

/// Visual parameters for a single plankton emitter.
#[derive(Debug, Clone)]
pub struct VisualParameters {
    pub size_start: f32,
    pub size_end: f32,
    pub color_start: [f32; 4],
    pub color_end: [f32; 4],
    pub texture_path: String,
    pub soft_fade_distance: f32,
    /// Whether the scene's light falls on the particles.
    pub lit: bool,
}

/// Emitter flags packed as a bitmask.
#[derive(Debug, Clone, Copy)]
pub struct EmitterFlags {
    pub blend_mode: u32, // 0 = Additive
}

/// Frame data for a single plankton emitter, extracted from ECS.
#[derive(Debug, Clone)]
pub struct PlanktonEmitterFrameData {
    pub entity_guid: uuid::Uuid,
    pub world_transform: [[f32; 4]; 4],
    pub emission: EmissionParameters,
    pub forces: ForceParameters,
    pub visual: VisualParameters,
    pub flags: EmitterFlags,
    pub delta_time: f32,
    pub capacity: u32,
}

/// All data needed by the render thread to produce one frame.
pub struct FramePacket {
    // Scene data
    /// The meshes of the frame's instances, which are in `palette`, neither
    /// culled nor sorted: the GPU picks what each view draws.
    pub meshes: Vec<DrawnMesh>,
    /// Pages of the streamed world, outside the instance ring.
    pub props: Option<FrameProps>,
    /// What the ground of that world is painted with.
    pub paint: Option<FramePaint>,
    /// Asks a headless frame to hold the GPU's culling against the CPU's, and
    /// to count what the views see. The light clusters are checked with it.
    pub cull_check: Option<CullCheck>,
    /// What the instances' material indices count in.
    pub materials: Arc<MaterialTable>,
    pub light_data: SceneLight,
    /// `None` when the scene has no sky.
    pub sky: Option<DrawnSky>,
    /// Point and spot lights: at most
    /// [`MAX_LOCAL_LIGHTS`](crate::engine::rendering::rendering_3d::MAX_LOCAL_LIGHTS),
    /// the nearest to the camera.
    pub local_lights: Vec<LocalLight>,
    /// Every pixel goes through all of them, not only through those of its cluster. Slow:
    /// what the clusters are compared with.
    pub every_light: bool,
    /// The cells whose light comes from probes, the nearest first. `None` is a scene without
    /// any, which has the sky's light everywhere.
    pub probes: Option<ProbeCells>,
    pub camera: CameraView,
    pub shot: Shot,
    wireframe: bool,
    pub grid_visible: bool,
    pub debug_draw: DebugDrawData,
    pub post_processing: PostProcessingSettings,
    pub shadows: ShadowSettings,
    pub debug_view: DebugView,
    /// What the editor has selected. Its instances are those of `palette`.
    pub outline: Outline,
    pub plankton_emitters: Vec<PlanktonEmitterFrameData>,

    /// This frame's regions of the palette and instance rings, and its slot.
    /// `None` (tests) stands for one instance of the first mesh, at the origin.
    pub palette: Option<SkinnedPaletteFrame>,

    /// crusty-gui paint list — the editor's sole UI pass, and the
    /// standalone HUD overlay when the `hud` feature is on.
    #[cfg(any(feature = "editor", feature = "hud"))]
    pub crusty_paint: Option<Vec<crusty_gui::paint::PaintCmd>>,

    /// Thumbnail pixels the render thread should upload + register as
    /// crusty textures; ids come back via
    /// [`RenderEvent::CrustyTexturesRegistered`].
    #[cfg(feature = "editor")]
    pub crusty_texture_uploads: Vec<CrustyTextureUpload>,

    /// Recorded mesh-editor previews the render
    /// thread executes before the GUI pass, so the preview textures are
    /// rendered and layout-transitioned within the same submission that
    /// samples them.
    #[cfg(feature = "editor")]
    pub crusty_previews: Vec<PreviewPass>,

    /// Image views to register as crusty native textures, keyed by an
    /// arbitrary string; ids come back via
    /// [`RenderEvent::CrustyNativeRegistered`].
    #[cfg(feature = "editor")]
    pub crusty_native_registrations: Vec<(String, Arc<ImageView>)>,

    /// Re-point an already-registered crusty native texture at a new image
    /// view (preview texture resized).
    #[cfg(feature = "editor")]
    pub crusty_native_updates: Vec<(crusty_gui::paint::TextureId, Arc<ImageView>)>,

    /// Crusty native textures to drop (mesh editor closed) so the registry
    /// doesn't pin dead render targets.
    #[cfg(feature = "editor")]
    pub crusty_native_removals: Vec<crusty_gui::paint::TextureId>,

    /// Send this frame's viewport back, as [`RenderEvent::ViewportPicture`].
    #[cfg(feature = "editor")]
    pub viewport_picture: Option<ViewportPicture>,

    // Render config
    pub render_mode: RenderMode,
    pub window_dimensions: [u32; 2],
    #[cfg(feature = "editor")]
    pub viewport_dimensions: Option<[u32; 2]>,

    // Frame metadata
    pub frame_number: u64,
}

/// A recorded preview render, with the meshes it draws: whoever submits it
/// keeps both until the GPU is done.
#[cfg(feature = "editor")]
#[derive(Clone)]
pub struct PreviewPass {
    pub commands: Arc<vulkano::command_buffer::PrimaryAutoCommandBuffer>,
    pub meshes: Vec<Arc<crate::engine::rendering::rendering_3d::MeshGeometry>>,
}

/// RGBA8 pixels for a texture the render thread uploads to the GPU and
/// registers with the crusty renderer (asset-browser thumbnails).
#[cfg(feature = "editor")]
pub struct CrustyTextureUpload {
    pub id: crate::engine::assets::AssetId,
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// What one finished headless frame produced (see `RenderOutput::Offscreen`).
pub struct FrameOutput {
    pub counters: crate::engine::rendering::counters::RenderCounters,
    /// The triangles that the GPU drew for each view, the camera first, if the frame's
    /// culling was checked. Not among the counters: another GPU may round otherwise.
    pub drawn_triangles: Vec<u64>,
    /// What the frame cost, in a run that asked for it.
    pub timings: Option<crate::engine::rendering::gpu_timer::FrameTimings>,
    /// The frame's pixels, when it was one of the frames to capture.
    pub capture: Option<CapturedFrame>,
}

/// A frame read back from the offscreen target, as RGBA8 rows from the top.
pub struct CapturedFrame {
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
}

/// A frame's viewport, asked for as the picture of a scene. Comes back as it
/// was sent, with the pixels.
#[cfg(feature = "editor")]
#[derive(Debug, Clone, PartialEq)]
pub struct ViewportPicture {
    /// The scene's key among the pictures.
    pub scene: String,
    /// When that frame was made.
    pub at: std::time::SystemTime,
}

/// Events sent from the render thread back to the main thread.
pub enum RenderEvent {
    RenderThreadReady {
        /// For the `MaterialStore`.
        material_layout: Arc<DescriptorSetLayout>,
        /// What the thread draws with, where the editor puts a pipeline whose
        /// shader has changed.
        #[cfg(feature = "editor")]
        pipelines: Arc<PipelineRegistry>,
        #[cfg(feature = "editor")]
        viewport_texture: Option<Arc<ImageView>>,
        /// Hierarchy icon set uploaded by the render thread: SVG file stem
        /// → crusty texture id, for the crusty layout pass on the main
        /// thread. Empty when the crusty renderer is disabled.
        #[cfg(feature = "editor")]
        crusty_icons: std::collections::HashMap<String, crusty_gui::paint::TextureId>,
        /// Crusty texture id the render thread registered for the viewport
        /// render target. Stays valid across resizes (the render thread
        /// re-points it at the new image view).
        #[cfg(feature = "editor")]
        crusty_viewport_texture: Option<crusty_gui::paint::TextureId>,
    },
    SwapchainRecreated {
        dimensions: [u32; 2],
    },
    RenderError {
        message: String,
    },
    /// Headless only: the GPU has finished this frame.
    FrameFinished {
        frame_number: u64,
        /// The error says why the frame did not render.
        result: Result<FrameOutput, String>,
    },
    /// Asset id → crusty texture id for uploads the render thread finished.
    #[cfg(feature = "editor")]
    CrustyTexturesRegistered(Vec<(crate::engine::assets::AssetId, crusty_gui::paint::TextureId)>),
    /// Key → crusty texture id for native image views the render thread
    /// registered from [`FramePacket::crusty_native_registrations`].
    #[cfg(feature = "editor")]
    CrustyNativeRegistered(Vec<(String, crusty_gui::paint::TextureId)>),
    /// What [`FramePacket::viewport_picture`] asked for.
    #[cfg(feature = "editor")]
    ViewportPicture(ViewportPicture, CapturedFrame),
}

impl FramePacket {
    /// Build a standalone-mode frame packet from prepared render data.
    #[allow(clippy::too_many_arguments)]
    pub fn build_standalone(
        meshes: Vec<DrawnMesh>,
        materials: Arc<MaterialTable>,
        light_data: SceneLight,
        camera: CameraView,
        grid_visible: bool,
        debug_draw: DebugDrawData,
        window_dimensions: [u32; 2],
        frame_number: u64,
        plankton_emitters: Vec<PlanktonEmitterFrameData>,
    ) -> Self {
        Self {
            meshes,
            props: None,
            paint: None,
            cull_check: None,
            materials,
            light_data,
            sky: None,
            local_lights: Vec::new(),
            every_light: false,
            probes: None,
            camera,
            shot: Shot::default(),
            wireframe: false,
            grid_visible,
            debug_draw,
            post_processing: PostProcessingSettings::default(),
            shadows: ShadowSettings::default(),
            debug_view: DebugView::None,
            outline: Outline::default(),
            plankton_emitters,
            palette: None,
            #[cfg(any(feature = "editor", feature = "hud"))]
            crusty_paint: None,
            #[cfg(feature = "editor")]
            crusty_texture_uploads: Vec::new(),
            #[cfg(feature = "editor")]
            crusty_previews: Vec::new(),
            #[cfg(feature = "editor")]
            crusty_native_registrations: Vec::new(),
            #[cfg(feature = "editor")]
            crusty_native_updates: Vec::new(),
            #[cfg(feature = "editor")]
            crusty_native_removals: Vec::new(),
            #[cfg(feature = "editor")]
            viewport_picture: None,
            render_mode: RenderMode::Standalone,
            window_dimensions,
            #[cfg(feature = "editor")]
            viewport_dimensions: None,
            frame_number,
        }
    }

    /// Build an editor-mode frame packet from prepared render data.
    #[cfg(feature = "editor")]
    #[allow(clippy::too_many_arguments)]
    pub fn build_editor(
        meshes: Vec<DrawnMesh>,
        materials: Arc<MaterialTable>,
        light_data: SceneLight,
        camera: CameraView,
        grid_visible: bool,
        debug_draw: DebugDrawData,
        window_dimensions: [u32; 2],
        viewport_dimensions: Option<[u32; 2]>,
        frame_number: u64,
        plankton_emitters: Vec<PlanktonEmitterFrameData>,
    ) -> Self {
        Self {
            meshes,
            props: None,
            paint: None,
            cull_check: None,
            materials,
            light_data,
            sky: None,
            local_lights: Vec::new(),
            every_light: false,
            probes: None,
            camera,
            shot: Shot::default(),
            wireframe: false,
            grid_visible,
            debug_draw,
            post_processing: PostProcessingSettings::default(),
            shadows: ShadowSettings::default(),
            debug_view: DebugView::None,
            outline: Outline::default(),
            plankton_emitters,
            palette: None,
            crusty_paint: None,
            crusty_texture_uploads: Vec::new(),
            crusty_previews: Vec::new(),
            crusty_native_registrations: Vec::new(),
            crusty_native_updates: Vec::new(),
            crusty_native_removals: Vec::new(),
            #[cfg(feature = "editor")]
            viewport_picture: None,
            render_mode: RenderMode::Editor,
            window_dimensions,
            viewport_dimensions,
            frame_number,
        }
    }

    pub fn is_wireframe(&self) -> bool {
        self.wireframe
    }

    /// Draw the meshes as plain lines: no light and no effect changes them. For a packet
    /// that has all its lights: it takes them away.
    #[cfg(feature = "editor")]
    pub fn show_wireframe(&mut self) {
        self.wireframe = true;
        self.light_data.directional_light_intensity = 0.0;
        self.light_data.ambient_above = [0.0; 3];
        self.light_data.ambient_below = [0.0; 3];
        self.light_data.shadow_enabled = 0.0;
        self.sky = None;
        self.local_lights.clear();
        self.post_processing = PostProcessingSettings {
            bloom_enabled: false,
            ssao_enabled: false,
            ..Default::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send<T: Send>() {}

    #[test]
    fn test_frame_packet_is_send() {
        assert_send::<FramePacket>();
    }

    #[test]
    fn test_render_event_is_send() {
        assert_send::<RenderEvent>();
    }
}
