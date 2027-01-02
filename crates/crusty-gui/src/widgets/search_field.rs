//! The field that searches a panel.

use super::{TextEdit, TextEditOutput, paint_cross, show_tooltip_for};
use crate::context::Ui;
use crate::math::{Pos2, Rect};
use crate::ui_tree::WidgetKind;

/// The field to search a panel: the glass inside it, and a cross that clears it.
/// Escape clears it, too.
pub struct SearchField<'a> {
    text: &'a mut String,
    name: &'a str,
    hint: &'a str,
    width: Option<f32>,
    focus: bool,
    keeps_focus: bool,
}

const CLEAR_W: f32 = 22.0;

impl<'a> SearchField<'a> {
    /// `hint` says what it finds: `Search entities`.
    pub fn new(text: &'a mut String, hint: &'a str) -> Self {
        Self {
            text,
            name: "search",
            hint,
            width: None,
            focus: false,
            keeps_focus: false,
        }
    }

    /// Enter leaves the keyboard in it: with nothing to take, typing goes on.
    pub fn keeps_focus(mut self) -> Self {
        self.keeps_focus = true;
        self
    }

    /// What a script calls it, if not `search`.
    pub fn name(mut self, name: &'a str) -> Self {
        self.name = name;
        self
    }

    /// Instead of all that is left.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Give it the keyboard, in the frame in which its panel opens.
    pub fn request_focus(mut self, focus: bool) -> Self {
        self.focus = focus;
        self
    }

    pub fn show(self, ui: &mut Ui) -> TextEditOutput {
        let width = self.width.unwrap_or_else(|| ui.available_size().x);
        let has_text = !self.text.is_empty();
        ui.name_next(self.name);
        let icon = ui.ctx().icons.search;
        let field = TextEdit::new(self.text)
            .icon(icon)
            .width(width)
            .inert_end(if has_text { CLEAR_W } else { 0.0 })
            .hint(self.hint)
            .request_focus(self.focus)
            .keep_focus_on_submit(self.keeps_focus)
            .show_full(ui);
        let mut clears = field.cancelled;
        if has_text {
            let all = field.response.rect;
            let rect = Rect::from_min_max(Pos2::new(all.max.x - CLEAR_W, all.min.y), all.max);
            let id = field.response.id.with("clear");
            ui.name_next(&format!("clear {}", self.name));
            let clear = ui.interact(id, rect);
            ui.record(id, WidgetKind::Button, "Clear", rect);
            let palette = ui.style().palette;
            let color = match clear.hovered {
                true => palette.text,
                false => palette.text_secondary,
            };
            paint_cross(ui.painter().paint_mut(), rect.center(), 3.5, color);
            if clear.hovered {
                show_tooltip_for(ui, rect, "Clear");
            }
            clears |= clear.clicked;
        }
        if clears {
            self.text.clear();
        }
        field
    }
}
