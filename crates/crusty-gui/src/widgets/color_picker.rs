use crate::context::{Direction, KeyPress, Ui, UiOptions};
use crate::id::Id;
use crate::input::{Key, Modifiers};
use crate::layer::Order;
use crate::math::{Color, Pos2, Rect, Rounding, Vec2};
use crate::paint::{PaintCmd, RectShape};
use crate::response::Response;
use crate::text::Elide;
use crate::ui_tree::WidgetKind;
use crate::widgets::{
    Button, DragValue, Label, SegmentedControl, TextEdit, Tooltip, segmented_width,
    show_tooltip_for,
};

/// HSV working state. Persisted so hue/saturation survive passes through
/// degenerate RGB values (grays lose hue, black loses saturation).
#[derive(Clone, Copy)]
struct PickerHsv {
    h: f32,
    s: f32,
    v: f32,
    /// sRGB snapshot of the color these HSV values were derived from;
    /// when the app changes the color externally we re-derive.
    srgb: [u8; 3],
}

/// Compact color field that opens a full picker popup: SV square, hue bar,
/// optional alpha bar, RGBA + hex entry, and a caller-owned row of cached
/// swatches (Unreal-style saved colors).
///
/// Deliberately *not* an egui clone — sized like a normal inspector field,
/// popup floats on the overlay layer like [`ComboBox`](crate::widgets::ComboBox).
pub struct ColorPicker<'a> {
    color: &'a mut Color,
    id_source: String,
    title: &'a str,
    alpha: bool,
    width: Option<f32>,
    height: Option<f32>,
    swatches: Option<&'a mut Vec<Color>>,
    eyedropper: Option<&'a mut EyedropperState>,
    eyedropper_icon: Option<crate::paint::TextureId>,
    mixed: [bool; 4],
    edited: [bool; 4],
}

/// What a [`ColorPicker`] did in a frame.
pub struct ColorPickerOutput {
    pub response: Response,
    /// Which of red, green, blue and alpha the user set. The number can be the one that was
    /// there, which is an edit all the same if the color stands for several.
    pub edited: [bool; 4],
}

const SV_W: f32 = 216.0;
const SV_H: f32 = 140.0;
const BAR_H: f32 = 12.0;
/// Of the strip of the hues, which are told apart by looking.
const HUE_H: f32 = 18.0;
const CHIP: f32 = 22.0;
const CHIP_GAP: f32 = 4.0;
const MAX_SWATCHES: usize = 22;
const GRIP_H: f32 = 16.0;
/// The same with a title in it.
const TITLE_H: f32 = 24.0;
const ROW_GAP: f32 = 6.0;
/// The color from before and the one of now, side by side.
const COMPARE_W: f32 = 2.0 * COMPARE + COMPARE_GAP;
const COMPARE_GAP: f32 = 4.0;
/// Of each of the two.
const COMPARE: f32 = 24.0;
/// The letter before a number.
const LETTER_W: f32 = 12.0;
/// Its height until it was drawn once.
const POPUP_H: f32 = 390.0;

/// Pointer position at the previous drag step of the popup grip.
#[derive(Clone, Copy)]
struct GripDrag {
    last: Pos2,
}

/// Host-driven eyedropper bridge. The widget arms it (pipette button in the
/// picker popup); the host — which unlike the widget can see the whole
/// desktop — fills `patch` with the pixels around the cursor every frame
/// while `active`, and reports pick/cancel clicks that may land outside the
/// window. The widget renders a magnifier overlay and applies the picked
/// color.
pub struct EyedropperState {
    /// Armed: the next primary click picks the pixel under the cursor.
    pub active: bool,
    /// Odd side length of `patch`, in desktop pixels.
    pub patch_side: usize,
    /// Row-major sRGB desktop pixels centered on the cursor; host-filled
    /// while `active`. Empty when sampling is unavailable.
    pub patch: Vec<[u8; 3]>,
    /// Host: a primary click happened this frame (pick the center pixel).
    pub picked: bool,
    /// Host: Esc / right-click happened this frame (disarm, keep color).
    pub cancelled: bool,
    /// The picker that armed it was drawn. A host that finds this unset one frame later
    /// puts the eyedropper away: nobody waits for the color any more.
    pub is_wanted: bool,
}

impl Default for EyedropperState {
    fn default() -> Self {
        Self {
            active: false,
            patch_side: 11,
            patch: Vec::new(),
            picked: false,
            cancelled: false,
            is_wanted: false,
        }
    }
}

impl EyedropperState {
    /// Color of the pixel under the cursor, if the host filled the patch.
    pub fn center_color(&self) -> Option<[u8; 3]> {
        let n = self.patch_side * self.patch_side;
        (n > 0 && self.patch.len() == n).then(|| self.patch[n / 2])
    }
}

impl<'a> ColorPicker<'a> {
    pub fn new(id_source: impl Into<String>, color: &'a mut Color) -> Self {
        Self {
            color,
            id_source: id_source.into(),
            title: "",
            alpha: true,
            width: None,
            height: None,
            swatches: None,
            eyedropper: None,
            eyedropper_icon: None,
            mixed: [false; 4],
            edited: [false; 4],
        }
    }

    /// Show the alpha bar + A field (default true).
    pub fn alpha(mut self, alpha: bool) -> Self {
        self.alpha = alpha;
        self
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    pub fn height(mut self, h: f32) -> Self {
        self.height = Some(h);
        self
    }

    /// Caller-owned cached-colors store shown as a clickable swatch row
    /// (click applies, right-click removes, `+` chip saves the current
    /// color). Owned by the app so it can outlive the widget and be
    /// serialized with editor preferences.
    pub fn swatches(mut self, swatches: &'a mut Vec<Color>) -> Self {
        self.swatches = Some(swatches);
        self
    }

    /// Enable the eyedropper: adds a pipette button to the popup; the host
    /// drives sampling through `state` (see [`EyedropperState`]).
    pub fn eyedropper(mut self, state: &'a mut EyedropperState) -> Self {
        self.eyedropper = Some(state);
        self
    }

    /// Icon texture for the pipette button (falls back to a drawn glyph).
    pub fn eyedropper_icon(mut self, texture: crate::paint::TextureId) -> Self {
        self.eyedropper_icon = Some(texture);
        self
    }

    /// The color stands for several, which differ in these of red, green, blue and alpha.
    pub fn mixed(mut self, mixed: [bool; 4]) -> Self {
        self.mixed = mixed;
        self
    }

    /// What the color is of, at the top of the popup.
    pub fn title(mut self, title: &'a str) -> Self {
        self.title = title;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        self.show_full(ui).response
    }

    pub fn show_full(self, ui: &mut Ui) -> ColorPickerOutput {
        let alpha = self.alpha;
        self.show_with_swatch(ui, |ui, trigger_rect, color, hovered, is_open| {
            let style = ui.style();
            // ── Trigger: checkerboard under a translucent color swatch.
            if alpha && color.a < 1.0 {
                push_checker(&mut ui.ctx_mut().paint, trigger_rect.shrink(1.0), 5.0);
            }
            let stroke = if is_open {
                style.palette.accent_active
            } else if hovered {
                style.palette.text_secondary
            } else {
                style.palette.stroke
            };
            ui.ctx_mut().paint.push(PaintCmd::Rrect(
                RectShape::fill(trigger_rect, Rounding::same(3.0), color).with_stroke(1.0, stroke),
            ));
        })
    }

    /// Keep the full hit area and picker when the color is shown as a
    /// symbol, such as a curve key. The last two flags are hover and open.
    pub fn show_with_swatch(
        mut self,
        ui: &mut Ui,
        swatch: impl FnOnce(&mut Ui, Rect, Color, bool, bool),
    ) -> ColorPickerOutput {
        let response = self.draw(ui, swatch);
        ColorPickerOutput {
            response,
            edited: self.edited,
        }
    }

    fn draw(
        &mut self,
        ui: &mut Ui,
        swatch: impl FnOnce(&mut Ui, Rect, Color, bool, bool),
    ) -> Response {
        let style = ui.style();
        let id = ui.alloc_id(("color_picker", &self.id_source));
        let font = style.fonts.body;
        let width = self.width.unwrap_or(48.0);
        let height = self.height.unwrap_or(font + 6.0);
        let trigger_rect = ui.allocate(Vec2::new(width, height));
        // The swatch is the widget a script clicks to open the picker; the
        // popup's controls are named under it.
        let (color, alpha) = (*self.color, self.alpha);
        ui.record_scope(id, WidgetKind::Button, "", trigger_rect, |node| {
            node.value = Some(format_hex(color.to_srgb_u8(), alpha));
            node.say_its_name();
        });

        in_hsv(ui);
        let hovered = ui.contains_pointer(trigger_rect);
        let pointer_pressed = ui.ctx().input.pointer_pressed;
        let pointer_pos = ui.ctx().input.pointer_pos;
        if hovered {
            ui.ctx_mut()
                .set_cursor_icon(crate::context::CursorIcon::Pointer);
        }

        let was_open = ui
            .ctx()
            .memory
            .get(id)
            .map(|m| m.bool_state)
            .unwrap_or(false);
        let (focused, activated) = super::tab_stop_interact(ui, id);
        let mut is_open = was_open;
        if (pointer_pressed && hovered) || activated {
            is_open = !is_open;
        }

        // ── HSV working state, re-derived when the color changed externally.
        let cur = self.color.to_srgb_u8();
        let mut hsv = ui
            .ctx()
            .memory
            .data_get::<PickerHsv>(id)
            .copied()
            .unwrap_or_else(|| derive_hsv(cur, None));
        if hsv.srgb != [cur[0], cur[1], cur[2]] {
            hsv = derive_hsv(cur, Some(hsv));
        }

        swatch(ui, trigger_rect, color, hovered, is_open);
        if focused && !is_open {
            ui.painter()
                .focus_ring(trigger_rect, style.rounding.widget, &style);
        }

        // ── Popup.
        if is_open {
            let popup_w = SV_W + 16.0;
            let popup_area_id = id.with("popup_area");
            let pos_id = id.with("popup_pos");
            let grip_id = id.with("grip");
            if !was_open {
                // Fresh open: forget any dragged-to position.
                ui.ctx_mut().memory.data_remove::<Pos2>(pos_id);
                let before = Before((!self.mixed.contains(&true)).then_some(*self.color));
                ui.ctx_mut().memory.data_insert(id, before);
                if activated {
                    ui.ctx_mut().memory.focus_scope_requested = Some(popup_area_id);
                }
            }

            // Default placement flips/clamps to stay on screen; a drag on
            // the grip overrides it until the popup is reopened.
            let default_pos = match ui.panel_of_rows() {
                Some(panel) if panel.min.x >= popup_w + 12.0 => {
                    Pos2::new(panel.min.x - popup_w - 8.0, trigger_rect.min.y)
                }
                _ => super::popup_pos(
                    ui,
                    popup_area_id,
                    trigger_rect,
                    ui.clip_rect(),
                    popup_w,
                    POPUP_H,
                    2.0,
                ),
            };
            let mut popup_pos = ui
                .ctx_mut()
                .memory
                .data_get_mut::<Pos2>(pos_id)
                .map(|pos| *pos)
                .unwrap_or(default_pos);

            // Grip drag (uses this frame's pre-layout position, so the
            // popup follows the pointer without a frame of lag).
            let grip_h = if self.title.is_empty() {
                GRIP_H
            } else {
                TITLE_H
            };
            let grip_rect = Rect::from_min_size(popup_pos, Vec2::new(popup_w, grip_h));
            // The grip lives on the popup's floating area (and may sit
            // outside the panel's clip), so hit-test in that context.
            let (saved_area, saved_clip) = (ui.area(), ui.clip_rect());
            ui.set_area(Some(popup_area_id));
            ui.set_clip(ui.ctx().screen_rect());
            ui.name_next("grip");
            let grip_resp = ui.interact(grip_id, grip_rect);
            ui.set_area(saved_area);
            ui.set_clip(saved_clip);
            if grip_resp.hovered || grip_resp.pressed {
                ui.ctx_mut().set_cursor_icon(if grip_resp.pressed {
                    crate::context::CursorIcon::Grabbing
                } else {
                    crate::context::CursorIcon::Grab
                });
            }
            if pointer_pressed
                && grip_resp.hovered
                && let Some(p) = pointer_pos
            {
                ui.ctx_mut()
                    .memory
                    .data_insert(grip_id, GripDrag { last: p });
            }
            if grip_resp.pressed
                && let Some(p) = pointer_pos
                && let Some(st) = ui.ctx_mut().memory.data_get_mut::<GripDrag>(grip_id)
            {
                let (dx, dy) = (p.x - st.last.x, p.y - st.last.y);
                st.last = p;
                popup_pos = Pos2::new(popup_pos.x + dx, popup_pos.y + dy);
            }
            if ui.ctx().input.pointer_released {
                ui.ctx_mut().memory.data_remove::<GripDrag>(grip_id);
            }

            // Keep the whole popup inside the screen even while dragging.
            let popup_h = ui
                .ctx()
                .memory
                .area(popup_area_id)
                .map(|a| a.size.y)
                .filter(|h| *h > 0.0)
                .unwrap_or(POPUP_H);
            let screen = ui.ctx().screen_rect();
            popup_pos.x = popup_pos
                .x
                .min(screen.max.x - popup_w - 4.0)
                .max(screen.min.x + 4.0);
            popup_pos.y = popup_pos
                .y
                .min(screen.max.y - popup_h - 4.0)
                .max(screen.min.y + 4.0);
            if popup_pos != default_pos {
                ui.ctx_mut().memory.data_insert(pos_id, popup_pos);
            }

            let body_pos = Pos2::new(popup_pos.x, popup_pos.y + grip_h);
            let scratch_rect = Rect::from_min_size(body_pos, Vec2::new(popup_w, 600.0));
            let body_start_main = ui.ctx().paint.len();
            let overlay_start = ui.ctx().overlay_paint.len();

            let had_keys = ui.ctx().memory.focused_widget;
            let escaped = ui.ctx().is_escaped(popup_area_id);
            ui.ctx_mut().escape_is_for(popup_area_id);
            if escaped {
                // A number that somebody types in the popup hears of it too, and drops its text.
                ui.ctx_mut().input.key_presses.push(KeyPress {
                    key: Key::Escape,
                    modifiers: Modifiers::empty(),
                    repeat: false,
                });
            }
            let used_h = {
                let Ui { ctx, text, .. } = ui;
                let opts = UiOptions {
                    padding: Vec2::new(8.0, 8.0),
                    spacing: ROW_GAP,
                };
                let mut inner = Ui::with_root(
                    ctx,
                    text,
                    scratch_rect,
                    Direction::TopDown,
                    opts,
                    id.with("popup"),
                );
                inner.set_area(Some(popup_area_id));
                self.popup_body(&mut inner, id, &mut hsv);
                inner.used_rect().height()
            };
            if escaped {
                ui.ctx_mut().input.consume_key(Key::Escape);
            }

            let drained: Vec<PaintCmd> = ui.ctx_mut().paint.drain(body_start_main..).collect();
            // Tooltips of what is in it, which go over it.
            let tips: Vec<PaintCmd> = ui.ctx_mut().overlay_paint.drain(overlay_start..).collect();
            let popup_rect =
                Rect::from_min_size(popup_pos, Vec2::new(popup_w, grip_h + used_h + 16.0));
            ui.ctx_mut().overlay_paint.push(PaintCmd::Rrect(
                RectShape::fill(
                    popup_rect,
                    style.rounding.panel,
                    style
                        .palette
                        .elevated
                        .with_alpha(style.palette.popover_alpha),
                )
                .with_stroke(style.metrics.border, style.palette.stroke_strong),
            ));
            // Grip bar: darker strip with the title, or a centered drag handle.
            let grip_rect = Rect::from_min_size(popup_pos, Vec2::new(popup_w, grip_h));
            ui.ctx_mut()
                .overlay_paint
                .push(PaintCmd::Rrect(RectShape::fill(
                    grip_rect.shrink(1.0),
                    style.rounding.widget,
                    style.palette.active,
                )));
            let c = grip_rect.center();
            if !self.title.is_empty() {
                let below = ui.ctx().paint.len();
                let mut painter = ui.painter();
                let title = painter.elide(self.title, font, popup_w - 16.0, Elide::End);
                let high = painter.measure_text(&title, font, None).y;
                let at = Pos2::new(grip_rect.min.x + 8.0, c.y - high * 0.5);
                painter.text(at, &title, font, style.palette.text, None);
                let title = ui.ctx_mut().paint.split_off(below);
                ui.ctx_mut().overlay_paint.extend(title);
            }
            let lines: &[f32] = if self.title.is_empty() {
                &[-2.0, 2.0]
            } else {
                &[]
            };
            for &dy in lines {
                ui.ctx_mut().overlay_paint.push(PaintCmd::Line {
                    from: Pos2::new(c.x - 12.0, c.y + dy),
                    to: Pos2::new(c.x + 12.0, c.y + dy),
                    width: 1.0,
                    color: style.palette.text_secondary,
                });
            }
            ui.ctx_mut().overlay_paint.extend(drained);
            ui.ctx_mut().overlay_paint.extend(tips);

            let area =
                ui.ctx_mut()
                    .memory
                    .area_entry(popup_area_id, popup_rect.min, Order::Tooltip);
            area.pos = popup_rect.min;
            area.size = popup_rect.size();

            // While the eyedropper is armed the popup must survive clicks
            // anywhere (that's the pick) and Esc (that's the cancel).
            let dropper_armed = self.eyedropper.as_deref().is_some_and(|e| e.active);

            if ui.ctx().memory.popup_close_requested {
                is_open = false;
            }
            if !dropper_armed && escaped {
                is_open = false;
                let memory = &mut ui.ctx_mut().memory;
                let inside = memory.focusable_in(popup_area_id);
                if had_keys.is_some_and(|it| inside.contains(&it)) {
                    memory.focused_widget = Some(id);
                }
            }
            if !dropper_armed
                && pointer_pressed
                && let Some(p) = pointer_pos
                && !trigger_rect.contains(p)
                && !popup_rect.contains(p)
            {
                is_open = false;
            }

            // ── Eyedropper: cancel / pick / magnifier while armed.
            if let Some(eye) = self.eyedropper.as_deref_mut()
                && eye.active
            {
                ui.ctx_mut()
                    .set_cursor_icon(crate::context::CursorIcon::Crosshair);
                let right = ui.ctx().input.right_pressed;
                if eye.cancelled || escaped || right {
                    eye.active = false;
                } else if eye.picked {
                    if let Some([r, g, b]) = eye.center_color() {
                        let a = self.color.a;
                        *self.color = Color::from_srgb_u8(r, g, b, 255).with_alpha(a);
                        hsv = derive_hsv(self.color.to_srgb_u8(), Some(hsv));
                        self.edited[..3].fill(true);
                    }
                    eye.active = false;
                } else if let Some(p) = pointer_pos {
                    paint_magnifier(ui, eye, p);
                }
                eye.picked = false;
                eye.cancelled = false;
                eye.is_wanted = true;
            }
        }
        ui.end_scope();

        ui.ctx_mut().memory.data_insert(id, hsv);
        let mem = ui.ctx_mut().memory.get_or_default(id);
        mem.seen_this_frame = true;
        mem.last_rect = trigger_rect;
        mem.bool_state = is_open;

        Response {
            id,
            rect: trigger_rect,
            hovered,
            pressed: false,
            clicked: (pointer_pressed && hovered) || activated,
            hover_anim: if hovered { 1.0 } else { 0.0 },
            press_anim: 0.0,
        }
    }

    fn popup_body(&mut self, ui: &mut Ui, id: Id, hsv: &mut PickerHsv) {
        let style = ui.style();
        let text_dim = style.palette.text_secondary;

        // ── SV square.
        let sq = ui.allocate(Vec2::new(SV_W, SV_H));
        ui.name_next("saturation");
        let sq_resp = ui.interact(id.with("sv"), sq);
        if sq_resp.pressed
            && let Some(p) = ui.ctx().input.pointer_pos
        {
            hsv.s = ((p.x - sq.min.x) / sq.width()).clamp(0.0, 1.0);
            hsv.v = 1.0 - ((p.y - sq.min.y) / sq.height()).clamp(0.0, 1.0);
            self.apply_hsv(hsv);
        }
        paint_sv_square(&mut ui.ctx_mut().paint, sq, hsv.h);
        let cursor = Pos2::new(
            sq.min.x + hsv.s * sq.width(),
            sq.min.y + (1.0 - hsv.v) * sq.height(),
        );
        push_ring(&mut ui.ctx_mut().paint, cursor, 6.0);

        // ── Hue bar.
        let hue = ui.allocate(Vec2::new(SV_W, HUE_H));
        ui.name_next("hue");
        let hue_resp = ui.interact(id.with("hue"), hue);
        if hue_resp.pressed
            && let Some(p) = ui.ctx().input.pointer_pos
        {
            hsv.h = ((p.x - hue.min.x) / hue.width()).clamp(0.0, 1.0) * 360.0;
            self.apply_hsv(hsv);
        }
        paint_hue_bar(&mut ui.ctx_mut().paint, hue);
        push_bar_cursor(&mut ui.ctx_mut().paint, hue, hsv.h / 360.0);

        // ── Alpha bar.
        if self.alpha {
            let bar = ui.allocate(Vec2::new(SV_W, BAR_H));
            ui.name_next("alpha");
            let resp = ui.interact(id.with("alpha"), bar);
            if resp.pressed
                && let Some(p) = ui.ctx().input.pointer_pos
            {
                self.color.a = ((p.x - bar.min.x) / bar.width()).clamp(0.0, 1.0);
                self.edited[3] = true;
            }
            push_checker(&mut ui.ctx_mut().paint, bar, 6.0);
            let opaque = self.color.with_alpha(1.0);
            ui.ctx_mut().paint.push(PaintCmd::GradientQuad {
                rect: bar,
                colors: [
                    opaque.with_alpha(0.0),
                    opaque,
                    opaque,
                    opaque.with_alpha(0.0),
                ],
            });
            ui.ctx_mut().paint.push(PaintCmd::Rrect(RectShape {
                rect: bar,
                rounding: Rounding::same(2.0),
                fill: None,
                stroke: Some(crate::paint::Stroke {
                    width: 1.0,
                    color: style.palette.stroke,
                }),
                shadow: None,
                glow: None,
                translucent: false,
            }));
            push_bar_cursor(&mut ui.ctx_mut().paint, bar, self.color.a);
        }

        let height = style.metrics.control_height;
        ui.row(height, |ui| {
            self.compare(ui, id, hsv);
            self.hex_field(ui, id, hsv);

            // ── Pipette button (arms the eyedropper).
            if let Some(eye) = self.eyedropper.as_deref_mut() {
                let btn = ui.allocate(Vec2::splat(height));
                ui.name_next("dropper");
                let resp = ui.interact(id.with("dropper"), btn);
                if resp.hovered {
                    ui.ctx_mut()
                        .set_cursor_icon(crate::context::CursorIcon::Pointer);
                }
                let fill = if eye.active || resp.pressed {
                    style.palette.accent_active.with_alpha(0.35)
                } else if resp.hovered {
                    style.palette.active
                } else {
                    style.palette.hover
                };
                let stroke = if eye.active {
                    style.palette.accent_active
                } else {
                    style.palette.stroke
                };
                ui.ctx_mut().paint.push(PaintCmd::Rrect(
                    RectShape::fill(btn, Rounding::same(3.0), fill).with_stroke(1.0, stroke),
                ));
                if let Some(tex) = self.eyedropper_icon {
                    ui.ctx_mut().paint.push(PaintCmd::Image {
                        rect: btn.shrink(3.0),
                        uv_min: Pos2::new(0.0, 0.0),
                        uv_max: Pos2::new(1.0, 1.0),
                        tint: Color::WHITE,
                        texture: tex,
                    });
                } else {
                    // Fallback pipette glyph: diagonal barrel + tip.
                    let c = btn.center();
                    let paint = &mut ui.ctx_mut().paint;
                    paint.push(PaintCmd::Line {
                        from: Pos2::new(c.x + 4.0, c.y - 4.0),
                        to: Pos2::new(c.x - 2.0, c.y + 2.0),
                        width: 2.5,
                        color: text_dim,
                    });
                    paint.push(PaintCmd::Line {
                        from: Pos2::new(c.x - 2.0, c.y + 2.0),
                        to: Pos2::new(c.x - 5.0, c.y + 5.0),
                        width: 1.0,
                        color: text_dim,
                    });
                }
                if resp.clicked {
                    eye.active = true;
                    eye.is_wanted = true;
                }
                show_tooltip_for(ui, btn, "Pick a color from the screen");
            }
        });
        self.number_fields(ui, hsv);

        // ── Cached swatches (Unreal-style saved colors).
        if let Some(swatches) = self.swatches.as_deref_mut() {
            ui.separator();
            let save = ui.row(height, |ui| {
                Label::new("Saved colors").color(text_dim).show(ui);
                ui.name_next("save swatch");
                Button::add(ui, "Add Color")
                    .tooltip("Save this color")
                    .show(ui)
                    .clicked
            });
            if save {
                let cur = *self.color;
                swatches.retain(|s| s.to_srgb_u8() != cur.to_srgb_u8());
                swatches.insert(0, cur);
                swatches.truncate(MAX_SWATCHES);
            }
            if swatches.is_empty() {
                return;
            }
            let per_row = ((SV_W + CHIP_GAP) / (CHIP + CHIP_GAP)).floor() as usize;
            let count = swatches.len();
            let rows = count.div_ceil(per_row);
            let block = ui.allocate(Vec2::new(SV_W, rows as f32 * (CHIP + CHIP_GAP) - CHIP_GAP));

            let chip_rect = |i: usize| {
                let (row, col) = (i / per_row, i % per_row);
                Rect::from_min_size(
                    Pos2::new(
                        block.min.x + col as f32 * (CHIP + CHIP_GAP),
                        block.min.y + row as f32 * (CHIP + CHIP_GAP),
                    ),
                    Vec2::splat(CHIP),
                )
            };

            let right_pressed = ui.ctx().input.right_pressed;
            let mut remove: Option<usize> = None;
            let mut apply: Option<Color> = None;
            for (i, swatch) in swatches.iter().enumerate() {
                let rect = chip_rect(i);
                ui.name_next(&format!("swatch{i}"));
                let resp = ui.interact(id.with(("swatch", i)), rect);
                if swatch.a < 1.0 {
                    push_checker(&mut ui.ctx_mut().paint, rect.shrink(1.0), 4.0);
                }
                let stroke = if resp.hovered {
                    style.palette.accent_active
                } else {
                    style.palette.stroke
                };
                ui.ctx_mut().paint.push(PaintCmd::Rrect(
                    RectShape::fill(rect, Rounding::same(3.0), *swatch).with_stroke(1.0, stroke),
                ));
                show_tooltip_for(ui, rect, "Use this color\nRight-click removes it");
                if resp.clicked {
                    apply = Some(*swatch);
                }
                if right_pressed && resp.hovered {
                    remove = Some(i);
                }
            }
            if let Some(i) = remove {
                swatches.remove(i);
            }
            if let Some(color) = apply {
                self.apply(color, hsv);
            }
        }
    }

    /// The color from before, which is a button, and the one of now right beside it: only side by
    /// side one sees a small difference.
    fn compare(&mut self, ui: &mut Ui, id: Id, hsv: &mut PickerHsv) {
        let style = ui.style();
        let rect = ui.allocate(Vec2::new(COMPARE_W, style.metrics.control_height));
        let before = ui
            .ctx_mut()
            .memory
            .data_get_mut::<Before>(id)
            .and_then(|it| it.0);
        let swatch = |ui: &mut Ui, place: Rect, color: Color| {
            if self.alpha && color.a < 1.0 {
                push_checker(&mut ui.ctx_mut().paint, place.shrink(1.0), 5.0);
            }
            ui.painter().rect_filled(place, 0.0, color);
        };
        let edge = |ui: &mut Ui, place: Rect| {
            ui.painter().rect_stroke(
                place,
                style.rounding.small,
                1.0,
                style.palette.stroke_strong,
            );
        };
        let Some(before) = before else {
            swatch(ui, rect, *self.color);
            edge(ui, rect);
            return;
        };
        // Apart, so that one sees two also where they are the same.
        let at = Pos2::new(rect.min.x, rect.center().y - COMPARE * 0.5);
        let left = Rect::from_min_size(at, Vec2::splat(COMPARE));
        let right = left.translate(Vec2::new(COMPARE + COMPARE_GAP, 0.0));
        for (place, color) in [(left, before), (right, *self.color)] {
            swatch(ui, place, color);
            edge(ui, place);
        }
        ui.name_next("before");
        let (back, focused) = ui.interact_tab_stop(id.with("before"), left);
        let hex = format_hex(before.to_srgb_u8(), self.alpha);
        let tip = Tooltip::new(format!("Before \u{b7} click to go back\n{hex}"));
        if focused {
            ui.painter().focus_ring(left, style.rounding.small, &style);
            tip.show_focused(ui, left);
        } else {
            tip.show_for(ui, left);
        }
        if back.hovered {
            ui.ctx_mut()
                .set_cursor_icon(crate::context::CursorIcon::Pointer);
            ui.painter()
                .rect_stroke(left, style.rounding.small, 1.0, style.palette.text);
        }
        show_tooltip_for(ui, right, "Now");
        if back.clicked {
            self.apply(before, hsv);
        }
    }

    fn hex_field(&mut self, ui: &mut Ui, id: Id, hsv: &mut PickerHsv) {
        let hex_id = id.with("hex");
        let kept = ui.ctx_mut().memory.data_remove::<String>(hex_id);
        let mut text = kept.unwrap_or_else(|| format_hex(self.color.to_srgb_u8(), self.alpha));
        let room = SV_W - COMPARE_W - ROW_GAP;
        let dropper = match self.eyedropper {
            Some(_) => ui.style().metrics.control_height + ROW_GAP,
            None => 0.0,
        };
        ui.name_next("hex");
        let out = TextEdit::new(&mut text).width(room - dropper).show_full(ui);
        if out.submitted
            && let Some(c) = parse_hex(&text, self.alpha, self.color.a)
        {
            *self.color = c;
            *hsv = derive_hsv(self.color.to_srgb_u8(), Some(*hsv));
            self.edited[..3].fill(true);
            // Six digits say nothing of the alpha.
            self.edited[3] |= text.trim().trim_start_matches('#').len() == 8;
        }
        if !out.focused {
            text = format_hex(self.color.to_srgb_u8(), self.alpha);
        }
        ui.ctx_mut().memory.data_insert(hex_id, text);
    }

    /// Red, green and blue as in the hex digits, or hue, saturation and value.
    fn number_fields(&mut self, ui: &mut Ui, hsv: &mut PickerHsv) {
        const MODES: [&str; 2] = ["RGB", "HSV"];
        let height = ui.style().metrics.control_height;
        let mut is_hsv = in_hsv(ui).0;
        let size = Vec2::new(segmented_width(ui, &MODES), height);
        let rect = ui.allocate(size);
        if let Some(at) =
            SegmentedControl::new("numbers", &MODES).show(ui, rect, usize::from(is_hsv))
        {
            is_hsv = at == 1;
            in_hsv(ui).0 = is_hsv;
        }

        let srgb = self.color.to_srgb_u8().map(f32::from);
        let (letters, units, mut values, most) = match is_hsv {
            true => (
                ["H", "S", "V", "A"],
                ["\u{B0}", "%", "%", ""],
                [hsv.h, hsv.s * 100.0, hsv.v * 100.0, srgb[3]],
                [360.0, 100.0, 100.0, 255.0],
            ),
            false => (["R", "G", "B", "A"], [""; 4], srgb, [255.0; 4]),
        };
        let mut mixed = self.mixed;
        if is_hsv {
            // Each of the three comes from all of red, green and blue.
            mixed[..3].fill(self.mixed[..3].contains(&true));
        }
        let count = if self.alpha { 4 } else { 3 };
        let width = (SV_W - ROW_GAP * (count - 1) as f32) / count as f32 - LETTER_W;
        let mut changed = [false; 4];
        ui.row(height, |ui| {
            for i in 0..count {
                ui.set_spacing(0.0);
                letter(ui, letters[i]);
                ui.set_spacing(ROW_GAP);
                // They are `r`, `g`, `b` and `a`, or `h`, `s` and `v`, under the swatch.
                ui.name_next(&letters[i].to_lowercase());
                let field = DragValue::new(&mut values[i]).range(0.0..=most[i]);
                let field = field.unit(units[i]).speed(1.0).decimals(0);
                let field = field.width(width).mixed(mixed[i]);
                changed[i] = field.show_full(ui).changed;
            }
        });
        if changed[3] {
            self.color.a = values[3] / 255.0;
            self.edited[3] = true;
        }
        if !changed[..3].contains(&true) {
            return;
        }
        if is_hsv {
            (hsv.h, hsv.s, hsv.v) = (values[0], values[1] / 100.0, values[2] / 100.0);
            self.apply_hsv(hsv);
        } else {
            let [r, g, b, _] = values.map(|value| value.round() as u8);
            *self.color = Color::from_srgb_u8(r, g, b, 255).with_alpha(self.color.a);
            *hsv = derive_hsv(self.color.to_srgb_u8(), Some(*hsv));
            for (edited, changed) in self.edited.iter_mut().zip(changed) {
                *edited |= changed;
            }
        }
    }

    /// A color that was kept: from before, or a saved one.
    fn apply(&mut self, color: Color, hsv: &mut PickerHsv) {
        let alpha = if self.alpha { color.a } else { self.color.a };
        *self.color = color.with_alpha(alpha);
        self.edited[..3].fill(true);
        self.edited[3] |= self.alpha;
        *hsv = derive_hsv(self.color.to_srgb_u8(), Some(*hsv));
    }

    fn apply_hsv(&mut self, hsv: &mut PickerHsv) {
        let a = self.color.a;
        *self.color = hsv_to_color(hsv.h, hsv.s, hsv.v).with_alpha(a);
        let s = self.color.to_srgb_u8();
        hsv.srgb = [s[0], s[1], s[2]];
        self.edited[..3].fill(true);
    }
}

/// The color when the picker opened. None if it stood for several.
#[derive(Clone, Copy)]
struct Before(Option<Color>);

/// The numbers of the pickers are hue, saturation and value.
#[derive(Clone, Copy)]
struct InHsv(bool);

/// One choice for all pickers. It is kept as long as one of their swatches is drawn.
fn in_hsv<'a>(ui: &'a mut Ui) -> &'a mut InHsv {
    let id = Id::new("color picker numbers");
    let memory = &mut ui.ctx_mut().memory;
    memory.data_get_or_insert_with(id, || InHsv(false))
}

/// In the middle of the height of the field behind it.
fn letter(ui: &mut Ui, text: &str) {
    let style = ui.style();
    let place = ui.allocate(Vec2::new(LETTER_W, style.metrics.control_height));
    let mut painter = ui.painter();
    let height = painter.measure_text(text, style.fonts.body, None).y;
    let at = Pos2::new(place.min.x, place.center().y - height * 0.5);
    painter.text(
        at,
        text,
        style.fonts.body,
        style.palette.text_secondary,
        None,
    );
}

/// Zoomed pixel grid + live color readout following the cursor while the
/// eyedropper is armed, drawn on the overlay and kept inside the screen.
fn paint_magnifier(ui: &mut Ui, eye: &EyedropperState, pointer: Pos2) {
    let side = eye.patch_side;
    if side == 0 || eye.patch.len() != side * side {
        return;
    }
    const CELL: f32 = 9.0;
    const PAD: f32 = 4.0;
    const LABEL_H: f32 = 18.0;
    let style = ui.style();
    let grid = side as f32 * CELL;
    let size = Vec2::new(grid + PAD * 2.0, grid + LABEL_H + PAD * 2.0);

    let screen = ui.ctx().screen_rect();
    let margin = 4.0;
    let x = (pointer.x + 16.0)
        .min(screen.max.x - size.x - margin)
        .max(screen.min.x + margin);
    let mut y = pointer.y + 16.0;
    if y + size.y > screen.max.y - margin {
        y = pointer.y - 16.0 - size.y;
    }
    let y = y.max(screen.min.y + margin);
    let rect = Rect::from_min_size(Pos2::new(x, y), size);

    ui.ctx_mut().overlay_paint.push(PaintCmd::Rrect(
        RectShape::fill(
            rect,
            style.rounding.panel,
            style
                .palette
                .elevated
                .with_alpha(style.palette.popover_alpha),
        )
        .with_stroke(style.metrics.border, style.palette.stroke_strong),
    ));

    let grid_min = Pos2::new(rect.min.x + PAD, rect.min.y + PAD);
    {
        let paint = &mut ui.ctx_mut().overlay_paint;
        for j in 0..side {
            for i in 0..side {
                let [r, g, b] = eye.patch[j * side + i];
                let cell = Rect::from_min_size(
                    Pos2::new(grid_min.x + i as f32 * CELL, grid_min.y + j as f32 * CELL),
                    Vec2::splat(CELL),
                );
                paint.push(PaintCmd::Rect {
                    rect: cell,
                    color: Color::from_srgb_u8(r, g, b, 255),
                });
            }
        }
        // Center-pixel reticle: black outer + white inner ring.
        let c = (side / 2) as f32;
        let center = Rect::from_min_size(
            Pos2::new(grid_min.x + c * CELL, grid_min.y + c * CELL),
            Vec2::splat(CELL),
        );
        for (grow, color) in [(1.0, Color::rgba(0.0, 0.0, 0.0, 0.8)), (0.0, Color::WHITE)] {
            paint.push(PaintCmd::Rrect(RectShape {
                rect: Rect {
                    min: Pos2::new(center.min.x - grow, center.min.y - grow),
                    max: Pos2::new(center.max.x + grow, center.max.y + grow),
                },
                rounding: Rounding::same(0.0),
                fill: None,
                stroke: Some(crate::paint::Stroke { width: 1.0, color }),
                shadow: None,
                glow: None,
                translucent: false,
            }));
        }
    }

    // Readout row: swatch of the center pixel + its hex value.
    if let Some([r, g, b]) = eye.center_color() {
        let sw = Rect::from_min_size(
            Pos2::new(grid_min.x, rect.max.y - PAD - 14.0),
            Vec2::splat(14.0),
        );
        ui.ctx_mut().overlay_paint.push(PaintCmd::Rrect(
            RectShape::fill(sw, Rounding::same(3.0), Color::from_srgb_u8(r, g, b, 255))
                .with_stroke(1.0, style.palette.stroke),
        ));
        let hex = format!("#{:02X}{:02X}{:02X}", r, g, b);
        let font = style.fonts.small;
        let text_color = style.palette.text;
        let Ui { ctx, text, .. } = ui;
        text.add_text(
            &mut ctx.overlay_paint,
            &hex,
            font,
            Pos2::new(sw.max.x + 6.0, sw.min.y + 1.0),
            text_color,
            None,
        );
    }
}

/// Derive HSV from 8-bit sRGB, preserving hue (and saturation at v=0) from
/// `prev` when the RGB value is degenerate.
fn derive_hsv(srgb: [u8; 4], prev: Option<PickerHsv>) -> PickerHsv {
    let r = srgb[0] as f32 / 255.0;
    let g = srgb[1] as f32 / 255.0;
    let b = srgb[2] as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let v = max;
    let mut s = if max > 0.0 { d / max } else { 0.0 };
    let mut h = if d <= f32::EPSILON {
        prev.map(|p| p.h).unwrap_or(0.0)
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    if v <= f32::EPSILON
        && let Some(p) = prev
    {
        s = p.s;
        h = p.h;
    }
    PickerHsv {
        h,
        s,
        v,
        srgb: [srgb[0], srgb[1], srgb[2]],
    }
}

fn hsv_to_color(h: f32, s: f32, v: f32) -> Color {
    let h = h.rem_euclid(360.0) / 60.0;
    let i = h.floor();
    let f = h - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    Color::from_srgb_u8(
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
        255,
    )
}

pub(super) fn format_hex(srgb: [u8; 4], alpha: bool) -> String {
    if alpha {
        format!(
            "#{:02X}{:02X}{:02X}{:02X}",
            srgb[0], srgb[1], srgb[2], srgb[3]
        )
    } else {
        format!("#{:02X}{:02X}{:02X}", srgb[0], srgb[1], srgb[2])
    }
}

pub(super) fn parse_hex(text: &str, alpha: bool, cur_a: f32) -> Option<Color> {
    let t = text.trim().trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(t.get(i * 2..i * 2 + 2)?, 16).ok();
    match t.len() {
        6 => {
            let mut c = Color::from_srgb_u8(byte(0)?, byte(1)?, byte(2)?, 255);
            c.a = cur_a;
            Some(c)
        }
        8 if alpha => Some(Color::from_srgb_u8(byte(0)?, byte(1)?, byte(2)?, byte(3)?)),
        _ => None,
    }
}

/// SV gradient as an 8×8 grid of [`PaintCmd::GradientQuad`]s — interpolation
/// is per-triangle, so subdividing hides the diagonal seam.
fn paint_sv_square(paint: &mut Vec<PaintCmd>, rect: Rect, h: f32) {
    const SUB: usize = 8;
    let cw = rect.width() / SUB as f32;
    let ch = rect.height() / SUB as f32;
    for j in 0..SUB {
        for i in 0..SUB {
            let s0 = i as f32 / SUB as f32;
            let s1 = (i + 1) as f32 / SUB as f32;
            let v0 = 1.0 - j as f32 / SUB as f32;
            let v1 = 1.0 - (j + 1) as f32 / SUB as f32;
            let cell = Rect::from_min_size(
                Pos2::new(rect.min.x + i as f32 * cw, rect.min.y + j as f32 * ch),
                Vec2::new(cw, ch),
            );
            paint.push(PaintCmd::GradientQuad {
                rect: cell,
                colors: [
                    hsv_to_color(h, s0, v0),
                    hsv_to_color(h, s1, v0),
                    hsv_to_color(h, s1, v1),
                    hsv_to_color(h, s0, v1),
                ],
            });
        }
    }
}

/// Hue spectrum as 6 exact gradient segments (red→yellow→green→cyan→blue→magenta→red).
fn paint_hue_bar(paint: &mut Vec<PaintCmd>, rect: Rect) {
    let seg_w = rect.width() / 6.0;
    for i in 0..6 {
        let h0 = i as f32 * 60.0;
        let h1 = h0 + 60.0;
        let c0 = hsv_to_color(h0, 1.0, 1.0);
        let c1 = hsv_to_color(h1, 1.0, 1.0);
        let seg = Rect::from_min_size(
            Pos2::new(rect.min.x + i as f32 * seg_w, rect.min.y),
            Vec2::new(seg_w, rect.height()),
        );
        paint.push(PaintCmd::GradientQuad {
            rect: seg,
            colors: [c0, c1, c1, c0],
        });
    }
}

/// Small circular cursor: dark outer ring + white inner ring, readable on
/// any underlying color.
fn push_ring(paint: &mut Vec<PaintCmd>, center: Pos2, radius: f32) {
    for (r, w, color) in [
        (radius, 1.0, Color::rgba(0.0, 0.0, 0.0, 0.8)),
        (radius - 1.0, 2.0, Color::WHITE),
    ] {
        paint.push(PaintCmd::Rrect(RectShape {
            rect: Rect::from_center_size(center, Vec2::splat(r * 2.0)),
            rounding: Rounding::same(r),
            fill: None,
            stroke: Some(crate::paint::Stroke { width: w, color }),
            shadow: None,
            glow: None,
            translucent: false,
        }));
    }
}

/// Vertical pick line on a horizontal bar at normalized position `t`.
fn push_bar_cursor(paint: &mut Vec<PaintCmd>, bar: Rect, t: f32) {
    let x = (bar.min.x + t * bar.width()).clamp(bar.min.x + 2.0, bar.max.x - 2.0);
    let rect = Rect::from_center_size(
        Pos2::new(x, bar.center().y),
        Vec2::new(5.0, bar.height() + 4.0),
    );
    paint.push(PaintCmd::Rrect(RectShape {
        rect,
        rounding: Rounding::same(2.0),
        fill: Some(Color::WHITE),
        // Dark, so that it is seen on yellow and cyan, too.
        stroke: Some(crate::paint::Stroke {
            width: 1.5,
            color: Color::rgba(0.0, 0.0, 0.0, 0.9),
        }),
        shadow: None,
        glow: None,
        translucent: false,
    }));
}

/// Gray checkerboard signalling transparency, drawn as unrounded rects
/// (callers paint it under a rounded fill, inset so corners don't leak).
fn push_checker(paint: &mut Vec<PaintCmd>, rect: Rect, cell: f32) {
    let light = Color::from_srgb_u8(180, 180, 180, 255);
    let dark = Color::from_srgb_u8(110, 110, 110, 255);
    paint.push(PaintCmd::Rect { rect, color: light });
    let cols = (rect.width() / cell).ceil() as usize;
    let rows = (rect.height() / cell).ceil() as usize;
    for j in 0..rows {
        for i in 0..cols {
            if (i + j) % 2 == 0 {
                continue;
            }
            let min = Pos2::new(rect.min.x + i as f32 * cell, rect.min.y + j as f32 * cell);
            let max = Pos2::new(
                (min.x + cell).min(rect.max.x),
                (min.y + cell).min(rect.max.y),
            );
            paint.push(PaintCmd::Rect {
                rect: Rect { min, max },
                color: dark,
            });
        }
    }
}
