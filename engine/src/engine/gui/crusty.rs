//! crusty-gui integration seam for the editor.
//!
//! Split across threads: [`CrustyGui`] lives on the main thread (event
//! translation + CPU-only layout), [`CrustyRenderer`] lives on the render
//! thread (records a command buffer targeting the swapchain image). The
//! paint list crosses in the `FramePacket`; the glyph shaper/atlas is shared
//! between both halves behind a mutex (layout shapes text on the main
//! thread, the renderer flushes queued glyph uploads while recording).

use crate::engine::input::HostInput;
use crate::engine::rendering::common::GpuAllocator;
use crate::engine::utils::clock;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crusty_gui::backend::TargetRenderer;
use crusty_gui::context::CursorIcon;
// Re-exported so downstream HUD code can draw without a direct crusty-gui dep.
pub use crusty_gui::context::{Context, KeyPress, Ui};
pub use crusty_gui::dock::is_drop_target;
use crusty_gui::id::Id;
use crusty_gui::input::{Event, RawInput};
pub use crusty_gui::input::{Key, Modifiers, Shortcut, DOUBLE_CLICK_TIME, DRAG_THRESHOLD};
#[cfg(feature = "editor")]
use crusty_gui::math::Rounding;
pub use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{scale_to_pixels, PaintCmd, TextureFilter};
pub use crusty_gui::paint::{Painter, TextureId};
use crusty_gui::shell::input as shell_input;
#[cfg(feature = "editor")]
use crusty_gui::style::Style;
pub use crusty_gui::text::Elide;
use crusty_gui::text::TextRenderer;
pub use crusty_gui::ui_tree::Lookup;

#[cfg(feature = "editor")]
use crate::engine::editor::theme::EditorTheme;

pub use crusty_gui::shell::winit_cursor;

use vulkano::command_buffer::allocator::{
    StandardCommandBufferAllocator, StandardCommandBufferAllocatorCreateInfo,
};
use vulkano::command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer};
use vulkano::device::{Device, Queue};
use vulkano::format::Format;
use vulkano::image::view::ImageView;
use vulkano::image::Image;
use winit::dpi::PhysicalPosition;
use winit::event::{MouseScrollDelta, WindowEvent};

/// Glyph shaper/atlas shared between the main-thread layout pass and the
/// render-thread record pass.
pub type SharedTextRenderer = Arc<Mutex<TextRenderer>>;

/// Map the engine's [`EditorTheme`] tokens onto a crusty-gui [`Style`]. Both
/// are in points. [`CrustyGui::request_scale`] is the one place where points
/// become pixels, so nothing here or downstream may scale.
#[cfg(feature = "editor")]
pub fn style_from_theme(theme: &EditorTheme) -> Style {
    let p = &theme.palette;
    let m = &theme.metrics;
    let sp = &theme.spacing;
    let ty = &theme.typography;

    // Total mapping: every color, font, metric and radius of the crusty
    // Style is fed from a theme token. Only `motion` keeps crusty's Steel
    // constants (crusty models it as half-lives, the design system as
    // durations — reconciled in a later phase).
    let mut style = Style::steel();

    style.palette.input = p.surfaces.input;
    style.palette.window = p.surfaces.window;
    style.palette.panel = p.surfaces.panel;
    style.palette.header = p.surfaces.header;
    style.palette.elevated = p.surfaces.elevated;
    style.palette.hover = p.surfaces.hover;
    style.palette.active = p.surfaces.active;
    style.palette.stroke = p.surfaces.stroke;
    style.palette.stroke_strong = p.surfaces.stroke_strong;
    style.palette.accent_active = p.accents.accent_active;
    style.palette.focus_ring = p.accents.focus_ring;
    style.palette.accent_soft = p.accents.accent_soft;
    style.palette.accent_text = p.accents.on_accent;
    style.palette.danger = p.status.danger;
    style.palette.danger_text = p.status.danger_text;
    style.palette.warning = p.status.warning;
    style.palette.selection_fill = p.selection.fill;
    style.palette.selection_text = p.selection.text;
    style.palette.text = p.text.primary;
    style.palette.text_secondary = p.text.secondary;
    style.palette.text_disabled = p.text.disabled;
    style.palette.text_mono = p.text.mono;
    style.palette.popover_alpha = m.popover_alpha;
    style.palette.scrim_alpha = m.scrim_alpha;

    style.spacing.item = sp.item_spacing_y;
    style.spacing.padding = sp.window_margin;
    style.spacing.button_padding = Vec2::new(sp.button_padding_x, sp.button_padding_y);
    style.spacing.box_label_gap = m.spacing[2];

    style.metrics.border = m.border;
    style.metrics.edge_accent = m.edge_accent;
    style.metrics.row_height = m.row_height;
    style.metrics.control_height = m.control_height;
    style.metrics.indent = m.indent;

    style.rounding.small = Rounding::same(m.radius_small);
    style.rounding.widget = Rounding::same(m.radius_widget);
    style.rounding.panel = Rounding::same(m.radius_panel);

    style.fonts.body = ty.body;
    // `ui.heading` maps to `heading_large`.
    style.fonts.title = ty.heading_large;
    style.fonts.small = ty.caption;
    style.fonts.mono = ty.mono;

    style
}

/// Result of the CPU-only layout pass — the crusty-gui analogue of
/// [`GuiLayoutResult`](super::GuiLayoutResult). The paint list crosses to
/// the render thread; the flags gate game input on the main thread.
pub struct CrustyLayoutResult {
    /// In physical pixels.
    pub paint: Vec<PaintCmd>,
    pub wants_keyboard: bool,
    pub wants_pointer: bool,
    /// Pointer is held by a crusty floating layer / pressed widget / drag.
    /// While set, pointer events must be withheld from the game input too, or clicks
    /// on floating crusty popups leak into the dock beneath them.
    pub owns_pointer: bool,
    pub cursor_icon: CursorIcon,
    /// `Some(ZERO)` = animating, repaint now; `None` = idle until input.
    pub repaint_after: Option<Duration>,
}

/// Main-thread half: UI context, input translation and layout.
pub struct CrustyGui {
    ctx: Context,
    text: SharedTextRenderer,
    /// In physical pixels, as the window reports it.
    screen_size: [f32; 2],
    /// Physical pixels per point. Panels lay out in points; input is divided
    /// by this on the way in, and the paint list multiplied on the way out.
    scale: f32,
    /// A scale asked for while a button was held; applied at the next
    /// [`layout`](Self::layout) without one.
    pending_scale: Option<f32>,

    pointer_pos: Option<Pos2>,
    modifiers: Modifiers,
    events: Vec<Event>,
    /// On [`clock`](crate::engine::utils::clock), so a headless run's UI
    /// time moves by the fixed step like every other editor timer.
    start: Instant,
    last_frame: Instant,

    dropped_files: Vec<PathBuf>,
    hovered_file_count: usize,
}

impl CrustyGui {
    /// `allocator` is the engine's, so the glyph atlas is part of
    /// `RenderCounters::gpu_memory_bytes`.
    pub fn new(device: Arc<Device>, allocator: Arc<GpuAllocator>, screen_size: [f32; 2]) -> Self {
        #[cfg_attr(not(feature = "editor"), allow(unused_mut))]
        let mut ctx = Context::new();
        // HUD-only builds keep crusty's default style; the editor maps its
        // theme tokens on top.
        #[cfg(feature = "editor")]
        {
            ctx.style = style_from_theme(&EditorTheme::dark_default());
        }
        let text = TextRenderer::with_allocator(allocator, device, [1024, 1024]);
        // TextRenderer falls back to the OS default font. (The previously
        // bundled Ubuntu-Light shortcut is gone with the old runtime.)
        Self {
            ctx,
            text: Arc::new(Mutex::new(text)),
            screen_size,
            scale: 1.0,
            pending_scale: None,
            pointer_pos: None,
            modifiers: Modifiers::empty(),
            events: Vec::new(),
            start: clock::now(),
            last_frame: clock::now(),
            dropped_files: Vec::new(),
            hovered_file_count: 0,
        }
    }

    /// Headless: text uses the bundled fonts only, so the UI is the same on
    /// every machine. (UI time already follows `clock`, which the headless
    /// loop advances by the fixed step.)
    pub fn use_bundled_fonts_only(&mut self) {
        self.text.lock().use_bundled_fonts_only();
    }

    /// Handle for the render thread's [`CrustyRenderer`].
    pub fn text_handle(&self) -> SharedTextRenderer {
        self.text.clone()
    }

    /// Everything a window event means to the UI: file drops and input.
    /// For a window whose host does nothing else with input (a torn-off
    /// panel). Returns true when the event was UI-relevant.
    pub fn handle_event(&mut self, event: &WindowEvent) -> bool {
        self.handle_file_event(event)
            || HostInput::from_window_event(event).is_some_and(|input| self.handle_input(&input))
    }

    /// The file-drop part of [`handle_event`](Self::handle_event), for a
    /// host that passes input on through its own `handle_input`.
    pub fn handle_file_event(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::DroppedFile(path) => {
                self.dropped_files.push(path.clone());
                self.hovered_file_count = 0;
                true
            }
            WindowEvent::HoveredFile(_) => {
                self.hovered_file_count += 1;
                true
            }
            WindowEvent::HoveredFileCancelled => {
                self.hovered_file_count = 0;
                true
            }
            _ => false,
        }
    }

    /// Queue input for the next frame. Returns true when the UI takes this
    /// kind of input. Focus is not forwarded: the context would close every
    /// popup on it, which this host has never asked for.
    ///
    /// The winit shell's own windows translate with
    /// `shell::input::apply_input_event`; both are a match over the same
    /// `InputQueue`, so the two cannot drift apart.
    pub fn handle_input(&mut self, input: &HostInput) -> bool {
        queue_input(
            input,
            self.scale,
            shell_input::InputQueue {
                pointer_pos: &mut self.pointer_pos,
                modifiers: &mut self.modifiers,
                events: &mut self.events,
            },
        )
    }

    /// Like a click beside the text field that somebody types in, after all input so far:
    /// what is typed goes where it belongs. That takes a [`layout`](Self::layout).
    pub fn leave_text(&mut self) {
        let has_input = !self.events.is_empty() || self.ctx.has_waiting_input();
        if self.ctx.text_focused() || has_input {
            self.events.push(crusty_gui::input::Event::LeaveText);
        }
    }

    /// For a popup that is drawn from the next frame on: it has the keys in that frame, too,
    /// also before the panels that are drawn before it.
    pub fn expect_popup(&mut self, id: Id) {
        self.leave_text();
        self.ctx.modal_push(id, Rect::ZERO);
    }

    /// The next [`layout`](Self::layout) draws without the input so far, which waits for the
    /// one after it.
    pub fn hold_input(&mut self) {
        self.ctx.hold_input();
    }

    /// Whether that layout is still to come.
    pub fn is_leaving_text(&self) -> bool {
        let is_leave = |event| matches!(event, &crusty_gui::input::Event::LeaveText);
        self.ctx.is_leaving_text() || self.events.iter().any(is_leave)
    }

    /// CPU-only UI pass: runs the context frame and returns the paint list
    /// plus input-gating flags. No GPU commands are recorded.
    pub fn layout(&mut self, ui_fn: impl FnOnce(&mut Ui)) -> CrustyLayoutResult {
        self.apply_pending_scale();
        let now = clock::now();
        let dt = now
            .saturating_duration_since(self.last_frame)
            .as_secs_f32()
            .clamp(1.0 / 1000.0, 0.1);
        let time = clock::elapsed(self.start).as_secs_f64();
        self.last_frame = now;

        let screen_rect = self.screen_rect();
        let input = RawInput {
            screen_rect,
            pixels_per_point: self.scale,
            time,
            predicted_dt: dt,
            modifiers: self.modifiers,
            events: std::mem::take(&mut self.events),
        };

        self.ctx.begin_frame(input);
        {
            let mut text = self.text.lock();
            self.ctx.run_root(&mut text, screen_rect, ui_fn);
        }
        let mut output = self.ctx.end_frame();
        scale_to_pixels(&mut output.paint, self.scale);

        CrustyLayoutResult {
            paint: output.paint,
            wants_keyboard: output.wants_keyboard,
            wants_pointer: output.wants_pointer,
            owns_pointer: output.owns_pointer,
            cursor_icon: output.cursor_icon,
            repaint_after: output.repaint_after,
        }
    }

    /// Call when the window resizes. Zero sizes (minimized) are ignored.
    pub fn set_screen_size(&mut self, width: f32, height: f32) {
        if width > 0.0 && height > 0.0 {
            self.screen_size = [width, height];
        }
    }

    /// A position in the window from physical pixels to points. Every host
    /// value that crosses into the UI goes through here or
    /// [`handle_input`](Self::handle_input), nowhere else.
    pub fn to_points(&self, pixels: Pos2) -> Pos2 {
        Pos2::ZERO + self.size_to_points(pixels.to_vec2())
    }

    /// A size or offset from physical pixels to points.
    pub fn size_to_points(&self, pixels: Vec2) -> Vec2 {
        pixels * (1.0 / self.scale)
    }

    /// A position in the window from points to physical pixels.
    pub fn to_pixels(&self, points: Pos2) -> Pos2 {
        Pos2::ZERO + self.size_to_pixels(points.to_vec2())
    }

    /// A size or offset from points to physical pixels.
    pub fn size_to_pixels(&self, points: Vec2) -> Vec2 {
        points * self.scale
    }

    /// Whether the left mouse button is held in the main window.
    pub fn pointer_is_down(&self) -> bool {
        self.ctx.input.pointer_down
    }

    /// Draw the UI at `scale` physical pixels per point: the display scaling
    /// of the window's monitor times the user's UI scale. Applied now, or if
    /// a button is held at the next [`layout`](Self::layout) without one:
    /// otherwise the slider that sets it would move away from under the
    /// pointer. One call is enough. Returns whether the UI is at `scale` now,
    /// so that windows without the held button can wait too.
    pub fn request_scale(&mut self, scale: f32) -> bool {
        self.pending_scale = Some(scale);
        self.apply_pending_scale();
        self.pending_scale.is_none()
    }

    fn apply_pending_scale(&mut self) {
        if self.ctx.input.pointer_down {
            return;
        }
        let Some(scale) = self.pending_scale.take() else {
            return;
        };
        if scale == self.scale {
            return;
        }
        // The pointer has not moved, but its position in points has.
        if let Some(pos) = &mut self.pointer_pos {
            let k = self.scale / scale;
            *pos = Pos2::new(pos.x * k, pos.y * k);
            self.events.push(Event::PointerMoved(*pos));
        }
        self.scale = scale;
        self.text.lock().set_pixels_per_point(scale);
    }

    /// The window's client area in points.
    pub fn screen_rect(&self) -> Rect {
        let [width, height] = self.screen_size;
        Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height) * (1.0 / self.scale))
    }

    /// Drain files dropped from the OS this frame.
    pub fn take_dropped_files(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.dropped_files)
    }

    /// True while the OS hovers files over the window (before drop).
    pub fn is_hovering_external_files(&self) -> bool {
        self.hovered_file_count > 0
    }

    /// Re-derive the crusty style from the engine theme (call after theme
    /// or density changes so both UIs stay in sync).
    #[cfg(feature = "editor")]
    pub fn apply_theme(&mut self, theme: &EditorTheme) {
        self.ctx.style = style_from_theme(theme);
    }

    /// The UI context, read-only: the UI tree of the last frame.
    pub fn context(&self) -> &Context {
        &self.ctx
    }

    /// Direct access to the UI context (style, memory, repaint requests).
    pub fn context_mut(&mut self) -> &mut Context {
        &mut self.ctx
    }
}

/// [`CrustyGui::handle_input`] on its parts: `input` as the UI's queue
/// takes it.
fn queue_input(input: &HostInput, scale: f32, mut queue: shell_input::InputQueue<'_>) -> bool {
    match input {
        HostInput::CursorMoved { x, y } => queue.cursor_moved(Pos2::new(*x / scale, *y / scale)),
        HostInput::CursorLeft => queue.cursor_left(),
        HostInput::MouseButton { button, pressed } => queue.button(*button, *pressed),
        HostInput::Modifiers(state) => queue.set_modifiers(*state),
        // A pixel delta is physical; the UI scrolls in points.
        HostInput::Wheel(MouseScrollDelta::PixelDelta(p)) => {
            let scale = f64::from(scale);
            queue.scroll(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
                p.x / scale,
                p.y / scale,
            )))
        }
        HostInput::Wheel(delta) => queue.scroll(*delta),
        HostInput::Key {
            physical,
            logical,
            text,
            pressed,
            repeat,
        } => {
            // Shift turns the digit row into symbols, so a `Shift+1` shortcut
            // would never match: with Shift held the key is the digit.
            let digit = physical
                .filter(|_| {
                    queue
                        .modifiers
                        .contains(crusty_gui::input::Modifiers::SHIFT)
                })
                .and_then(digit_key);
            let latin = physical.filter(|_| is_other_letter(logical));
            let printed = digit.or_else(|| latin.and_then(letter_key));
            let logical = printed.as_ref().unwrap_or(logical);
            queue.key(logical, text.as_deref(), *pressed, *repeat)
        }
        HostInput::Focused(_) | HostInput::MouseMotion { .. } => return false,
    }
    true
}

/// A letter that no shortcut has, such as those of a Cyrillic keyboard. Ctrl+Z is
/// then the key where Z is on others. What is typed comes from the text.
fn is_other_letter(logical: &winit::keyboard::Key) -> bool {
    let winit::keyboard::Key::Character(text) = logical else {
        return false;
    };
    text.chars().all(|c| c.is_alphabetic() && !c.is_ascii())
}

/// The letter printed on a key of a Latin keyboard; `None` for any other key.
fn letter_key(code: winit::keyboard::KeyCode) -> Option<winit::keyboard::Key> {
    let name = format!("{code:?}");
    let letter = name.strip_prefix("Key")?.to_ascii_lowercase();
    Some(winit::keyboard::Key::Character(letter.into()))
}

/// The digit printed on a key of the digit row; `None` for any other key.
fn digit_key(code: winit::keyboard::KeyCode) -> Option<winit::keyboard::Key> {
    use winit::keyboard::{Key, KeyCode};
    let digit = match code {
        KeyCode::Digit0 => "0",
        KeyCode::Digit1 => "1",
        KeyCode::Digit2 => "2",
        KeyCode::Digit3 => "3",
        KeyCode::Digit4 => "4",
        KeyCode::Digit5 => "5",
        KeyCode::Digit6 => "6",
        KeyCode::Digit7 => "7",
        KeyCode::Digit8 => "8",
        KeyCode::Digit9 => "9",
        _ => return None,
    };
    Some(Key::Character(digit.into()))
}

/// Render-thread half: records the UI paint list into the swapchain image.
pub struct CrustyRenderer {
    renderer: TargetRenderer,
    text: SharedTextRenderer,
}

impl CrustyRenderer {
    /// `format` must match the images later passed to [`render`](Self::render).
    /// `allocator` is the engine's, so the UI's buffers and blur targets are
    /// part of `RenderCounters::gpu_memory_bytes`.
    pub fn new(
        device: Arc<Device>,
        queue: Arc<Queue>,
        allocator: Arc<GpuAllocator>,
        format: Format,
        text: SharedTextRenderer,
    ) -> Self {
        let cmd_alloc = Arc::new(StandardCommandBufferAllocator::new(
            device.clone(),
            StandardCommandBufferAllocatorCreateInfo::default(),
        ));
        Self {
            renderer: TargetRenderer::with_allocator(allocator, device, queue, cmd_alloc, format),
            text,
        }
    }

    /// Record the UI paint list into `target` (typically the swapchain
    /// image, after the scene pass) and return the command buffer.
    /// `backdrop` is what glass panels blur; `clear` clears the target
    /// first instead of compositing over it.
    ///
    /// Returns `Ok(None)` when the target has a zero extent (minimized).
    pub fn render(
        &mut self,
        target: Arc<Image>,
        paint: &[PaintCmd],
        backdrop: Option<Arc<ImageView>>,
        clear: Option<[f32; 4]>,
    ) -> Result<Option<Arc<PrimaryAutoCommandBuffer>>, Box<dyn std::error::Error>> {
        let builder = self.record(target, paint, backdrop, clear)?;
        Ok(builder.map(|builder| builder.build()).transpose()?)
    }

    /// [`render`](Self::render), with the command buffer left open for a
    /// last command of the caller's.
    #[allow(clippy::type_complexity)]
    pub fn record(
        &mut self,
        target: Arc<Image>,
        paint: &[PaintCmd],
        backdrop: Option<Arc<ImageView>>,
        clear: Option<[f32; 4]>,
    ) -> Result<
        Option<AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>>,
        Box<dyn std::error::Error>,
    > {
        let view = ImageView::new_default(target)?;
        let mut text = self.text.lock();
        Ok(self
            .renderer
            .record(&mut text, view, paint, backdrop, clear))
    }

    /// Register an engine image view (viewport render target, thumbnail) so
    /// the UI can draw it with the `Image` widget.
    pub fn register_native_texture(&mut self, view: Arc<ImageView>) -> TextureId {
        self.renderer
            .registry_mut()
            .register(view, TextureFilter::Linear)
    }

    /// Upload raw RGBA8 pixels to a new GPU image and register it for UI
    /// drawing (asset-browser thumbnails, icons).
    pub fn upload_rgba_texture(
        &mut self,
        queue: Arc<Queue>,
        memory_allocator: Arc<GpuAllocator>,
        command_buffer_allocator: Arc<StandardCommandBufferAllocator>,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> Result<TextureId, Box<dyn std::error::Error>> {
        self.upload_mipped_texture(
            queue,
            memory_allocator,
            command_buffer_allocator,
            rgba,
            [width, height],
            1,
        )
    }

    /// [`upload_rgba_texture`](Self::upload_rgba_texture) with `mip_levels`
    /// levels, packed one after the other in `rgba`, largest first.
    fn upload_mipped_texture(
        &mut self,
        queue: Arc<Queue>,
        memory_allocator: Arc<GpuAllocator>,
        command_buffer_allocator: Arc<StandardCommandBufferAllocator>,
        rgba: &[u8],
        [width, height]: [u32; 2],
        mip_levels: u32,
    ) -> Result<TextureId, Box<dyn std::error::Error>> {
        use vulkano::image::{ImageCreateInfo, ImageType, ImageUsage};
        use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};

        let image = Image::new(
            memory_allocator.clone(),
            ImageCreateInfo {
                image_type: ImageType::Dim2d,
                format: Format::R8G8B8A8_SRGB,
                extent: [width, height, 1],
                mip_levels,
                usage: ImageUsage::TRANSFER_DST | ImageUsage::SAMPLED,
                ..Default::default()
            },
            AllocationCreateInfo {
                memory_type_filter: MemoryTypeFilter::PREFER_DEVICE,
                ..Default::default()
            },
        )?;
        crate::engine::rendering::common::texture_uploads::upload_and_wait(
            command_buffer_allocator,
            queue,
            memory_allocator,
            image.clone(),
            rgba,
        )?;
        let view = ImageView::new_default(image)?;
        Ok(self.register_native_texture(view))
    }

    /// Draw the editor's icons, upload them and return `file stem →
    /// TextureId`. Called once at render-thread startup; the map crosses to
    /// the main thread in `RenderEvent::RenderThreadReady`. A broken file is
    /// logged and skipped: its panel draws a fallback glyph.
    #[cfg(feature = "editor")]
    pub fn load_editor_icons(
        &mut self,
        queue: Arc<Queue>,
        memory_allocator: Arc<GpuAllocator>,
        command_buffer_allocator: Arc<StandardCommandBufferAllocator>,
    ) -> std::collections::HashMap<String, TextureId> {
        use crate::engine::editor::icons::{
            icon_files, load_icon, plain_kind, IconImage, ICONS_DIR, MARK_ICONS, MARK_PREFIX,
            PLAIN_FOLDER,
        };

        let files = icon_files(std::path::Path::new(ICONS_DIR)).unwrap_or_else(|e| {
            log::warn!("crusty: icon folder {ICONS_DIR} unreadable: {e}");
            Vec::new()
        });
        let mut map = std::collections::HashMap::new();
        for path in files {
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let mut upload = |icon: IconImage| {
                self.upload_mipped_texture(
                    queue.clone(),
                    memory_allocator.clone(),
                    command_buffer_allocator.clone(),
                    &icon.rgba,
                    [icon.edge_px, icon.edge_px],
                    icon.mip_levels,
                )
                .map_err(|e| e.to_string())
            };
            let mut keep = |name: &str, uploaded: Result<TextureId, String>| match uploaded {
                Ok(id) => {
                    map.insert(name.to_string(), id);
                }
                Err(e) => log::warn!("crusty: icon {} skipped: {e}", path.display()),
            };
            let plain = match stem {
                "folder-open" => Some(PLAIN_FOLDER.to_string()),
                stem => plain_kind(stem),
            };
            if let Some(name) = plain {
                let plain = load_icon(&path).map(IconImage::in_gray);
                keep(&name, plain.and_then(&mut upload));
            }
            if MARK_ICONS.contains(&stem) {
                let white = load_icon(&path).map(IconImage::in_white);
                keep(&format!("{MARK_PREFIX}{stem}"), white.and_then(&mut upload));
            }
            keep(stem, load_icon(&path).and_then(&mut upload));
        }
        map
    }

    /// Point an existing texture id at a new image view (viewport resize).
    pub fn update_native_texture(&mut self, id: TextureId, view: Arc<ImageView>) {
        self.renderer.registry_mut().update(id, view);
    }

    /// Drop a registered texture.
    pub fn remove_native_texture(&mut self, id: TextureId) {
        self.renderer.registry_mut().remove(id);
    }

    /// Call on swapchain recreation so cached framebuffers don't pin the
    /// old images.
    pub fn clear_framebuffer_cache(&mut self) {
        self.renderer.clear_target_cache();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crusty_gui::input::MouseButton;
    use winit::keyboard::{Key as WinitKey, ModifiersState, NamedKey};

    /// The UI events a sequence of inputs becomes.
    fn queued(inputs: &[HostInput]) -> Vec<Event> {
        queued_at(inputs, 1.0)
    }

    /// [`queued`] at `scale` physical pixels per point.
    fn queued_at(inputs: &[HostInput], scale: f32) -> Vec<Event> {
        let (mut pointer, mut modifiers, mut events) = (None, Modifiers::empty(), Vec::new());
        for input in inputs {
            queue_input(
                input,
                scale,
                shell_input::InputQueue {
                    pointer_pos: &mut pointer,
                    modifiers: &mut modifiers,
                    events: &mut events,
                },
            );
        }
        events
    }

    fn key(logical: WinitKey, text: Option<&str>, pressed: bool) -> HostInput {
        HostInput::Key {
            physical: None,
            logical,
            text: text.map(str::to_string),
            pressed,
            repeat: false,
        }
    }

    #[test]
    fn pixels_scroll_the_same_distance_at_every_scale() {
        let pixels = HostInput::Wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
            0.0, 40.0,
        )));
        let lines = HostInput::Wheel(MouseScrollDelta::LineDelta(0.0, 2.0));
        let scroll = |events: Vec<Event>| match events.as_slice() {
            [Event::Scroll(delta)] => *delta,
            other => panic!("unexpected {other:?}"),
        };
        let at_one = scroll(queued_at(std::slice::from_ref(&pixels), 1.0));
        let at_two = scroll(queued_at(std::slice::from_ref(&pixels), 2.0));
        assert_eq!(at_two.y * 2.0, at_one.y);
        // A line delta has no unit, so it is the same at every scale.
        assert_eq!(
            scroll(queued_at(std::slice::from_ref(&lines), 2.0)),
            scroll(queued_at(std::slice::from_ref(&lines), 1.0))
        );
    }

    #[test]
    fn a_key_carries_the_modifiers_last_reported() {
        let events = queued(&[
            HostInput::Modifiers(ModifiersState::CONTROL),
            key(WinitKey::Character("z".into()), None, true),
            HostInput::Modifiers(ModifiersState::empty()),
            key(WinitKey::Character("z".into()), None, false),
        ]);
        let seen: Vec<(Key, bool, Modifiers)> = events
            .iter()
            .map(|event| match event {
                Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } => (*key, *pressed, *modifiers),
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(
            seen,
            [
                (Key::Char('z'), true, Modifiers::CTRL),
                (Key::Char('z'), false, Modifiers::empty()),
            ]
        );
    }

    /// Also with a keyboard that has no Z. One that has more than the Latin
    /// letters keeps them: on a German one \u{f6} is where others have a semicolon.
    #[test]
    fn a_shortcut_is_where_it_is_on_a_latin_keyboard() {
        use winit::keyboard::KeyCode;
        let press = |code, letter: &str| HostInput::Key {
            physical: Some(code),
            logical: WinitKey::Character(letter.into()),
            text: Some(letter.to_string()),
            pressed: true,
            repeat: false,
        };
        let events = queued(&[
            press(KeyCode::KeyZ, "\u{44f}"),
            press(KeyCode::Semicolon, "\u{f6}"),
            press(KeyCode::KeyY, "z"),
        ]);
        let keys = events.iter().filter_map(|event| match event {
            Event::Key { key, .. } => Some(*key),
            _ => None,
        });
        let expected = ['z', '\u{f6}', 'z'].map(Key::Char);
        assert_eq!(keys.collect::<Vec<_>>(), expected);
    }

    #[test]
    fn a_shift_shortcut_arrives_as_the_key_it_is_bound_to() {
        let one = HostInput::Key {
            physical: Some(winit::keyboard::KeyCode::Digit1),
            logical: WinitKey::Character("!".into()),
            text: Some("!".to_string()),
            pressed: true,
            repeat: false,
        };
        let events = queued(&[
            HostInput::Modifiers(ModifiersState::SHIFT),
            key(WinitKey::Character("C".into()), Some("C"), true),
            one,
        ]);
        let keys: Vec<Key> = events
            .iter()
            .filter_map(|event| match event {
                Event::Key { key, .. } => Some(*key),
                _ => None,
            })
            .collect();
        assert_eq!(keys, [Key::Char('c'), Key::Char('1')]);
        // What a text field types is not changed.
        let typed: String = events
            .iter()
            .filter_map(|event| match event {
                Event::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(typed, "C!");
    }

    #[test]
    fn text_is_typed_on_the_press_only() {
        let events = queued(&[
            key(WinitKey::Character("a".into()), Some("a"), true),
            key(WinitKey::Character("a".into()), Some("a"), false),
            key(WinitKey::Named(NamedKey::Enter), None, true),
        ]);
        let text: Vec<&str> = events
            .iter()
            .filter_map(|event| match event {
                Event::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, ["a"]);
        assert!(matches!(
            events.last(),
            Some(Event::Key {
                key: Key::Enter,
                pressed: true,
                ..
            })
        ));
    }

    #[test]
    fn a_button_needs_a_pointer_position() {
        let press = HostInput::MouseButton {
            button: winit::event::MouseButton::Left,
            pressed: true,
        };
        assert!(queued(std::slice::from_ref(&press)).is_empty());
        let events = queued(&[HostInput::CursorMoved { x: 30.0, y: 40.0 }, press.clone()]);
        assert!(matches!(
            events.as_slice(),
            [
                Event::PointerMoved(_),
                Event::PointerButton {
                    pos,
                    button: MouseButton::Primary,
                    pressed: true,
                    ..
                }
            ] if *pos == Pos2::new(30.0, 40.0)
        ));
        // The pointer left: a press has nowhere to land again.
        let events = queued(&[
            HostInput::CursorMoved { x: 30.0, y: 40.0 },
            HostInput::CursorLeft,
            press,
        ]);
        assert!(matches!(
            events.as_slice(),
            [Event::PointerMoved(_), Event::PointerGone]
        ));
    }

    /// The context closes every popup when it is told focus was lost, and
    /// this host has never told it.
    #[test]
    fn focus_and_raw_motion_do_not_reach_the_ui() {
        let (mut pointer, mut modifiers, mut events) = (None, Modifiers::empty(), Vec::new());
        for input in [
            HostInput::Focused(false),
            HostInput::MouseMotion { dx: 1.0, dy: 2.0 },
        ] {
            let queue = shell_input::InputQueue {
                pointer_pos: &mut pointer,
                modifiers: &mut modifiers,
                events: &mut events,
            };
            assert!(!queue_input(&input, 1.0, queue));
        }
        assert!(events.is_empty());
    }

    #[test]
    fn the_pointer_arrives_in_points() {
        let (mut pointer, mut modifiers, mut events) = (None, Modifiers::empty(), Vec::new());
        queue_input(
            &HostInput::CursorMoved { x: 300.0, y: 150.0 },
            1.5,
            shell_input::InputQueue {
                pointer_pos: &mut pointer,
                modifiers: &mut modifiers,
                events: &mut events,
            },
        );
        assert_eq!(pointer, Some(Pos2::new(200.0, 100.0)));
        assert!(matches!(events[..], [Event::PointerMoved(at)] if at == Pos2::new(200.0, 100.0)));
    }

    #[test]
    fn a_new_scale_waits_for_the_button_and_says_so() {
        let Some(gpu) = crate::engine::rendering::common::GpuContext::for_tests() else {
            return;
        };
        let mut gui = CrustyGui::new(
            gpu.device.clone(),
            gpu.memory_allocator.clone(),
            [300.0, 150.0],
        );
        let button = |pressed| HostInput::MouseButton {
            button: winit::event::MouseButton::Left,
            pressed,
        };
        assert!(gui.request_scale(1.0));

        gui.handle_input(&HostInput::CursorMoved { x: 30.0, y: 30.0 });
        gui.handle_input(&button(true));
        gui.layout(|_| {});
        for scale in [1.1, 1.3, 1.5] {
            assert!(!gui.request_scale(scale), "applied under a held button");
            gui.layout(|_| {});
            assert_eq!(gui.screen_rect().max, Pos2::new(300.0, 150.0));
        }

        gui.handle_input(&button(false));
        gui.layout(|_| {});
        assert!(gui.request_scale(1.5));
        assert_eq!(gui.screen_rect().max, Pos2::new(200.0, 100.0));
    }
}
