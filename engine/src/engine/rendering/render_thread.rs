//! Dedicated render thread with crossbeam channels.
//!
//! The render thread receives `FramePacket`s from the main thread via
//! a bounded(1) channel, and sends `RenderEvent`s back via a bounded(4)
//! response channel. The thread creates its own `DeferredRenderer` during
//! initialization to validate GPU object construction off the main thread.

use crate::engine::rendering::common::gpu_context::{GpuContext, InFlight, Presents};
use crate::engine::rendering::common::readback::read_back;
use crate::engine::rendering::counters::RenderCounters;
use crate::engine::rendering::error::RenderError;
use crate::engine::rendering::frame_packet::{
    CapturedFrame, FrameOutput, FramePacket, RenderEvent, RenderMode,
};
use crate::engine::rendering::gpu_timer::{FrameTimings, GpuTimer};
use crate::engine::rendering::render_target::RenderTarget;
use crate::engine::rendering::rendering_3d::deferred::supersample;
use crate::engine::rendering::rendering_3d::{
    CullCheck, DebugView, DeferredRenderer, Drawing, PaletteRingSync, RecordedFrame, CAMERA_VIEW,
    FIRST_CASCADE_VIEW,
};
use crossbeam_channel::{bounded, unbounded, Receiver, Sender};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use vulkano::image::{Image, ImageCreateInfo, ImageType, ImageUsage};
use vulkano::memory::allocator::AllocationCreateInfo;
use vulkano::swapchain::{acquire_next_image, Surface, Swapchain, SwapchainPresentInfo};
use vulkano::sync::GpuFuture;
use vulkano::{Validated, VulkanError};

/// Swapchain data transferred from the main thread to the render thread.
pub struct SwapchainTransfer {
    pub surface: Arc<Surface>,
    pub swapchain: Arc<Swapchain>,
    pub images: Vec<Arc<Image>>,
}

impl From<&crate::engine::rendering::common::renderer::SwapchainState> for SwapchainTransfer {
    fn from(state: &crate::engine::rendering::common::renderer::SwapchainState) -> Self {
        Self {
            surface: state.surface.clone(),
            swapchain: state.swapchain.clone(),
            images: state.images.clone(),
        }
    }
}

/// Headless output: frames go to an image of `size` instead of a swapchain.
/// The render thread then answers every packet with
/// [`RenderEvent::FrameFinished`] once the GPU is done with it, so the main
/// thread can run in step (see [`RenderThread::wait_frame_finished`]).
pub struct OffscreenConfig {
    pub size: [u32; 2],
    /// Frames whose pixels are read back into `FrameFinished`.
    pub capture_frames: Vec<u64>,
    /// Draw those frames as the reference for anti-aliasing: the mean of
    /// many drawings (`rendering_3d::deferred::supersample`). Of a game frame.
    pub supersample: bool,
    /// Draw no frame with anti-aliasing, whatever its settings say.
    pub no_anti_aliasing: bool,
    /// `PostProcessingSettings::render_scale_percent`, whatever the preset says.
    pub render_scale_percent: Option<u32>,
    /// Time every frame's passes and send them with `FrameFinished`. Only a
    /// game frame can be timed; an editor frame then fails.
    pub timings: bool,
}

/// Where finished frames go.
pub enum RenderOutput {
    Swapchain(SwapchainTransfer),
    Offscreen(OffscreenConfig),
}

/// Configuration for spawning the render thread.
pub struct RenderThreadConfig {
    pub gpu_context: Arc<GpuContext>,
    pub render_mode: RenderMode,
    pub initial_dimensions: [u32; 2],
    pub output: RenderOutput,
    /// Palette-ring release handshake shared with the main thread's
    /// `SkinningBackend` (Task 41.5 P1). The render thread marks a frame's
    /// ring slot reusable once that frame's fence is reclaimed.
    pub palette_sync: Arc<PaletteRingSync>,
    #[cfg(feature = "editor")]
    pub viewport_dimensions: Option<[u32; 2]>,
    /// Glyph shaper/atlas shared with the main thread's `CrustyGui`
    /// (Phase 16). `None` disables the crusty render pass.
    #[cfg(any(feature = "editor", feature = "hud"))]
    pub crusty_text: Option<crate::engine::gui::crusty::SharedTextRenderer>,
}

/// What the render thread has done, and what went wrong on it.
///
/// The thread reports a failure with `log::error!`, which nothing shows
/// (no logger is installed), and most failures never reach the main thread
/// as an event. This is how a run that nobody watches (`--smoke`) hears of
/// them, and how it knows that frames are still reaching the window.
#[derive(Default)]
pub struct RenderHealth {
    presented: AtomicU64,
    first_fault: Mutex<Option<String>>,
}

impl RenderHealth {
    /// Frames handed to the swapchain so far.
    pub fn frames_presented(&self) -> u64 {
        self.presented.load(Ordering::Relaxed)
    }

    /// The first failure the thread reported, if any.
    pub fn first_fault(&self) -> Option<String> {
        self.first_fault.lock().ok()?.clone()
    }

    fn count_presented(&self) {
        self.presented.fetch_add(1, Ordering::Relaxed);
    }

    fn record_fault(&self, message: String) {
        if let Ok(mut first) = self.first_fault.lock() {
            first.get_or_insert(message);
        }
    }
}

/// `log::error!` that [`RenderHealth`] keeps the first of.
macro_rules! fault {
    ($health:expr, $($arg:tt)*) => {{
        let message = format!($($arg)*);
        log::error!("{message}");
        $health.record_fault(message);
    }};
}

/// Handle to the render thread, held by the main thread.
pub struct RenderThread {
    sender: Sender<FramePacket>,
    response_receiver: Receiver<RenderEvent>,
    health: Arc<RenderHealth>,
    /// Events that arrived while waiting for a `FrameFinished`.
    held_events: std::cell::RefCell<Vec<RenderEvent>>,
    join_handle: Option<JoinHandle<()>>,
}

impl RenderThread {
    /// Spawn the render thread with the given configuration.
    pub fn spawn(config: RenderThreadConfig) -> Self {
        // Depth of 2 matches the 2-slot GPU fence ring — lets the main thread
        // prepare frame N+1 while the render thread is still processing frame N,
        // so CPU work on both threads pipelines cleanly. Depth of 1 forces them
        // to alternate and adds a full ping-pong of sync overhead per frame.
        let (packet_tx, packet_rx) = bounded::<FramePacket>(2);
        // Without a limit: the main thread waits for the render thread when the
        // rings are full, and reads no events then. If the render thread could
        // wait for it too, both would stand still.
        let (response_tx, response_rx) = unbounded::<RenderEvent>();

        let health = Arc::new(RenderHealth::default());
        let thread_health = health.clone();
        let join_handle = thread::Builder::new()
            .name("renderer".into())
            .spawn(move || {
                // Also when it panics: the main thread waits for the ring.
                let _stop = StopRing(config.palette_sync.clone());
                Self::thread_entry(config, packet_rx, response_tx, &thread_health);
            })
            .expect("failed to spawn render thread");

        Self {
            sender: packet_tx,
            response_receiver: response_rx,
            health,
            held_events: Default::default(),
            join_handle: Some(join_handle),
        }
    }

    fn thread_entry(
        config: RenderThreadConfig,
        receiver: Receiver<FramePacket>,
        response: Sender<RenderEvent>,
        health: &RenderHealth,
    ) {
        let gpu = &config.gpu_context;
        let [w, h] = config.initial_dimensions;

        let mut deferred_renderer = match DeferredRenderer::new(
            gpu.device.clone(),
            gpu.queue.clone(),
            gpu.memory_allocator.clone(),
            gpu.command_buffer_allocator.clone(),
            gpu.descriptor_set_allocator.clone(),
            w.max(1),
            h.max(1),
        ) {
            Ok(dr) => {
                log::info!("render_thread: DeferredRenderer created successfully");
                dr
            }
            Err(e) => {
                fault!(
                    health,
                    "render_thread: failed to create DeferredRenderer: {}",
                    e
                );
                let _ = response.send(RenderEvent::RenderError {
                    message: format!("DeferredRenderer creation failed: {}", e),
                });
                return;
            }
        };

        let mut timer = match &config.output {
            RenderOutput::Offscreen(off) if off.timings => match GpuTimer::new(&gpu.queue) {
                Ok(timer) => Some(timer),
                Err(e) => {
                    fault!(health, "render_thread: no GPU timings: {e}");
                    let _ = response.send(RenderEvent::RenderError {
                        message: format!("no GPU timings: {e}"),
                    });
                    return;
                }
            },
            _ => None,
        };

        let mut output = match config.output {
            RenderOutput::Swapchain(transfer) => Target::Swapchain(transfer),
            // Same format as a swapchain image, so every pass and the UI
            // render into it unchanged. SAMPLED because the composite pass
            // leaves its target in ShaderReadOnlyOptimal; TRANSFER_SRC for
            // the readback.
            RenderOutput::Offscreen(off) => match Image::new(
                gpu.memory_allocator.clone(),
                ImageCreateInfo {
                    image_type: ImageType::Dim2d,
                    format: OFFSCREEN_FORMAT,
                    extent: [off.size[0].max(1), off.size[1].max(1), 1],
                    usage: ImageUsage::COLOR_ATTACHMENT
                        | ImageUsage::SAMPLED
                        | ImageUsage::TRANSFER_SRC,
                    ..Default::default()
                },
                AllocationCreateInfo::default(),
            ) {
                Ok(image) => Target::Offscreen {
                    image,
                    capture_frames: off.capture_frames,
                    supersample: off.supersample,
                    no_anti_aliasing: off.no_anti_aliasing,
                    render_scale_percent: off.render_scale_percent,
                },
                Err(e) => {
                    fault!(
                        health,
                        "render_thread: offscreen target creation failed: {e}"
                    );
                    let _ = response.send(RenderEvent::RenderError {
                        message: format!("offscreen target creation failed: {}", e),
                    });
                    return;
                }
            },
        };
        // 3-slot fence ring. Why 3 and not 2: Vulkano's `FenceSignalFuture::Drop`
        // blocks on `fence.wait(None)` if the fence isn't signaled yet. On Windows
        // with DWM, the present fence only signals after the image has been through
        // the compositor (~2–3 vblanks delayed), so with a 2-slot ring we'd drop
        // each fence ~12ms after submission and still block for a few ms waiting on
        // it. 3 slots gives us ~18ms of head-start — fence is always signaled by
        // the time we drop it, so Drop is an instant no-op.
        //
        // Slot index = `frame_number % 3`. Each entry carries the
        // packet of the submitted frame; reclaiming a slot's fence
        // publishes that frame as done (`palette_sync`), which releases its
        // palette ring region. That ring has more regions than this one has
        // slots (`PALETTE_RING_REGIONS`), because this reclaim is lazy: frame
        // N-3's fence is taken here, at the start of frame N.
        let mut fence_slots: [Option<InFlight<FramePacket>>; 3] = [None, None, None];
        let mut presents = Presents::default();
        let mut needs_recreate = false;
        let palette_sync = config.palette_sync.clone();

        #[cfg(feature = "editor")]
        let mut viewport_texture = {
            let vp_dims = config.viewport_dimensions.unwrap_or([800, 600]);
            match crate::engine::editor::ViewportTexture::new(
                gpu.device.clone(),
                gpu.memory_allocator.clone(),
                vp_dims[0].max(1),
                vp_dims[1].max(1),
            ) {
                Ok(vt) => {
                    log::info!(
                        "render_thread: viewport texture created ({}x{})",
                        vp_dims[0],
                        vp_dims[1]
                    );
                    if let Err(e) =
                        vt.clear(gpu.queue.clone(), gpu.command_buffer_allocator.clone())
                    {
                        log::warn!("render_thread: viewport texture clear failed: {}", e);
                    }
                    Some(vt)
                }
                Err(e) => {
                    log::warn!("render_thread: viewport texture creation failed: {}", e);
                    None
                }
            }
        };

        #[cfg(any(feature = "editor", feature = "hud"))]
        let sc_format = match &output {
            Target::Swapchain(transfer) => transfer.swapchain.image_format(),
            Target::Offscreen { .. } => OFFSCREEN_FORMAT,
        };

        #[cfg(any(feature = "editor", feature = "hud"))]
        let mut crusty_renderer = config.crusty_text.clone().map(|text| {
            log::info!("render_thread: CrustyRenderer created");
            crate::engine::gui::crusty::CrustyRenderer::new(
                gpu.device.clone(),
                gpu.queue.clone(),
                gpu.memory_allocator.clone(),
                sc_format,
                text,
            )
        });

        #[cfg(feature = "editor")]
        let crusty_icons = crusty_renderer
            .as_mut()
            .map(|r| {
                r.load_editor_icons(
                    gpu.queue.clone(),
                    gpu.memory_allocator.clone(),
                    gpu.command_buffer_allocator.clone(),
                )
            })
            .unwrap_or_default();

        // Crusty draws the viewport image through its own texture registry;
        // register once, re-point the id on every resize below.
        #[cfg(feature = "editor")]
        let crusty_viewport_texture = crusty_renderer.as_mut().and_then(|r| {
            viewport_texture
                .as_ref()
                .map(|vt| r.register_native_texture(vt.image_view()))
        });

        let ready_event = RenderEvent::RenderThreadReady {
            material_layout: deferred_renderer.material_layout(),
            #[cfg(feature = "editor")]
            pipelines: deferred_renderer.pipelines().clone(),
            #[cfg(feature = "editor")]
            viewport_texture: viewport_texture.as_ref().map(|vt| vt.image_view()),
            #[cfg(feature = "editor")]
            crusty_icons,
            #[cfg(feature = "editor")]
            crusty_viewport_texture,
        };
        if response.send(ready_event).is_err() {
            return;
        }

        loop {
            // Headless: answers the packet when it drops, whichever path the
            // frame takes, so the waiting main thread always wakes. Declared
            // before the packet so it drops after it: by the time the main
            // thread hears the frame is finished, the packet's resources and
            // its palette slot are released.
            let mut ack = FrameAck {
                response: None,
                frame_number: 0,
                counters: Default::default(),
                drawn_triangles: Vec::new(),
                timings: None,
                capture: None,
                error: None,
            };
            // Do NOT scope the blocking recv() — the idle wait would show up as work time
            // in the profiler (e.g. a scope stretching from 0ms through the whole frame).
            let mut packet = match receiver.recv() {
                Ok(p) => p,
                Err(_) => {
                    log::info!("render_thread: channel disconnected, shutting down");
                    break;
                }
            };
            // Whatever becomes of the packet.
            let palette = packet.palette.as_ref();
            deferred_renderer.begin_frame(packet.frame_number, packet.shot, palette);
            // For `record_ms`. An offscreen frame waits for nothing before it is
            // submitted: no image to acquire, no fence of an older frame.
            let received = std::time::Instant::now();
            ack.response = matches!(output, Target::Offscreen { .. }).then_some(&response);
            ack.frame_number = packet.frame_number;
            crate::profile_scope!("render_frame");
            #[cfg(feature = "editor")]
            let is_editor = packet.render_mode == RenderMode::Editor;
            #[cfg(not(feature = "editor"))]
            let is_editor = false;

            log::trace!("render_thread: received frame {}", packet.frame_number);

            // Upload requested crusty textures (thumbnails) before any early
            // `continue` below can drop the packet — the main-thread cache
            // marks them in-flight and waits for the registered event.
            #[cfg(feature = "editor")]
            if let Some(ref mut cr) = crusty_renderer {
                if !packet.crusty_texture_uploads.is_empty() {
                    let mut registered = Vec::new();
                    for up in &packet.crusty_texture_uploads {
                        match cr.upload_rgba_texture(
                            gpu.queue.clone(),
                            gpu.memory_allocator.clone(),
                            gpu.command_buffer_allocator.clone(),
                            &up.rgba,
                            up.width,
                            up.height,
                        ) {
                            Ok(id) => registered.push((up.id, id)),
                            Err(e) => {
                                log::warn!("render_thread: crusty texture upload failed: {e}")
                            }
                        }
                    }
                    if !registered.is_empty() {
                        let _ = response.send(RenderEvent::CrustyTexturesRegistered(registered));
                    }
                }
                if !packet.crusty_native_registrations.is_empty() {
                    let registered: Vec<_> = packet
                        .crusty_native_registrations
                        .iter()
                        .map(|(key, view)| (key.clone(), cr.register_native_texture(view.clone())))
                        .collect();
                    let _ = response.send(RenderEvent::CrustyNativeRegistered(registered));
                }
                for (id, view) in &packet.crusty_native_updates {
                    cr.update_native_texture(*id, view.clone());
                }
                for id in &packet.crusty_native_removals {
                    cr.remove_native_texture(*id);
                }
            }

            // Reclaim this frame's fence slot (3 slots, round-robin on
            // frame_number). `wait` blocks until the fence signals, so
            // afterwards the frame that last used this
            // slot — and its palette ring region — is provably finished.
            let slot = (packet.frame_number % 3) as usize;
            if let Some(done) = fence_slots[slot].take() {
                // In practice an error is a lost device, on which nothing runs.
                if let Err(e) = done.wait(None) {
                    fault!(health, "render_thread: waiting for a frame failed: {e:?}");
                }
                palette_sync.mark_done(slot, done.held().frame_number);
            }
            // Until a fence is stored for this frame, the guard guarantees the
            // ring slot is released even when the packet is consumed without
            // GPU work (no swapchain, recreate, acquire failure, render error).
            // Declared after the packet, so dropped before it: when it has to
            // wait for the GPU, the packet's meshes are still held.
            let mut palette_guard =
                PaletteSlotGuard::new(&palette_sync, &gpu.device, slot, packet.frame_number);

            // The frame may draw all that its packet holds. Before the image is
            // acquired: one that is not presented is lost to the swapchain.
            if let Err(e) = gpu.upload() {
                fault!(health, "render_thread: upload failed: {e}");
                ack.fail(format!("upload failed: {e}"));
                continue;
            }

            // `present_to` is `None` for the offscreen target.
            type Output = (
                Option<(Arc<Swapchain>, u32)>,
                Arc<Image>,
                Box<dyn GpuFuture>,
            );
            let (present_to, target_image, acquire_future): Output = match &mut output {
                Target::Offscreen { image, .. } => (
                    None,
                    image.clone(),
                    vulkano::sync::now(gpu.device.clone()).boxed(),
                ),
                Target::Swapchain(transfer) => {
                    needs_recreate |= outgrown(
                        transfer.swapchain.image_extent(),
                        packet.window_dimensions,
                        || crate::engine::core::swapchain::window_extent(&transfer.surface),
                    );
                    // Handle swapchain recreation
                    if needs_recreate {
                        match crate::engine::core::swapchain::recreate_swapchain(
                            gpu.device.clone(),
                            transfer.surface.clone(),
                            transfer.swapchain.clone(),
                        ) {
                            Ok((new_sc, new_imgs)) => {
                                if new_imgs.is_empty() {
                                    needs_recreate = false;
                                    continue;
                                }
                                let dims = new_sc.image_extent();
                                transfer.swapchain = new_sc;
                                transfer.images = new_imgs;
                                deferred_renderer.clear_framebuffer_cache();
                                #[cfg(any(feature = "editor", feature = "hud"))]
                                if let Some(ref mut cr) = crusty_renderer {
                                    cr.clear_framebuffer_cache();
                                }
                                needs_recreate = false;

                                // The editor's 3D view has a size of its own, below.
                                if !is_editor && dims[0] > 0 && dims[1] > 0 {
                                    if let Err(e) = deferred_renderer.resize(dims[0], dims[1]) {
                                        fault!(health, "render_thread: resize failed: {}", e);
                                        let _ = response.send(RenderEvent::RenderError {
                                            message: format!(
                                                "deferred resize to {}x{} failed: {}",
                                                dims[0], dims[1], e
                                            ),
                                        });
                                    }
                                }

                                let _ = response
                                    .send(RenderEvent::SwapchainRecreated { dimensions: dims });
                            }
                            Err(e) => {
                                fault!(health, "render_thread: swapchain recreation failed: {}", e);
                                needs_recreate = false;
                                continue;
                            }
                        }
                        continue;
                    }

                    // Acquire swapchain image
                    {
                        crate::profile_scope!("acquire_image");
                        // With a timeout: the main thread waits for this frame's
                        // ring slot without one (`PaletteRingSync::wait_done`),
                        // and a hidden window can hold the acquire for as long
                        // as it is hidden. Past it, the frame is skipped and its
                        // slot released by the guard.
                        let timeout = Some(std::time::Duration::from_millis(500));
                        match acquire_next_image(transfer.swapchain.clone(), timeout) {
                            Ok((idx, suboptimal, future)) => {
                                if suboptimal {
                                    needs_recreate = true;
                                }
                                (
                                    Some((transfer.swapchain.clone(), idx)),
                                    transfer.images[idx as usize].clone(),
                                    future.boxed(),
                                )
                            }
                            Err(e) => match e {
                                Validated::Error(VulkanError::OutOfDate) => {
                                    needs_recreate = true;
                                    continue;
                                }
                                Validated::Error(VulkanError::Timeout) => continue,
                                _ => {
                                    fault!(health, "render_thread: acquire failed: {:?}", e);
                                    continue;
                                }
                            },
                        }
                    }
                }
            };

            // Handle viewport texture resize (editor only)
            #[cfg(feature = "editor")]
            if let (Some(ref mut vt), Some(vp_dims)) =
                (&mut viewport_texture, packet.viewport_dimensions)
            {
                let [vp_w, vp_h] = vp_dims;
                if vp_w > 0 && vp_h > 0 && (vp_w != vt.width() || vp_h != vt.height()) {
                    match vt.resize(vp_w, vp_h) {
                        Ok(true) => {
                            log::info!(
                                "render_thread: viewport texture resized to {}x{}",
                                vp_w,
                                vp_h
                            );
                            if let Err(e) =
                                vt.clear(gpu.queue.clone(), gpu.command_buffer_allocator.clone())
                            {
                                log::warn!("render_thread: viewport texture clear failed: {}", e);
                            }
                            if let (Some(cr), Some(id)) =
                                (crusty_renderer.as_mut(), crusty_viewport_texture)
                            {
                                cr.update_native_texture(id, vt.image_view());
                            }
                        }
                        Ok(false) => {}
                        Err(e) => {
                            fault!(health, "render_thread: viewport resize failed: {}", e);
                        }
                    }
                }
            }
            // Asked for each frame, and not only when the texture changes: a frame of
            // the whole window has the renderer at the window's size.
            #[cfg(feature = "editor")]
            if let (true, Some(vt)) = (is_editor, &viewport_texture) {
                let (width, height) = (vt.width(), vt.height());
                if let Err(e) = deferred_renderer.resize(width, height) {
                    fault!(health, "render_thread: deferred resize failed: {}", e);
                    let _ = response.send(RenderEvent::RenderError {
                        message: format!("deferred resize to {width}x{height} failed: {e}"),
                    });
                }
            }

            // Its UI and previews have no marks: the times would look complete.
            if is_editor && timer.is_some() {
                ack.fail("an editor frame cannot be timed".into());
                continue;
            }

            let supersample = matches!(
                &output,
                Target::Offscreen { supersample: true, capture_frames, .. }
                    if capture_frames.contains(&packet.frame_number)
            );
            if let Target::Offscreen {
                no_anti_aliasing: true,
                ..
            } = output
            {
                packet.post_processing.anti_aliasing = false;
            }
            if let Target::Offscreen {
                render_scale_percent: Some(percent),
                ..
            } = output
            {
                packet.post_processing.render_scale_percent = percent;
            }
            // A timer has marks for one drawing, and there is no mean of the others.
            if supersample && (is_editor || timer.is_some() || packet.debug_view != DebugView::None)
            {
                ack.fail("only the untimed picture of a game frame can be supersampled".into());
                continue;
            }

            // Submitted first, so recorded first: it empties the timer.
            let timer_start = match timer.as_mut().map(|timer| timer.start(gpu)).transpose() {
                Ok(start) => start,
                Err(e) => {
                    // Not drawn: reading the marks back would wait for one
                    // that was never written.
                    ack.fail(format!("timing the frame failed: {e}"));
                    continue;
                }
            };
            if is_editor {
                #[cfg(feature = "editor")]
                {
                    // Editor mode: render deferred to viewport texture, then the UI to swapchain
                    let deferred = if let Some(ref vt) = viewport_texture {
                        crate::profile_scope!("record_deferred");
                        let render_target = RenderTarget::Texture { image: vt.image() };
                        match deferred_renderer.render(
                            &packet.meshes,
                            packet.props.as_ref(),
                            packet.paint.as_ref(),
                            &packet.materials,
                            &packet.light_data,
                            packet.sky.as_ref(),
                            packet.probes.as_deref(),
                            &packet.local_lights,
                            packet.every_light,
                            render_target,
                            packet.is_wireframe(),
                            packet.grid_visible,
                            &packet.camera,
                            &packet.debug_draw,
                            &packet.post_processing,
                            &packet.shadows,
                            packet.debug_view,
                            &packet.outline,
                            &packet.plankton_emitters,
                            packet.palette.as_ref(),
                            Drawing::default(),
                            None,
                        ) {
                            Ok(frame) => Some(frame),
                            Err(e) => {
                                fault!(health, "render_thread: deferred render error: {}", e);
                                ack.fail(format!("deferred render failed: {}", e));
                                let _ = response.send(RenderEvent::RenderError {
                                    message: format!("deferred render failed: {}", e),
                                });
                                None
                            }
                        }
                    } else {
                        None
                    };

                    // crusty-gui pass composits over the deferred output — the
                    // editor's sole UI pass now that the old runtime is out.
                    let crusty_cb = if let (Some(ref mut crusty_r), Some(paint)) =
                        (&mut crusty_renderer, packet.crusty_paint.as_deref())
                    {
                        crate::profile_scope!("record_crusty");
                        // A swapchain image is fully covered by the dock; the
                        // offscreen image starts undefined, so clear it.
                        let clear = present_to.is_none().then_some([0.0, 0.0, 0.0, 1.0]);
                        match crusty_r.render(target_image.clone(), paint, None, clear) {
                            Ok(cb) => cb,
                            Err(e) => {
                                fault!(health, "render_thread: crusty render error: {}", e);
                                ack.fail(format!("UI render failed: {}", e));
                                None
                            }
                        }
                    } else {
                        None
                    };

                    // Chain and submit whatever command buffers we have.
                    // Deferred-only frames (no UI pass) don't present.
                    let mut ui_cbs: Vec<Arc<vulkano::command_buffer::PrimaryAutoCommandBuffer>> =
                        Vec::new();
                    if let Some(cb) = crusty_cb {
                        ui_cbs.push(cb);
                    }

                    let submit_result = if ui_cbs.is_empty() {
                        log::trace!("render_thread: editor frame with no UI command buffers");
                        // With a window this frame is just not presented;
                        // a headless capture of it would be stale pixels.
                        ack.fail("the editor produced no UI pass".into());
                        None
                    } else {
                        let mut cbs: Vec<_> = deferred.iter().map(|d| d.commands.clone()).collect();
                        // Mesh-editor preview passes must execute before the
                        // GUI pass that samples their render targets.
                        #[cfg(feature = "editor")]
                        cbs.extend(packet.crusty_previews.iter().map(|p| p.commands.clone()));
                        cbs.extend(ui_cbs);

                        let mut future: Option<Box<dyn GpuFuture>> = Some(acquire_future);
                        for cb in cbs {
                            match future.take().unwrap().then_execute(gpu.queue.clone(), cb) {
                                Ok(f) => future = Some(f.boxed()),
                                Err(e) => {
                                    fault!(health, "render_thread: editor execute error: {:?}", e);
                                    ack.fail(format!("execute failed: {:?}", e));
                                    break;
                                }
                            }
                        }

                        let Some((swapchain, image_index)) = present_to else {
                            ack.finish_offscreen(
                                gpu,
                                future,
                                &output,
                                deferred_renderer.render_counters(),
                                deferred.as_ref(),
                                &packet,
                                None,
                                received,
                            );
                            if deferred.is_some() && ack.error.is_none() {
                                deferred_renderer.frame_submitted();
                            }
                            continue;
                        };
                        let submit_guard =
                            crate::engine::rendering::common::gpu_context::lock_queue_submit();
                        if let Some(future) = future {
                            if let Err(e) = future.flush() {
                                fault!(health, "render_thread: editor flush failed: {:?}", e);
                                unsafe { future.signal_finished() };
                                None
                            } else {
                                palette_guard.set_gpu_flushed();
                                if deferred.is_some() {
                                    deferred_renderer.frame_submitted();
                                }
                                unsafe { future.signal_finished() };
                                match presents.present(
                                    &submit_guard,
                                    future,
                                    gpu.queue.clone(),
                                    SwapchainPresentInfo::swapchain_image_index(
                                        swapchain,
                                        image_index,
                                    ),
                                ) {
                                    Ok(fence) => {
                                        health.count_presented();
                                        Some(fence)
                                    }
                                    Err(Validated::Error(VulkanError::OutOfDate)) => {
                                        needs_recreate = true;
                                        None
                                    }
                                    Err(e) => {
                                        fault!(
                                            health,
                                            "render_thread: editor present error: {:?}",
                                            e
                                        );
                                        None
                                    }
                                }
                            }
                        } else {
                            None
                        }
                    };

                    if let Some(fence) = submit_result {
                        let frame = InFlight::new(fence, packet);
                        let picture = &frame.held().viewport_picture;
                        let drawn = viewport_texture.as_ref().filter(|_| deferred.is_some());
                        if let (Some(picture), Some(vt)) = (picture, drawn) {
                            // Now: the next frame draws over it. And not before
                            // this one is drawn: nothing else orders the copy
                            // after it.
                            let pixels = frame.wait(None).map_err(Into::into);
                            match pixels.and_then(|()| read_back_rgba(gpu, &vt.image())) {
                                Ok(pixels) => {
                                    let event =
                                        RenderEvent::ViewportPicture(picture.clone(), pixels);
                                    let _ = response.send(event);
                                }
                                Err(e) => eprintln!("reading the viewport back failed: {e}"),
                            }
                        }
                        fence_slots[slot] = Some(frame);
                        palette_guard.disarm();
                    }
                }
            } else {
                // Standalone mode: render deferred directly to swapchain,
                // then composite the HUD overlay (if any) on top.
                let deferred = {
                    crate::profile_scope!("record_deferred");
                    let mut draw = |drawing: Drawing| {
                        let image = target_image.clone();
                        let render_target = match present_to {
                            Some(_) => RenderTarget::Swapchain { image },
                            None => RenderTarget::Texture { image },
                        };
                        deferred_renderer.render(
                            &packet.meshes,
                            packet.props.as_ref(),
                            packet.paint.as_ref(),
                            &packet.materials,
                            &packet.light_data,
                            packet.sky.as_ref(),
                            packet.probes.as_deref(),
                            &packet.local_lights,
                            packet.every_light,
                            render_target,
                            packet.is_wireframe(),
                            packet.grid_visible,
                            &packet.camera,
                            &packet.debug_draw,
                            &packet.post_processing,
                            &packet.shadows,
                            packet.debug_view,
                            &packet.outline,
                            &packet.plankton_emitters,
                            packet.palette.as_ref(),
                            drawing,
                            timer.as_mut(),
                        )
                    };
                    let drawn = match supersample {
                        true => draw_supersampled(gpu, draw),
                        false => draw(Drawing::default()),
                    };
                    match drawn {
                        Ok(frame) => frame,
                        Err(e) => {
                            fault!(health, "render_thread: render error: {}", e);
                            ack.fail(format!("deferred render failed: {}", e));
                            let _ = response.send(RenderEvent::RenderError {
                                message: format!("deferred render failed: {}", e),
                            });
                            continue;
                        }
                    }
                };

                // HUD pass composits over the deferred output (same
                // TargetRenderer serial-execution contract as the editor:
                // one CB chain per frame).
                #[cfg(any(feature = "editor", feature = "hud"))]
                let crusty_cb = if let (Some(ref mut crusty_r), Some(paint)) =
                    (&mut crusty_renderer, packet.crusty_paint.as_deref())
                {
                    crate::profile_scope!("record_crusty");
                    let ui = crusty_r.record(target_image.clone(), paint, None, None);
                    let ui = ui.and_then(|builder| {
                        let Some(mut builder) = builder else {
                            return Ok(None);
                        };
                        // In the UI's own command buffer: vulkano does not
                        // track images through a later one that uses none.
                        if let Some(timer) = timer.as_mut() {
                            timer.mark(&mut builder, "ui")?;
                        }
                        Ok(Some(builder.build()?))
                    });
                    match ui {
                        Ok(cb) => cb,
                        Err(e) => {
                            fault!(health, "render_thread: crusty render error: {}", e);
                            ack.fail(format!("UI render failed: {}", e));
                            None
                        }
                    }
                } else {
                    None
                };

                let mut cbs = Vec::from_iter(timer_start);
                cbs.push(deferred.commands.clone());
                #[cfg(any(feature = "editor", feature = "hud"))]
                if let Some(cb) = crusty_cb {
                    cbs.push(cb);
                }

                let mut future: Option<Box<dyn GpuFuture>> = Some(acquire_future);
                for cb in cbs {
                    match future.take().unwrap().then_execute(gpu.queue.clone(), cb) {
                        Ok(f) => future = Some(f.boxed()),
                        Err(e) => {
                            fault!(health, "render_thread: execute error: {:?}", e);
                            ack.fail(format!("execute failed: {:?}", e));
                            break;
                        }
                    }
                }

                let Some((swapchain, image_index)) = present_to else {
                    ack.finish_offscreen(
                        gpu,
                        future,
                        &output,
                        deferred_renderer.render_counters(),
                        Some(&deferred),
                        &packet,
                        timer.as_ref(),
                        received,
                    );
                    if ack.error.is_none() {
                        deferred_renderer.frame_submitted();
                    }
                    continue;
                };

                // Flush + signal_finished before presenting, like the editor
                // branch: the deferred renderer reuses per-frame GPU resources
                // (G-buffer, plankton buffers) across frames, and vulkano's
                // cross-submission tracking would reject the overlap. Same-queue
                // submission order serializes execution in practice.
                let submit_guard =
                    crate::engine::rendering::common::gpu_context::lock_queue_submit();
                if let Some(future) = future {
                    if let Err(e) = future.flush() {
                        fault!(health, "render_thread: flush failed: {:?}", e);
                        unsafe { future.signal_finished() };
                    } else {
                        palette_guard.set_gpu_flushed();
                        deferred_renderer.frame_submitted();
                        unsafe { future.signal_finished() };
                        match presents.present(
                            &submit_guard,
                            future,
                            gpu.queue.clone(),
                            SwapchainPresentInfo::swapchain_image_index(swapchain, image_index),
                        ) {
                            Ok(f) => {
                                health.count_presented();
                                fence_slots[slot] = Some(InFlight::new(f, packet));
                                palette_guard.disarm();
                            }
                            Err(Validated::Error(VulkanError::OutOfDate)) => {
                                needs_recreate = true;
                            }
                            Err(e) => {
                                fault!(health, "render_thread: present error: {:?}", e);
                            }
                        }
                    }
                }
            }
        }

        // Shutdown: wait for ALL fence slots before dropping GPU state
        for slot in &mut fence_slots {
            if let Some(frame) = slot.take() {
                if let Err(e) = frame.wait(None) {
                    fault!(health, "render_thread: waiting for a frame failed: {e:?}");
                }
            }
        }
        let _ = unsafe { gpu.device.wait_idle() };
        log::info!("render_thread: GPU idle, dropping resources");
    }

    /// Block until the render thread sends `RenderThreadReady`.
    /// Returns the event, or an error on timeout / disconnect.
    pub fn wait_for_ready(&self, timeout: std::time::Duration) -> Result<RenderEvent, String> {
        self.response_receiver
            .recv_timeout(timeout)
            .map_err(|e| format!("render thread ready wait failed: {}", e))
    }

    /// Send a frame packet to the render thread.
    #[allow(clippy::result_large_err)]
    pub fn send(
        &self,
        packet: FramePacket,
    ) -> Result<(), crossbeam_channel::SendError<FramePacket>> {
        self.sender.send(packet)
    }

    /// Headless: block until the render thread has finished `frame_number`
    /// on the GPU, and return its counters and (for a captured frame) pixels.
    /// Other events that arrive first are kept for the next `poll_events`.
    /// An error means the frame failed or the render thread is gone.
    pub fn wait_frame_finished(&self, frame_number: u64) -> Result<FrameOutput, String> {
        // Only a hung GPU or driver gets near this; it turns a CI job that
        // would never end into a failure.
        const FRAME_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);
        loop {
            match self.response_receiver.recv_timeout(FRAME_TIMEOUT) {
                Ok(RenderEvent::FrameFinished {
                    frame_number: finished,
                    result,
                }) if finished == frame_number => {
                    return result.map_err(|error| format!("frame {frame_number}: {error}"));
                }
                Ok(RenderEvent::FrameFinished { .. }) => {}
                Ok(event) => self.held_events.borrow_mut().push(event),
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                    return Err(format!(
                        "frame {frame_number}: no answer from the render thread in {} s",
                        FRAME_TIMEOUT.as_secs()
                    ));
                }
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                    return Err("render thread stopped".into());
                }
            }
        }
    }

    /// Non-blocking poll for response events from the render thread.
    pub fn poll_events(&self) -> Vec<RenderEvent> {
        let mut events = std::mem::take(&mut *self.held_events.borrow_mut());
        while let Ok(event) = self.response_receiver.try_recv() {
            events.push(event);
        }
        events
    }

    /// What the thread has presented and what went wrong on it.
    pub fn health(&self) -> &RenderHealth {
        &self.health
    }

    /// False once the thread has ended: it could not start, or it panicked.
    pub fn alive(&self) -> bool {
        self.join_handle
            .as_ref()
            .is_some_and(|handle| !handle.is_finished())
    }

    /// Shut down the render thread gracefully.
    pub fn shutdown(&mut self) {
        if let Some(handle) = self.join_handle.take() {
            // Replace sender with a disconnected one to signal the render thread
            let (dead_tx, _) = bounded::<FramePacket>(1);
            let old_sender = std::mem::replace(&mut self.sender, dead_tx);
            drop(old_sender);
            // Nobody reads its events from here on. The thread sends them
            // with a blocking `send` into a channel of four: with the
            // receiver gone a send fails at once, where a full channel
            // would hold the thread, and this join, for ever.
            let (_, dead_rx) = bounded::<RenderEvent>(1);
            drop(std::mem::replace(&mut self.response_receiver, dead_rx));

            match handle.join() {
                Ok(()) => log::info!("render_thread: joined successfully"),
                Err(panic) => {
                    let why = panic
                        .downcast_ref::<&str>()
                        .map(|why| why.to_string())
                        .or_else(|| panic.downcast_ref::<String>().cloned())
                        .unwrap_or_else(|| "no message".into());
                    fault!(self.health, "render_thread: panicked: {why}");
                }
            }
        }
    }
}

impl Drop for RenderThread {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Colour format of the offscreen target; the composite pass hard-codes it.
const OFFSCREEN_FORMAT: vulkano::format::Format = vulkano::format::Format::B8G8R8A8_SRGB;

/// [`RenderOutput`] once the thread owns it: the swapchain it recreates on
/// resize, or the offscreen image it draws into.
enum Target {
    Swapchain(SwapchainTransfer),
    Offscreen {
        image: Arc<Image>,
        capture_frames: Vec<u64>,
        supersample: bool,
        no_anti_aliasing: bool,
        render_scale_percent: Option<u32>,
    },
}

/// Draws one frame once for each sample, and leaves the last one to the caller to submit.
fn draw_supersampled(
    gpu: &GpuContext,
    mut draw: impl FnMut(Drawing) -> Result<RecordedFrame, RenderError>,
) -> Result<RecordedFrame, RenderError> {
    let mut draw = |sample| {
        let jitter = supersample::jitter(sample);
        draw(Drawing {
            jitter,
            sample: Some(sample),
        })
    };
    let last = supersample::SAMPLES - 1;
    for sample in 0..last {
        let commands = draw(sample)?.commands;
        let done = {
            let _submit_guard = crate::engine::rendering::common::gpu_context::lock_queue_submit();
            vulkano::sync::now(gpu.device.clone())
                .then_execute(gpu.queue.clone(), commands)
                .map_err(Box::<dyn std::error::Error>::from)?
                .then_signal_fence_and_flush()
                .map_err(Box::<dyn std::error::Error>::from)?
        };
        done.wait(None)
            .map_err(Box::<dyn std::error::Error>::from)?;
    }
    draw(last)
}

/// Sends `FrameFinished` for one packet when dropped (headless only:
/// `response` is `None` with a swapchain).
struct FrameAck<'a> {
    response: Option<&'a Sender<RenderEvent>>,
    frame_number: u64,
    counters: RenderCounters,
    /// [`FrameOutput::drawn_triangles`].
    drawn_triangles: Vec<u64>,
    timings: Option<FrameTimings>,
    capture: Option<CapturedFrame>,
    error: Option<String>,
}

impl FrameAck<'_> {
    /// Keeps the first failure; later ones are usually its consequences.
    fn fail(&mut self, error: String) {
        self.error.get_or_insert(error);
    }

    /// The end of a frame that is not presented, for both render modes:
    /// run its command buffers to completion, take its counters, and read
    /// the target back if this frame is captured. Does nothing when the
    /// chain broke earlier (`future` is `None`; the break called `fail`).
    #[allow(clippy::too_many_arguments)]
    fn finish_offscreen(
        &mut self,
        gpu: &GpuContext,
        future: Option<Box<dyn GpuFuture>>,
        output: &Target,
        counters: &RenderCounters,
        deferred: Option<&RecordedFrame>,
        packet: &FramePacket,
        timer: Option<&GpuTimer>,
        received: std::time::Instant,
    ) {
        let (
            Some(future),
            Target::Offscreen {
                image: target,
                capture_frames,
                ..
            },
        ) = (future, output)
        else {
            return;
        };
        self.counters = counters.clone();
        let fence = {
            let _submit_guard = crate::engine::rendering::common::gpu_context::lock_queue_submit();
            future.then_signal_fence_and_flush()
        };
        let record = received.elapsed();
        if let Err(e) = fence
            .map_err(|e| format!("flush failed: {:?}", e))
            .and_then(|f| f.wait(None).map_err(|e| format!("wait failed: {:?}", e)))
        {
            self.fail(e);
            return;
        }
        if let Some(timer) = timer {
            match timer.read() {
                Ok(passes) => {
                    self.timings = Some(FrameTimings {
                        record_ms: record.as_secs_f64() * 1e3,
                        passes,
                    });
                }
                Err(e) => self.fail(format!("reading the timestamps failed: {e}")),
            }
        }
        if let (Some(deferred), Some(check)) = (deferred, &packet.cull_check) {
            if let Err(e) = self.check_culling(gpu, deferred, packet, check) {
                self.fail(format!("checking the culling: {e}"));
            }
            if let Err(e) = self.check_clusters(gpu, deferred, packet) {
                self.fail(format!("checking the light clusters: {e}"));
            }
        }
        if capture_frames.contains(&self.frame_number) {
            match read_back_rgba(gpu, target) {
                Ok(capture) => self.capture = Some(capture),
                Err(e) => self.fail(format!("readback failed: {}", e)),
            }
        }
    }
}

impl FrameAck<'_> {
    /// Compares what the GPU culled with the CPU's test, prints the difference
    /// (`cargo xtask verify` shows it),
    /// and counts what the views see. The counts are the CPU's, so they are the
    /// same on every GPU.
    fn check_culling(
        &mut self,
        gpu: &GpuContext,
        deferred: &RecordedFrame,
        packet: &FramePacket,
        check: &CullCheck,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (draws, views) = (&deferred.draws, &deferred.views);
        let seen = draws.check(gpu, &packet.meshes, views, check)?;
        for (view, seen) in (0..).zip(&seen) {
            let name = match view {
                CAMERA_VIEW => "camera".into(),
                _ => format!("cascade {}", view - FIRST_CASCADE_VIEW),
            };
            println!(
                "culling  frame {}, {name}: {} of {} instances differ from the CPU's test",
                self.frame_number, seen.differ, seen.instances
            );
        }
        self.drawn_triangles = seen.iter().map(|view| view.drawn_triangles).collect();
        let camera = seen[CAMERA_VIEW as usize];
        self.counters.visible_entities = camera.instances;
        self.counters.triangles = camera.triangles;
        self.counters.visible_fingerprint = camera.fingerprint;
        let view = &views[CAMERA_VIEW as usize];
        let in_view = packet.local_lights.iter().filter(|light| {
            let relative = light.position - view.camera_position;
            view.frustum.contains_sphere(relative, light.radius)
        });
        self.counters.lights_in_view = in_view.count() as u32;
        for (cascade, seen) in seen[FIRST_CASCADE_VIEW as usize..].iter().enumerate() {
            self.counters.shadow_instances[cascade] = seen.instances;
            self.counters.shadow_triangles[cascade] = seen.triangles;
        }
        Ok(())
    }

    /// Whether every pixel's cluster has the lights that reach it, and how many the
    /// fullest one has.
    fn check_clusters(
        &mut self,
        gpu: &GpuContext,
        deferred: &RecordedFrame,
        packet: &FramePacket,
    ) -> Result<(), Box<dyn std::error::Error>> {
        if let Some(clusters) = &deferred.clusters {
            let camera = packet.camera.position;
            let lights = packet.local_lights.iter();
            let lights: Vec<_> = lights.map(|light| light.relative_to(camera)).collect();
            self.counters.max_lights_in_cluster = clusters.check(gpu, &lights)?.most_lights;
        }
        Ok(())
    }
}

impl Drop for FrameAck<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.fail("the render thread panicked".into());
        }
        if let Some(response) = self.response {
            let result = match self.error.take() {
                Some(error) => Err(error),
                None => Ok(FrameOutput {
                    counters: std::mem::take(&mut self.counters),
                    drawn_triangles: std::mem::take(&mut self.drawn_triangles),
                    timings: self.timings.take(),
                    capture: self.capture.take(),
                }),
            };
            let _ = response.send(RenderEvent::FrameFinished {
                frame_number: self.frame_number,
                result,
            });
        }
    }
}

/// Whether a swapchain of `extent` no longer fits its window. A driver
/// does not have to report that: lavapipe on Windows never does, and the
/// frame is then drawn at the old size and stretched. `reported` is the
/// window's size as the frame's packet has it, a frame or two old, so it
/// only says when the window itself is worth asking.
fn outgrown(
    extent: [u32; 2],
    reported: [u32; 2],
    window: impl FnOnce() -> Option<[u32; 2]>,
) -> bool {
    reported != extent && window().is_some_and(|size| size != extent)
}

/// Copies a finished `B8G8R8A8` target into host memory as opaque RGBA8.
fn read_back_rgba(
    gpu: &GpuContext,
    target: &Arc<Image>,
) -> Result<CapturedFrame, Box<dyn std::error::Error>> {
    // BGRA to RGBA. Alpha is whatever the last pass left behind and means
    // nothing for a presented image, so a capture is opaque.
    let mut rgba = read_back(gpu, target)?;
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    let [width, height, _] = target.extent();
    Ok(CapturedFrame {
        size: [width, height],
        rgba,
    })
}

/// Tells whoever waits for a ring slot that no more will come free.
struct StopRing(Arc<PaletteRingSync>);

impl Drop for StopRing {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// Releases a frame's palette-ring slot when the frame produces no tracked
/// fence: dropped armed, it marks the slot done (safe — no GPU work read the
/// region). If GPU work *was* flushed but no fence could be stored (present
/// failure), it waits for device idle first so the main thread can't rewrite
/// a region the GPU is still reading. Disarmed when a fence is stored — the
/// slot is then released by the fence reclaim on a later frame.
struct PaletteSlotGuard<'a> {
    sync: &'a Arc<PaletteRingSync>,
    device: &'a Arc<vulkano::device::Device>,
    slot: usize,
    seq: u64,
    armed: bool,
    gpu_flushed: bool,
}

impl<'a> PaletteSlotGuard<'a> {
    fn new(
        sync: &'a Arc<PaletteRingSync>,
        device: &'a Arc<vulkano::device::Device>,
        slot: usize,
        seq: u64,
    ) -> Self {
        Self {
            sync,
            device,
            slot,
            seq,
            armed: true,
            gpu_flushed: false,
        }
    }

    /// A fence for this frame was stored in the ring — release happens there.
    fn disarm(&mut self) {
        self.armed = false;
    }

    /// GPU work for this frame was submitted (successful flush).
    fn set_gpu_flushed(&mut self) {
        self.gpu_flushed = true;
    }
}

impl Drop for PaletteSlotGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if self.gpu_flushed {
            // Rare path (present failed after a successful flush): the frame's
            // commands are on the GPU without a tracked fence.
            let _ = unsafe { self.device.wait_idle() };
        }
        self.sync.mark_done(self.slot, self.seq);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rendering::rendering_3d::MaterialStore;

    fn materials(gpu: &Arc<GpuContext>, ready: &RenderEvent) -> MaterialStore {
        let RenderEvent::RenderThreadReady {
            material_layout, ..
        } = ready
        else {
            unreachable!()
        };
        MaterialStore::new(gpu.clone(), material_layout.clone()).expect("materials")
    }

    #[test]
    fn a_swapchain_is_outgrown_when_the_window_has_another_size_now() {
        const OLD: [u32; 2] = [1280, 720];
        const NEW: [u32; 2] = [1120, 630];
        assert!(outgrown(OLD, NEW, || Some(NEW)));
        // The usual frame costs no question to the window.
        assert!(!outgrown(OLD, OLD, || unreachable!("not asked")));
        // A packet from before the swapchain was remade for the new size.
        assert!(!outgrown(NEW, OLD, || Some(NEW)));
        // Minimized: there is nothing to make a swapchain for.
        assert!(!outgrown(OLD, [0, 0], || None));
    }

    /// The first failure is the cause; what follows it is its consequence.
    #[test]
    fn health_counts_frames_and_keeps_the_first_fault() {
        let health = RenderHealth::default();
        assert_eq!(health.frames_presented(), 0);
        assert_eq!(health.first_fault(), None);
        health.count_presented();
        health.count_presented();
        fault!(health, "render_thread: present error: {}", "DeviceLost");
        fault!(health, "render_thread: acquire error");
        assert_eq!(health.frames_presented(), 2);
        assert_eq!(
            health.first_fault().as_deref(),
            Some("render_thread: present error: DeviceLost")
        );
    }

    fn test_config(gpu: Arc<GpuContext>, capture_frames: Vec<u64>) -> RenderThreadConfig {
        RenderThreadConfig {
            gpu_context: gpu,
            render_mode: RenderMode::Standalone,
            initial_dimensions: [64, 48],
            output: RenderOutput::Offscreen(OffscreenConfig {
                size: [64, 48],
                capture_frames,
                supersample: false,
                no_anti_aliasing: false,
                render_scale_percent: None,
                timings: false,
            }),
            palette_sync: Arc::new(PaletteRingSync::new()),
            #[cfg(feature = "editor")]
            viewport_dimensions: None,
            #[cfg(any(feature = "editor", feature = "hud"))]
            crusty_text: None,
        }
    }

    fn empty_packet(materials: &MaterialStore, frame_number: u64) -> FramePacket {
        FramePacket::build_standalone(
            Vec::new(),
            materials.table().clone(),
            crate::engine::rendering::rendering_3d::SceneLight {
                shadow_normal_offset: 4.0,
                directional_light_dir: [1.0, 0.0, -1.0],
                shadow_enabled: 0.0,
                directional_light_color: [1.0; 3],
                directional_light_intensity: 1.0,
                ambient_above: [0.03; 3],
                ambient_below: [0.03; 3],
            },
            crate::engine::camera::Camera3D::new(64.0, 48.0).view(),
            false,
            crate::engine::debug_draw::DebugDrawData::empty(),
            [64, 48],
            frame_number,
            Vec::new(),
        )
    }

    /// The `RenderThreadReady` event, with what the thread handed over.
    fn wait_ready(rt: &RenderThread) -> RenderEvent {
        match rt.wait_for_ready(std::time::Duration::from_secs(60)) {
            Ok(ready @ RenderEvent::RenderThreadReady { .. }) => ready,
            Ok(RenderEvent::RenderError { message }) => panic!("render thread: {message}"),
            Ok(_) => panic!("expected RenderThreadReady"),
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn test_render_thread_spawn_shutdown() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let mut rt = RenderThread::spawn(test_config(gpu, Vec::new()));
        rt.shutdown();
    }

    /// The main thread rebuilds what this thread draws with, for the file the
    /// watcher names: one of a pipeline's own, or one that both include.
    #[cfg(feature = "editor")]
    #[test]
    fn a_changed_shader_reaches_the_thread_that_draws() {
        use crate::engine::rendering::pipeline_registry::{shader_dir, PipelineId};
        use crate::engine::rendering::rendering_3d::{DrawnMesh, Vertex3D};
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        if !glslc::for_tests() {
            return;
        }
        let mut rt = RenderThread::spawn(test_config(gpu.clone(), Vec::new()));
        let ready = wait_ready(&rt);
        let RenderEvent::RenderThreadReady { pipelines, .. } = &ready else {
            unreachable!()
        };
        let rebuilt = |files: &[&str]| {
            let before = pipelines.get(PipelineId::Geometry);
            let paths: Vec<_> = files.iter().map(|file| shader_dir().join(file)).collect();
            let paths = paths.iter().map(|path| path.as_path());
            let results = pipelines.rebuild_for_shaders(paths, &gpu.device);
            for result in &results {
                assert!(result.outcome.is_ok(), "{:?}", result.outcome);
            }
            let changed = !Arc::ptr_eq(&before, &pipelines.get(PipelineId::Geometry));
            (results.len(), changed)
        };
        // Not every device has the wireframe pipeline.
        let wireframe = usize::from(pipelines.try_get(PipelineId::GeometryWireframe).is_some());
        assert_eq!(rebuilt(&["deferred/lighting.frag"]), (1, false));
        assert_eq!(
            rebuilt(&["deferred/frame_uniforms.glsl"]),
            (2 + wireframe, true)
        );
        assert_eq!(rebuilt(&["deferred/wireframe.frag"]), (wireframe, false));
        assert_eq!(rebuilt(&["deferred/ssao.frag"]), (0, false));
        assert_eq!(rebuilt(&["deferred/not_there.frag"]), (0, false));
        let both = ["deferred/gbuffer.vert", "deferred/gbuffer.frag"];
        assert_eq!(rebuilt(&both), (1 + wireframe, true));

        let mut packet = empty_packet(&materials(&gpu, &ready), 1);
        packet.meshes.push(DrawnMesh {
            instance_count: 1,
            ..DrawnMesh::new(
                gpu.geometry
                    .add(&[Vertex3D::default(); 3], &[0, 1, 2])
                    .expect("a mesh"),
                0,
                crate::engine::math::Aabb::new(glam::Vec3::ZERO, glam::Vec3::ZERO),
            )
        });
        assert!(rt.send(packet).is_ok());
        let frame = rt.wait_frame_finished(1).expect("frame renders");
        assert_eq!(frame.counters.geometry_indirect_draws, 1);
        rt.shutdown();
    }

    #[test]
    fn test_render_thread_ready_handshake() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let mut rt = RenderThread::spawn(test_config(gpu, Vec::new()));
        wait_ready(&rt);
        rt.shutdown();
    }

    #[test]
    fn only_the_untimed_picture_can_be_supersampled() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        for (timed, debug_view, works) in [
            (false, DebugView::None, true),
            (true, DebugView::None, false),
            (false, DebugView::Depth, false),
        ] {
            let mut config = test_config(gpu.clone(), vec![1]);
            let RenderOutput::Offscreen(offscreen) = &mut config.output else {
                unreachable!()
            };
            (offscreen.supersample, offscreen.timings) = (true, timed);
            let mut rt = RenderThread::spawn(config);
            let materials = materials(&gpu, &wait_ready(&rt));
            // A frame that is not captured is drawn once, as ever.
            for (frame_number, works) in [(0, true), (1, works)] {
                let mut packet = empty_packet(&materials, frame_number);
                packet.debug_view = debug_view;
                assert!(rt.send(packet).is_ok());
                let frame = rt.wait_frame_finished(frame_number);
                assert_eq!(
                    frame.is_ok(),
                    works,
                    "{timed} {debug_view:?} {frame_number}"
                );
            }
            rt.shutdown();
        }
    }

    /// The headless path end to end: every packet is answered, captured
    /// frames come back as opaque RGBA of the target's size, and the same
    /// packet gives the same pixels.
    #[test]
    fn offscreen_frames_are_answered_and_read_back() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let mut rt = RenderThread::spawn(test_config(gpu.clone(), vec![0, 2]));
        let materials = materials(&gpu, &wait_ready(&rt));

        let mut captures = Vec::new();
        for frame_number in 0..3 {
            rt.send(empty_packet(&materials, frame_number))
                .unwrap_or_else(|_| panic!("render thread stopped"));
            let frame = rt.wait_frame_finished(frame_number).expect("frame renders");
            assert_eq!(frame.capture.is_some(), frame_number != 1);
            assert!(frame.counters.gpu_memory_bytes > 0);
            captures.extend(frame.capture);
        }
        for capture in &captures {
            assert_eq!(capture.size, [64, 48]);
            assert_eq!(capture.rgba.len(), 64 * 48 * 4);
            assert!(capture
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255));
        }
        assert!(
            captures[0].rgba == captures[1].rgba,
            "frames 0 and 2 differ"
        );
        assert!(rt.poll_events().is_empty(), "only FrameFinished was sent");
        rt.shutdown();
    }

    #[cfg(feature = "editor")]
    #[test]
    fn the_wireframe_view_has_no_sky_and_no_local_light() {
        use crate::engine::ecs::components::{PointLight, Sky};
        use crate::engine::rendering::rendering_3d::{Atmosphere, DrawnSky, LocalLight};
        use glam::Vec3;
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let mut rt = RenderThread::spawn(test_config(gpu.clone(), vec![0, 1]));
        let materials = materials(&gpu, &wait_ready(&rt));
        let of_noon = Sky::default();
        let air = Arc::new(Atmosphere::new(&of_noon));
        let sky = DrawnSky::new(air, &of_noon, Vec3::ONE);
        let lamp = LocalLight::point(&PointLight::default(), Vec3::ZERO);
        let dark = |frame_number: u64, wireframe: bool| {
            let mut packet = empty_packet(&materials, frame_number);
            packet.sky = Some(sky.clone());
            packet.local_lights.push(lamp);
            if wireframe {
                packet.show_wireframe();
                assert!(packet.local_lights.is_empty());
            }
            rt.send(packet)
                .unwrap_or_else(|_| panic!("render thread stopped"));
            let frame = rt.wait_frame_finished(frame_number).expect("frame renders");
            let picture = frame.capture.expect("captured").rgba;
            let pixels = picture.as_chunks::<4>().0;
            pixels.iter().all(|pixel| pixel[..3] == [0; 3])
        };
        assert!(!dark(0, false));
        assert!(dark(1, true));
        rt.shutdown();
    }

    /// A frame shows its materials as they were when it was sent, also if one
    /// has got another texture or factor by the time it is drawn.
    #[test]
    fn a_queued_frame_keeps_its_materials() {
        use crate::engine::math::Aabb;
        use crate::engine::rendering::rendering_3d::material::solid_texture;
        use crate::engine::rendering::rendering_3d::{
            CullCheck, DrawnMesh, InstanceData, Material, SkinningBackend, Vertex3D, NO_LAST,
            NO_PAINT,
        };
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let mut skinning = SkinningBackend::new(gpu.memory_allocator.clone()).expect("rings");
        let mut config = test_config(gpu.clone(), vec![0, 1, 2]);
        config.palette_sync = skinning.sync().clone();
        let mut rt = RenderThread::spawn(config);
        let mut store = materials(&gpu, &wait_ready(&rt));

        let camera = crate::engine::camera::Camera3D::new(64.0, 48.0);
        let forward = camera.direction;
        let (u, v) = forward.any_orthonormal_pair();
        let corner = |a: f32, b: f32| Vertex3D {
            position: (camera.position + forward * 10.0 + (u * a + v * b) * 100.0).into(),
            normal: (-forward).into(),
            tangent: u.extend(1.0).into(),
            joint_weights: [1.0, 0.0, 0.0, 0.0],
            ..Default::default()
        };
        let corners = [
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        ];
        let wall = gpu
            .geometry
            .add(&corners, &[0, 2, 1, 0, 3, 2])
            .expect("a mesh");
        let one_color = |rgba: [u8; 4]| {
            solid_texture(&gpu, rgba, vulkano::format::Format::R8G8B8A8_SRGB).expect("a texture")
        };

        let red_file = one_color([255, 0, 0, 255]);
        let green_file = one_color([0, 255, 0, 255]);
        let looks = [
            (red_file, [1.0; 4]),
            (green_file, [1.0; 4]),
            (store.fallback().albedo.clone(), [0.0, 0.0, 1.0, 1.0]),
        ];
        for (frame_number, (albedo, base_color_factor)) in (0..).zip(looks) {
            let material = Material {
                albedo,
                base_color_factor,
                ..store.fallback().clone()
            };
            store.insert("wall", Some(material), Vec::new());
            store.update().expect("a table");
            let material = store.index("wall").expect("in the table");

            skinning.begin_frame(frame_number).expect("a free region");
            let instances = [InstanceData {
                model: glam::Mat4::IDENTITY.to_cols_array_2d(),
                palette_base: 0,
                material,
                mesh: 0,
                rank: 0,
                last: NO_LAST,
                shadows: 0,
                paint: NO_PAINT,
            }];
            skinning.write_instances(&instances).expect("an instance");
            let mut packet = empty_packet(&store, frame_number);
            packet.palette = Some(skinning.end_frame());
            packet.light_data.ambient_above = [1.0; 3];
            packet.light_data.ambient_below = [1.0; 3];
            packet.meshes.push(DrawnMesh {
                instance_count: 1,
                ..DrawnMesh::new(
                    wall.clone(),
                    0,
                    Aabb::from_points(corners.iter().map(|c| c.position.into())),
                )
            });
            packet.cull_check = Some(CullCheck {
                instances: instances.to_vec(),
                hashes: vec![5],
            });
            assert!(rt.send(packet).is_ok());
        }
        for frame_number in 0..3 {
            let frame = rt.wait_frame_finished(frame_number).expect("a frame");
            assert_eq!(frame.counters.material_changes, 1);
            assert_eq!(frame.counters.triangles, 2);
            assert_eq!(frame.counters.visible_fingerprint, 5);
            let capture = frame.capture.expect("captured");
            let middle = (24 * 64 + 32) * 4;
            let rgb = &capture.rgba[middle..middle + 3];
            let shown = (0..3).max_by_key(|&i| rgb[i]).expect("a channel");
            assert_eq!(shown as u64, frame_number, "{rgb:?}");
        }
        rt.shutdown();
    }

    /// The camera does not see the caster, and its shadow is in the picture.
    #[test]
    fn a_caster_behind_the_camera_still_casts_its_shadow() {
        use crate::engine::camera::Camera3D;
        use crate::engine::rendering::rendering_3d::{
            CullCheck, DrawInstance, DrawList, GpuMesh, SkinningBackend, Vertex3D,
        };
        use glam::{Mat4, Vec3};
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let mut skinning = SkinningBackend::new(gpu.memory_allocator.clone()).expect("rings");
        let mut config = test_config(gpu.clone(), vec![0, 1]);
        config.palette_sync = skinning.sync().clone();
        let mut rt = RenderThread::spawn(config);
        let store = materials(&gpu, &wait_ready(&rt));

        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        let vertices = corners.map(|(x, y)| Vertex3D {
            position: [x, y, 0.0],
            normal: [0.0, 0.0, 1.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            joint_weights: [1.0, 0.0, 0.0, 0.0],
            ..Default::default()
        });
        let half = Vec3::new(1.0, 1.0, 0.0);
        // Both sides, whichever is drawn.
        let indices = [0, 1, 2, 0, 2, 3, 2, 1, 0, 3, 2, 0];
        let square = GpuMesh::new(
            &gpu.geometry,
            &vertices,
            &indices,
            Vec3::ZERO,
            half.length(),
            -half,
            half,
        )
        .expect("a mesh");
        let ground = Mat4::from_scale(Vec3::splat(20.0));
        // The light falls along (1, 0, -1), so its shadow is around x = 0.
        let caster =
            Mat4::from_translation(Vec3::new(-8.0, 0.0, 8.0)) * Mat4::from_scale(Vec3::splat(2.0));
        let mut camera = Camera3D::new(64.0, 48.0);
        camera.look_at(Vec3::new(-6.0, 0.0, 3.0), Vec3::ZERO);

        let mut middles = Vec::new();
        for frame_number in 0..2 {
            let mut list = DrawList::default();
            list.add(None, 0, &square, DrawInstance::new(ground));
            if frame_number == 1 {
                list.add(None, 0, &square, DrawInstance::new(caster));
            }
            let mut frame = list.finish();
            skinning.begin_frame(frame_number).expect("a free region");
            skinning
                .write_instances(frame.instances())
                .expect("written");
            let mut packet = empty_packet(&store, frame_number);
            packet.cull_check = Some(CullCheck {
                instances: frame.instances().to_vec(),
                hashes: vec![0; frame.instances().len()],
            });
            packet.meshes = std::mem::take(&mut frame.meshes);
            packet.palette = Some(skinning.end_frame());
            packet.light_data.shadow_enabled = 1.0;
            packet.camera = camera.view();
            assert!(rt.send(packet).is_ok());
            let frame = rt.wait_frame_finished(frame_number).expect("a frame");
            assert_eq!(frame.counters.visible_entities, 1);
            let in_each = [1 + frame_number as u32; 4];
            assert_eq!(frame.counters.shadow_instances, in_each);
            let middle = (24 * 64 + 32) * 4;
            middles.push(frame.capture.expect("captured").rgba[middle]);
        }
        rt.shutdown();
        assert!(middles[1] < middles[0] / 2, "in the shadow: {middles:?}");
    }

    #[test]
    fn a_dropped_packet_loses_no_prop_upload_and_another_world_has_its_own_arena() {
        use crate::engine::rendering::rendering_3d::{create_cube, GpuMesh, PropArena};
        use game_shared::props::Prop;
        use glam::{Vec2, Vec3};
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let mut rt = RenderThread::spawn(test_config(gpu.clone(), vec![1, 2]));
        let store = materials(&gpu, &wait_ready(&rt));
        let (vertices, indices) = create_cube();
        let half = Vec3::splat(0.5);
        let mesh = GpuMesh::new(
            &gpu.geometry,
            &vertices,
            &indices,
            Vec3::ZERO,
            1.0,
            -half,
            half,
        )
        .unwrap();
        let world = |place| {
            let mut arena =
                PropArena::new(gpu.geometry.clone(), &[(0, &mesh)], [&[1][..]], Vec3::ZERO)
                    .unwrap();
            let prop = Prop {
                place,
                size: 2.0,
                heading: Vec2::X,
                kind: 0,
            };
            arena
                .add(arena.stager().stage(0, vec![prop]).unwrap())
                .unwrap();
            arena
        };
        let packet = |arena: &PropArena, frame| {
            let mut packet = empty_packet(&store, frame);
            packet.props = Some(arena.frame(None, vec![0]).unwrap());
            packet.cull_check = Some(CullCheck {
                instances: vec![],
                hashes: vec![],
            });
            packet
        };
        let first = world(Vec3::ZERO);
        drop(packet(&first, 0));
        assert!(rt.send(packet(&first, 1)).is_ok());
        drop(first);
        let next = world(Vec3::NEG_X * 50.0);
        assert!(rt.send(packet(&next, 2)).is_ok());
        drop(next);
        let a = rt.wait_frame_finished(1).unwrap();
        let b = rt.wait_frame_finished(2).unwrap();
        assert_eq!(a.counters.visible_entities, 1);
        assert_eq!(b.counters.visible_entities, 0);
        assert_ne!(
            a.counters.visible_fingerprint,
            b.counters.visible_fingerprint
        );
        assert!(a.capture.unwrap().rgba != b.capture.unwrap().rgba);
        rt.shutdown();
    }

    /// A frame goes on from the last one if that one was drawn: not after one
    /// that failed, nor after one that never came.
    #[test]
    fn a_frame_after_a_lost_one_has_no_last_frame() {
        use crate::engine::rendering::rendering_3d::{DrawnMesh, SkinningBackend, Vertex3D};
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let mut skinning = SkinningBackend::new(gpu.memory_allocator.clone()).expect("rings");
        let mut config = test_config(gpu.clone(), Vec::new());
        config.palette_sync = skinning.sync().clone();
        let mut rt = RenderThread::spawn(config);
        let store = materials(&gpu, &wait_ready(&rt));
        let geometry = gpu.geometry.add(&[Vertex3D::default(); 3], &[0, 1, 2]);
        let geometry = geometry.expect("a mesh");
        let mut has_last = |frame_number: u64, fails: bool| {
            skinning.begin_frame(frame_number).expect("a free region");
            let mut packet = empty_packet(&store, frame_number);
            packet.palette = Some(skinning.end_frame());
            if fails {
                packet.meshes.push(DrawnMesh {
                    // More than the region holds.
                    instance_count: 1 << 20,
                    ..DrawnMesh::new(
                        geometry.clone(),
                        0,
                        crate::engine::math::Aabb::new(glam::Vec3::ZERO, glam::Vec3::ZERO),
                    )
                });
            }
            assert!(rt.send(packet).is_ok());
            let frame = rt.wait_frame_finished(frame_number);
            frame.map(|frame| frame.counters.has_last_frame)
        };
        assert_eq!(has_last(0, false), Ok(0), "the first");
        assert_eq!(has_last(1, false), Ok(1));
        assert!(has_last(2, true).is_err());
        assert_eq!(has_last(3, false), Ok(0), "after one that failed");
        assert_eq!(has_last(4, false), Ok(1));
        assert_eq!(has_last(6, false), Ok(0), "after one that never came");
        assert_eq!(has_last(7, false), Ok(1));
        rt.shutdown();
    }

    /// Every pass of the frame has a time, once and in the order it ran,
    /// and a run that did not ask gets none.
    #[test]
    fn a_timed_run_gets_a_time_for_every_pass() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let timed_passes = |timings: bool| {
            let mut config = test_config(gpu.clone(), Vec::new());
            if let RenderOutput::Offscreen(offscreen) = &mut config.output {
                offscreen.timings = timings;
            }
            let mut rt = RenderThread::spawn(config);
            let materials = materials(&gpu, &wait_ready(&rt));
            let mut frames = Vec::new();
            for frame_number in 0..2 {
                rt.send(empty_packet(&materials, frame_number))
                    .unwrap_or_else(|_| panic!("render thread stopped"));
                let frame = rt.wait_frame_finished(frame_number).expect("frame renders");
                frames.push(frame.timings);
            }
            rt.shutdown();
            frames
        };

        assert_eq!(timed_passes(false), [None, None]);
        for timings in timed_passes(true) {
            let timings = timings.expect("the frame was timed");
            assert!(timings.record_ms > 0.0);
            let names: Vec<&str> = timings.passes.iter().map(|(name, _)| &**name).collect();
            // An empty scene has no light, so no shadow pass runs.
            assert_eq!(
                names,
                [
                    "cull",
                    "geometry",
                    "lighting",
                    "resolve",
                    "bloom",
                    "composite"
                ]
            );
            assert!(timings.passes.iter().map(|(_, ms)| ms).sum::<f64>() > 0.0);
        }
    }

    /// Its UI and previews are not timed, so it must not look as if they were.
    #[cfg(feature = "editor")]
    #[test]
    fn an_editor_frame_is_not_timed() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let mut config = test_config(gpu.clone(), Vec::new());
        if let RenderOutput::Offscreen(offscreen) = &mut config.output {
            offscreen.timings = true;
        }
        let mut rt = RenderThread::spawn(config);
        let materials = materials(&gpu, &wait_ready(&rt));
        let mut packet = empty_packet(&materials, 0);
        packet.render_mode = RenderMode::Editor;
        rt.send(packet)
            .unwrap_or_else(|_| panic!("render thread stopped"));
        let error = rt.wait_frame_finished(0).err().expect("refused");
        assert!(error.contains("cannot be timed"), "{error}");
        rt.shutdown();
    }
}
