//! A value that can only be read.

use super::show_tooltip_for;
use crate::context::Ui;
use crate::math::{Color, Pos2, Rect, Vec2};
use crate::paint::TextureId;
use crate::text::{Elide, FontFamily};
use crate::ui_tree::WidgetKind;

/// A value that cannot be changed here: quieter than a field, with no edge, and the text as
/// easy to read. Say why with a [`Note`](super::Note) below it, or a tooltip.
///
/// ```ignore
/// ReadSlot::new("0.35").unit("m").show(ui);
/// ```
pub struct ReadSlot<'a> {
    text: &'a str,
    unit: &'a str,
    icon: Option<TextureId>,
    why: &'a str,
    color: Option<Color>,
    cut: Elide,
    is_number: bool,
    width: Option<f32>,
    over: Option<Color>,
    before: f32,
    as_field: bool,
}

/// From the edge of a slot to its text, as in a field.
const SLOT_PAD: f32 = 6.0;
/// How much lighter a slot is than the row that it lies [`over`](ReadSlot::over).
const READ_OVER: f32 = 0.03;

impl<'a> ReadSlot<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            unit: "",
            icon: None,
            why: "",
            color: None,
            cut: Elide::Middle,
            is_number: false,
            width: None,
            over: None,
            before: 0.0,
            as_field: false,
        }
    }

    /// With the ground and the edge of a field: for the twin of a field in which somebody
    /// types elsewhere. It follows that one, and looks no different while it does.
    pub fn as_field(mut self) -> Self {
        self.as_field = true;
        self
    }

    /// Left free in front of the text, for a picture that the caller draws.
    pub fn room_before(mut self, width: f32) -> Self {
        self.before = width;
        self
    }

    /// The ground that it lies on, where that is not a panel's: the row of a list that is
    /// selected. It is lighter than that too, and so looks the same on every row.
    pub fn over(mut self, ground: Color) -> Self {
        self.over = Some(ground);
        self
    }

    /// Digits of one width, with the unit at the right end, as in a
    /// [`DragValue`](super::DragValue).
    pub fn number(text: &'a str, unit: &'a str) -> Self {
        Self {
            unit,
            cut: Elide::End,
            is_number: true,
            ..Self::new(text)
        }
    }

    /// Small and gray at the right end, in the place of a unit: where the value is from.
    pub fn trailing(mut self, text: &'a str) -> Self {
        self.unit = text;
        self
    }

    pub fn icon(mut self, icon: Option<TextureId>) -> Self {
        self.icon = icon;
        self
    }

    /// For what is no value, or a wrong one.
    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// Shown under the pointer: why it cannot be changed, and where it can.
    pub fn why(mut self, why: &'a str) -> Self {
        self.why = why;
        self
    }

    /// Where a text that is too long is cut, if not in the middle.
    pub fn cut(mut self, cut: Elide) -> Self {
        self.cut = cut;
        self
    }

    /// Instead of all that is left.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Takes its room in the layout.
    pub fn show(self, ui: &mut Ui) -> Rect {
        let width = self.width.unwrap_or_else(|| ui.available_size().x);
        let height = ui.style().metrics.control_height;
        let rect = ui.allocate(Vec2::new(width, height));
        self.show_in(ui, rect);
        rect
    }

    /// In a room that the caller has.
    pub fn show_in(self, ui: &mut Ui, rect: Rect) {
        let style = ui.style();
        let palette = style.palette;
        let ground = match (self.as_field, self.over) {
            (true, _) => palette.input,
            (false, Some(ground)) => ground.lerp(Color::WHITE, READ_OVER),
            (false, None) => style.read_ground(),
        };
        let round = style.rounding.widget;
        ui.painter().rect_filled(rect, round, ground);
        if self.as_field {
            ui.painter()
                .rect_stroke(rect, round, style.metrics.border, palette.stroke);
        }
        let mut left = rect.min.x + SLOT_PAD + self.before;
        let mut right = rect.max.x - SLOT_PAD;
        if let Some(icon) = self.icon {
            const ICON: f32 = 16.0;
            let center = Pos2::new(left + ICON * 0.5, rect.center().y);
            let place = ui.ctx().snap_square(center, ICON);
            ui.painter().image(place, icon, Color::WHITE);
            left += ICON + 4.0;
        }
        let mono = FontFamily::Mono;
        if !self.unit.is_empty() {
            let font = style.fonts.small;
            let size = ui
                .painter()
                .measure_text_family(self.unit, font, None, mono);
            let at = Pos2::new(right - size.x, rect.center().y - size.y * 0.5);
            let color = palette.text_secondary;
            ui.painter()
                .text_family(at, self.unit, font, color, None, mono);
            right = at.x - 4.0;
        }
        let (font, family) = match self.is_number {
            true => (style.fonts.mono, mono),
            false => (style.fonts.body, FontFamily::Ui),
        };
        let room = (right - left).max(0.0);
        let mut painter = ui.painter();
        let shown = painter.elide_family(self.text, font, room, self.cut, family);
        let line = painter.measure_text_family(&shown, font, None, family).y;
        let at = Pos2::new(left, rect.center().y - line * 0.5);
        let color = self.color.unwrap_or(palette.text);
        painter.text_family(at, &shown, font, color, None, family);

        let id = ui.alloc_id("read slot");
        ui.record_named(id, WidgetKind::Label, self.text, rect);
        let tip = match (shown == self.text, self.why.is_empty()) {
            (true, _) => self.why.to_string(),
            (false, true) => self.text.to_string(),
            (false, false) => format!("{}\n{}", self.text, self.why),
        };
        if !tip.is_empty() && ui.contains_pointer(rect) {
            show_tooltip_for(ui, rect, &tip);
        }
    }
}
