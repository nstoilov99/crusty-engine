use crate::context::Ui;
use crate::math::{Color, Pos2, Vec2};
use crate::paint::{PaintCmd, RectShape};
use crate::response::Response;

/// A row that visually indicates whether `*value == option`. Clicking
/// sets `*value = option` and (if used inside a popup like
/// [`ComboBox`](crate::widgets::ComboBox)) signals the popup to close
/// via `Memory::popup_close_requested`.
pub struct SelectableValue<'a, T: PartialEq + Copy> {
    value: &'a mut T,
    option: T,
    label: String,
    takes_focus: bool,
}

impl<'a, T: PartialEq + Copy> SelectableValue<'a, T> {
    pub fn new(value: &'a mut T, option: T, label: impl Into<String>) -> Self {
        Self {
            value,
            option,
            label: label.into(),
            takes_focus: true,
        }
    }

    /// Leave the keyboard to whatever has it, as [`Button::takes_focus`]
    /// does: a row of a menu that closes on the click would keep the host's
    /// shortcuts from working.
    ///
    /// [`Button::takes_focus`]: crate::widgets::Button::takes_focus
    pub fn takes_focus(mut self, takes_focus: bool) -> Self {
        self.takes_focus = takes_focus;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let style = ui.style();
        let id = ui.alloc_id(&self.label);

        let label_size = ui.text_mut().measure(&self.label, style.fonts.body, None);
        let height = (style.fonts.body + 10.0).max(label_size.y + 6.0);
        let rect = ui.allocate(Vec2::new(ui.available().width(), height));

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
        let (focused, activated) = if self.takes_focus {
            crate::widgets::focus_interact(ui, id, clicked)
        } else {
            (false, false)
        };
        if activated {
            clicked = true;
        }
        if clicked {
            *self.value = self.option;
            // Ask any enclosing popup to close itself.
            ui.ctx_mut().memory.popup_close_requested = true;
        }
        if focused {
            if ui.ctx().input.key_pressed(crate::input::Key::ArrowDown) {
                ui.ctx_mut().memory.focus_move_requested = Some(false);
            }
            if ui.ctx().input.key_pressed(crate::input::Key::ArrowUp) {
                ui.ctx_mut().memory.focus_move_requested = Some(true);
            }
        }

        let is_selected = *self.value == self.option;
        let fill = if is_selected {
            style.palette.selection_fill
        } else if hovered {
            style.palette.hover
        } else {
            Color::TRANSPARENT
        };

        if fill.a > 0.0 || focused {
            let mut shape = RectShape::fill(rect, style.rounding.small, fill);
            if focused {
                shape = shape.with_stroke(style.metrics.border, style.palette.focus_ring);
            }
            ui.ctx_mut().paint.push(PaintCmd::Rrect(shape));
        }

        let text_color = if is_selected {
            style.palette.selection_text
        } else {
            style.palette.text
        };
        let text_pos = Pos2::new(
            rect.min.x + 8.0,
            rect.min.y + (rect.height() - label_size.y) * 0.5,
        );
        // ✓ marks the current value (right-aligned) — the fill alone can
        // read as "hovered" in a long list.
        let check = is_selected.then(|| {
            let size = ui.text_mut().measure("\u{2713}", style.fonts.body, None);
            Pos2::new(
                rect.max.x - 8.0 - size.x,
                rect.min.y + (rect.height() - size.y) * 0.5,
            )
        });
        let Ui { ctx, text, .. } = ui;
        text.add_text(
            &mut ctx.paint,
            &self.label,
            style.fonts.body,
            text_pos,
            text_color,
            None,
        );
        if let Some(check_pos) = check {
            text.add_text(
                &mut ctx.paint,
                "\u{2713}",
                style.fonts.body,
                check_pos,
                text_color,
                None,
            );
        }

        if let Some(node) = ui.record(
            id,
            crate::ui_tree::WidgetKind::Selectable,
            &self.label,
            rect,
        ) {
            node.checked = Some(*self.value == self.option);
        }
        Response {
            id,
            rect,
            hovered,
            pressed,
            clicked,
            hover_anim: if hovered { 1.0 } else { 0.0 },
            press_anim: if pressed { 1.0 } else { 0.0 },
        }
    }
}
