//! The buttons at the end of a dialog.

use super::Button;
use super::form::NO_ROOM;
use crate::context::{Direction, Ui};
use crate::id::Id;
use crate::math::{Pos2, Rect, Vec2};
use crate::text::Elide;
use crate::ui_tree::WidgetKind;

/// The buttons at the end of a dialog, at the right: Cancel, and last the one that does
/// what the title says. One that is neither, such as Discard, can be at the left.
#[derive(Default)]
pub struct ButtonBar {
    left: Vec<Button>,
    note: String,
    right: Vec<Button>,
}

impl ButtonBar {
    pub fn new() -> Self {
        Self::default()
    }

    /// Away from the others.
    pub fn left(mut self, button: Button) -> Self {
        self.left.push(button);
        self
    }

    /// Gray words right before the buttons at the right: what comes of the first of them.
    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    /// From left to right.
    pub fn right(mut self, button: Button) -> Self {
        self.right.push(button);
        self
    }

    /// Returns which one was clicked: those at the left come first.
    pub fn show(self, ui: &mut Ui) -> Option<usize> {
        const LEAST: f32 = 84.0;
        const GAP: f32 = 8.0;
        let height = ui.style().metrics.control_height + 2.0;
        let row = ui.allocate(Vec2::new(ui.available_size().x, height));
        let id: Id = ui.alloc_id("button bar");
        let size_of = |ui: &mut Ui, button: &Button| {
            Vec2::new(button.desired_size(ui).x.max(LEAST).ceil(), height)
        };
        let rights: Vec<Vec2> = self
            .right
            .iter()
            .map(|button| size_of(ui, button))
            .collect();
        let lefts: Vec<Vec2> = self.left.iter().map(|button| size_of(ui, button)).collect();
        let wide = rights.iter().map(|size| size.x).sum::<f32>();
        let wide = wide + GAP * rights.len().saturating_sub(1) as f32;
        let count = self.left.len();
        if !self.note.is_empty() {
            let style = ui.style();
            let (font, color) = (style.fonts.body, style.palette.text_secondary);
            let from = lefts.iter().map(|size| size.x + GAP).sum::<f32>();
            let room = row.width() - wide - GAP - from;
            let shown = ui.painter().elide(&self.note, font, room, Elide::End);
            let size = ui.painter().measure_text(&shown, font, None);
            let at = Pos2::new(
                row.max.x - wide - GAP - size.x,
                row.center().y - size.y * 0.5,
            );
            ui.painter().text(at, &shown, font, color, None);
            ui.name_next("note");
            let area = Rect::from_min_size(at, size);
            ui.record(id.with("note"), WidgetKind::Label, &self.note, area);
        }
        let mut clicked = None;
        ui.run_at(row, Direction::LeftToRight, id, NO_ROOM, |ui| {
            let mut x = row.min.x;
            let buttons = self.left.into_iter().chain(self.right);
            for (at, (button, size)) in buttons.zip(lefts.into_iter().chain(rights)).enumerate() {
                if at == count {
                    x = row.max.x - wide;
                }
                let rect = Rect::from_min_size(Pos2::new(x, row.min.y), size);
                if button.at(rect).show(ui).clicked {
                    clicked = Some(at);
                }
                x += size.x + GAP;
            }
        });
        clicked
    }
}
