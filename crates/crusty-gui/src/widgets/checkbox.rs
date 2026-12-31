use crate::animation::approach_half_life;
use crate::context::Ui;
use crate::math::{Color, Pos2, Rect, Vec2};
use crate::paint::{PaintCmd, RectShape};
use crate::response::Response;

pub struct Checkbox<'a> {
    value: &'a mut bool,
    label: String,
    mixed: bool,
    enabled: bool,
}

impl<'a> Checkbox<'a> {
    pub fn new(value: &'a mut bool, label: impl Into<String>) -> Self {
        Self {
            value,
            label: label.into(),
            mixed: false,
            enabled: true,
        }
    }

    /// Mixed/indeterminate: a quiet box with a dash instead of a check
    /// (multi-selection with differing values). Clicking resolves to
    /// checked.
    pub fn mixed(mut self, mixed: bool) -> Self {
        self.mixed = mixed;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let style = ui.style();
        let id = ui.alloc_id(&self.label);
        let box_size = style.sizes.checkbox;
        let gap = style.spacing.box_label_gap;
        let label_size = ui.text_mut().measure(&self.label, style.fonts.body, None);
        let total = Vec2::new(box_size + gap + label_size.x, box_size.max(label_size.y));
        let rect = ui.allocate(total);

        let hovered = self.enabled && ui.contains_pointer(target(rect));
        let pointer_pressed = ui.ctx().input.pointer_pressed;
        let pointer_released = ui.ctx().input.pointer_released;
        let pointer_down = ui.ctx().input.pointer_down;
        let active_id = ui.ctx().memory.active_widget;
        if pointer_pressed && hovered {
            ui.ctx_mut().memory.active_widget = Some(id);
        }
        let is_active = self.enabled && (active_id == Some(id) || (pointer_pressed && hovered));
        let pressed = is_active && pointer_down;
        let mut clicked = false;
        if pointer_released && is_active && hovered {
            clicked = true;
        }
        let (focused, activated) = crate::widgets::focus_interact(ui, id, clicked);
        if self.enabled && activated {
            clicked = true;
        }
        if clicked {
            // A mixed box resolves to checked on the first click.
            *self.value = if self.mixed { true } else { !*self.value };
        }

        let on = *self.value || self.mixed;
        let dt = ui.ctx().dt();
        let target_hover = if hovered { 1.0 } else { 0.0 };
        let target_press = if pressed { 1.0 } else { 0.0 };
        let target_check = if on { 1.0 } else { 0.0 };
        let is_new = ui.ctx().memory.get(id).is_none();
        let mem = ui.ctx_mut().memory.get_or_default(id);
        if is_new {
            // One that was on before it came into view does not turn on now.
            mem.aux_anim = target_check;
        }
        mem.seen_this_frame = true;
        mem.last_rect = rect;
        mem.hover_anim = approach_half_life(
            mem.hover_anim,
            target_hover,
            dt,
            style.motion.hover_half_life,
        );
        mem.press_anim = approach_half_life(
            mem.press_anim,
            target_press,
            dt,
            style.motion.press_half_life,
        );
        mem.aux_anim =
            approach_half_life(mem.aux_anim, target_check, dt, style.motion.state_half_life);
        let hover_anim = mem.hover_anim;
        let press_anim = mem.press_anim;
        let check_anim = mem.aux_anim;

        let box_top = rect.min.y + (rect.height() - box_size) * 0.5;
        let box_rect = Rect::from_min_size(Pos2::new(rect.min.x, box_top), Vec2::splat(box_size));

        let state = BoxState {
            on: check_anim,
            hover: hover_anim,
            focused,
            mixed: self.mixed,
            disabled: !self.enabled,
        };
        paint_box(ui, box_rect, state);
        let label_color = if self.enabled {
            style.palette.text
        } else {
            style.palette.text_disabled
        };
        let _ = press_anim;

        let text_pos = Pos2::new(
            box_rect.max.x + gap,
            rect.min.y + (rect.height() - label_size.y) * 0.5,
        );
        let Ui { ctx, text, .. } = ui;
        text.add_text(
            &mut ctx.paint,
            &self.label,
            style.fonts.body,
            text_pos,
            label_color,
            None,
        );

        // What a click hits is what a script and a reader of the tree are told.
        let hit = target(rect);
        if let Some(node) = ui.record(id, crate::ui_tree::WidgetKind::Checkbox, &self.label, hit) {
            node.enabled = self.enabled;
            node.checked = Some(*self.value);
        }
        Response {
            id,
            rect,
            hovered,
            pressed,
            clicked,
            hover_anim,
            press_anim,
        }
    }
}

/// What a click hits: the box alone is too small to aim at.
fn target(rect: Rect) -> Rect {
    const LEAST: f32 = 22.0;
    let more = |length: f32| (LEAST - length).max(0.0) * 0.5;
    let more = Vec2::new(more(rect.width()), more(rect.height()));
    Rect::from_min_max(rect.min - more, rect.max + more)
}

/// What the box of a checkbox shows. `on` and `hover` run from 0 to 1.
#[derive(Clone, Copy, Default)]
pub(crate) struct BoxState {
    pub on: f32,
    pub hover: f32,
    pub focused: bool,
    pub mixed: bool,
    pub disabled: bool,
}

/// The edge of a box or a circle that is off. It is all there is to see of it, so it is lighter
/// than that of other controls.
pub(crate) fn off_outline(palette: &crate::style::Palette, hover: f32) -> Color {
    palette.text_disabled.lerp(palette.text_secondary, hover)
}

/// The box of a [`Checkbox`] in the middle of the left edge of `room`, for a tool that is a
/// checkbox and draws its own word after it, [`checkbox_lead`] further on.
pub fn paint_checkbox(ui: &mut Ui, room: Rect, on: bool, hovered: bool, enabled: bool) {
    let size = ui.style().sizes.checkbox;
    let at = Pos2::new(room.min.x, room.center().y - size * 0.5);
    let state = BoxState {
        on: f32::from(on),
        hover: f32::from(hovered),
        disabled: !enabled,
        ..Default::default()
    };
    paint_box(ui, Rect::from_min_size(at, Vec2::splat(size)), state);
}

/// From the left edge of the box of a checkbox to its word.
pub fn checkbox_lead(style: &crate::style::Style) -> f32 {
    style.sizes.checkbox + style.spacing.box_label_gap
}

pub(crate) fn paint_box(ui: &mut Ui, rect: Rect, state: BoxState) {
    let p = ui.style().palette;
    paint_box_tinted(ui, rect, state, p.accent_active, p.accent_text);
}

pub(crate) fn paint_box_tinted(
    ui: &mut Ui,
    rect: Rect,
    state: BoxState,
    active: Color,
    mark: Color,
) {
    let style = ui.style();
    let p = &style.palette;
    let size = rect.width();
    let on = state.on;
    let (fill, outline, mut mark_color) = if state.disabled {
        (p.header, p.stroke_strong, p.text_secondary)
    } else {
        // Neither on nor off: the accent says "on".
        let accent = if state.mixed { 0.0 } else { on };
        let outline = off_outline(p, state.hover).lerp(active, accent);
        let mark = if state.mixed { p.text_secondary } else { mark };
        (p.input.lerp(active, accent), outline, mark)
    };
    let rounding = style.rounding.small;
    let shape = RectShape::fill(rect, rounding, fill).with_stroke(style.metrics.border, outline);
    if state.focused {
        ui.painter().focus_ring(rect, rounding, &style);
    }
    let paint = &mut ui.ctx_mut().paint;
    paint.push(PaintCmd::Rrect(shape));

    if on > 0.01 {
        mark_color.a *= on;
        let center = rect.center();
        paint.push(if state.mixed {
            // Dash: half box width, 2px tall, centered.
            let dash = Rect::from_center_size(center, Vec2::new(size * 0.5 * on, 2.0));
            PaintCmd::Rrect(RectShape::fill(dash, rounding, mark_color))
        } else {
            // A tick that grows out of the middle.
            let at = |x: f32, y: f32| Pos2::new(center.x + x * size * on, center.y + y * size * on);
            PaintCmd::Path {
                points: vec![at(-0.28, 0.02), at(-0.08, 0.22), at(0.29, -0.2)],
                closed: false,
                width: size * 0.14,
                color: mark_color,
            }
        });
    }
}
