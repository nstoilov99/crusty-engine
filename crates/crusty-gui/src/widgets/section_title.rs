//! The title of a group of rows.

use crate::context::Ui;
use crate::math::{Pos2, Rect, Vec2};
use crate::text::{Elide, FontFamily};

/// The title of a group of rows in a section: small capitals, and a line behind them. It is
/// the only heading there is below the bar of a section, so that nothing has to be bold.
pub struct SectionTitle<'a> {
    text: &'a str,
    is_first: bool,
    max_width: f32,
    note: Option<&'a str>,
}

impl<'a> SectionTitle<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            is_first: false,
            max_width: f32::INFINITY,
            note: None,
        }
    }

    /// Nothing is above it that it has to keep away from.
    pub fn first(mut self) -> Self {
        self.is_first = true;
        self
    }

    /// Stop the rule near the fields when the form is wider than its contents.
    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = width;
        self
    }

    /// Behind the title, as it is written: how many there are, or what they are for.
    pub fn note(mut self, note: &'a str) -> Self {
        self.note = Some(note);
        self
    }

    pub fn show(self, ui: &mut Ui) -> Rect {
        const HEIGHT: f32 = 18.0;
        const GAP: f32 = 6.0;
        let style = ui.style();
        let (font, color) = (style.fonts.small, style.palette.text_secondary);
        let above = if self.is_first { 0.0 } else { GAP };
        let width = ui.available_size().x.min(self.max_width);
        let rect = ui.allocate(Vec2::new(width, above + HEIGHT));
        let middle = rect.max.y - HEIGHT * 0.5;
        let mut left = rect.min.x;
        let mut write = |text: &str, family: FontFamily| {
            let room = (rect.max.x - left).max(0.0);
            let mut painter = ui.painter();
            let text = painter.elide_family(text, font, room, Elide::End, family);
            let size = painter.measure_text_family(&text, font, None, family);
            let at = Pos2::new(left, middle - size.y * 0.5);
            painter.text_family(at, &text, font, color, None, family);
            left += size.x + GAP;
        };
        write(&self.text.to_uppercase(), FontFamily::Mono);
        if let Some(note) = self.note {
            write(note, FontFamily::Ui);
        }
        let end = Pos2::new(rect.max.x, middle);
        if left < end.x {
            let (from, color) = (Pos2::new(left, middle), style.palette.stroke);
            ui.painter()
                .line_segment(from, end, style.metrics.border, color);
        }
        rect
    }
}
