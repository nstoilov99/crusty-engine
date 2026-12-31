use crate::context::Ui;
use crate::math::{Pos2, Vec2};
use crate::response::Response;

/// A row that visually indicates whether `*value == option`. Clicking
/// sets `*value = option` and (if used inside a popup like
/// [`ComboBox`](crate::widgets::ComboBox)) signals the popup to close
/// via `Memory::popup_close_requested`.
pub struct SelectableValue<'a, T: PartialEq + Copy> {
    value: &'a mut T,
    option: T,
    label: String,
    leading: f32,
}

impl<'a, T: PartialEq + Copy> SelectableValue<'a, T> {
    pub fn new(value: &'a mut T, option: T, label: impl Into<String>) -> Self {
        Self {
            value,
            option,
            label: label.into(),
            leading: 0.0,
        }
    }

    /// Reserve room for a preview drawn by the caller inside the row.
    pub fn leading(mut self, width: f32) -> Self {
        self.leading = width;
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
        let (focused, activated) = crate::widgets::focus_interact(ui, id, clicked);
        if activated {
            clicked = true;
        }
        if clicked {
            *self.value = self.option;
            // Ask any enclosing popup to close itself.
            ui.ctx_mut().memory.popup_close_requested = true;
        }
        let is_selected = *self.value == self.option;
        // The list opens on what is chosen now.
        let opens = &mut ui.ctx_mut().memory.list_opens;
        if let Some(takes_keys) = opens.take_if(|_| is_selected) {
            // With the rows beside it.
            ui.scroll_to(rect.expand(rect.height()));
            if takes_keys {
                ui.ctx_mut().memory.focused_widget = Some(id);
            }
        }
        if focused && ui.ctx().memory.focus_moved {
            ui.scroll_to(rect);
        }
        if focused {
            if ui.ctx().input.key_pressed(crate::input::Key::ArrowDown) {
                ui.ctx_mut().memory.focus_move_requested = Some(false);
            }
            if ui.ctx().input.key_pressed(crate::input::Key::ArrowUp) {
                ui.ctx_mut().memory.focus_move_requested = Some(true);
            }
        }

        let rounding = style.rounding.small;
        let shows_focus = focused && ui.shows_focus();
        let mut painter = ui.painter();
        if is_selected {
            painter.selected_row(rect, rounding, &style);
        } else if hovered {
            painter.hovered_row(rect, rounding, &style);
        }
        if shows_focus {
            painter.rect_stroke(
                rect,
                rounding,
                style.metrics.border,
                style.palette.focus_ring,
            );
        }

        let text_color = if is_selected {
            style.palette.selection_text
        } else {
            style.palette.text
        };
        let text_pos = Pos2::new(
            rect.min.x + 8.0 + self.leading,
            rect.min.y + (rect.height() - label_size.y) * 0.5,
        );
        let Ui { ctx, text, .. } = ui;
        text.add_text(
            &mut ctx.paint,
            &self.label,
            style.fonts.body,
            text_pos,
            text_color,
            None,
        );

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
