use crate::animation::approach_half_life;
use crate::context::Ui;
use crate::math::{Pos2, Rect, Rounding, Vec2};
use crate::paint::{PaintCmd, RectShape};
use crate::response::Response;

pub struct Radio<'a, T: PartialEq + Copy> {
    selection: &'a mut T,
    option: T,
    label: String,
}

impl<'a, T: PartialEq + Copy> Radio<'a, T> {
    pub fn new(selection: &'a mut T, option: T, label: impl Into<String>) -> Self {
        Self {
            selection,
            option,
            label: label.into(),
        }
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let style = ui.style();
        let id = ui.alloc_id(&self.label);
        let box_size = style.sizes.radio;
        let gap = style.spacing.box_label_gap;
        let label_size = ui.text_mut().measure(&self.label, style.fonts.body, None);
        let total = Vec2::new(box_size + gap + label_size.x, box_size.max(label_size.y));
        let rect = ui.allocate(total);

        let is_selected = *self.selection == self.option;
        let hovered = ui.contains_pointer(rect);
        let pointer_pressed = ui.ctx().input.pointer_pressed;
        let pointer_released = ui.ctx().input.pointer_released;
        let pointer_down = ui.ctx().input.pointer_down;
        let active_id = ui.ctx().memory.active_widget;
        if pointer_pressed && hovered {
            ui.ctx_mut().memory.active_widget = Some(id);
        }
        let is_active = active_id == Some(id) || (pointer_pressed && hovered);
        let pressed = is_active && pointer_down;
        let mut clicked = false;
        if pointer_released && is_active && hovered {
            clicked = true;
        }
        let (focused, activated) = crate::widgets::focus_interact(ui, id, clicked);
        if activated {
            clicked = true;
        }
        if clicked {
            *self.selection = self.option;
        }

        let dt = ui.ctx().dt();
        let target_hover = if hovered { 1.0 } else { 0.0 };
        let target_press = if pressed { 1.0 } else { 0.0 };
        let target_check = if is_selected || clicked { 1.0 } else { 0.0 };
        let mem = ui.ctx_mut().memory.get_or_default(id);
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

        let outer_top = rect.min.y + (rect.height() - box_size) * 0.5;
        let outer_rect =
            Rect::from_min_size(Pos2::new(rect.min.x, outer_top), Vec2::splat(box_size));

        paint_circle(ui, outer_rect, check_anim, hover_anim, focused);
        let _ = press_anim;

        let text_pos = Pos2::new(
            outer_rect.max.x + gap,
            rect.min.y + (rect.height() - label_size.y) * 0.5,
        );
        let Ui { ctx, text, .. } = ui;
        text.add_text(
            &mut ctx.paint,
            &self.label,
            style.fonts.body,
            text_pos,
            style.palette.text,
            None,
        );

        if let Some(node) = ui.record(id, crate::ui_tree::WidgetKind::Radio, &self.label, rect) {
            node.checked = Some(*self.selection == self.option);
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

/// The circle of a radio button. `on` and `hover` run from 0 to 1.
pub(crate) fn paint_circle(ui: &mut Ui, rect: Rect, on: f32, hover: f32, focused: bool) {
    let style = ui.style();
    let p = &style.palette;
    let size = rect.width();
    let outline = if focused {
        p.focus_ring
    } else {
        let off_outline = p.stroke_strong.lerp(p.text_disabled, hover);
        off_outline.lerp(p.accent_active, on)
    };
    let outer = RectShape::fill(rect, Rounding::same(size * 0.5), p.input)
        .with_stroke(style.metrics.border, outline);
    let paint = &mut ui.ctx_mut().paint;
    paint.push(PaintCmd::Rrect(outer));

    if on > 0.01 {
        let inset = size * 0.5 * (1.0 - on);
        let inner = Rect::from_min_size(
            Pos2::new(rect.min.x + inset, rect.min.y + inset),
            Vec2::splat(size - inset * 2.0),
        )
        .shrink(size * 0.22);
        let color = p.accent_active.with_alpha(p.accent_active.a * on);
        let dot = RectShape::fill(inner, Rounding::same(inner.width() * 0.5), color);
        paint.push(PaintCmd::Rrect(dot));
    }
}
