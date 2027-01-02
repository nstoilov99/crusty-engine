//! The value of a playhead: dark digits on a near white chip, the same over every timeline
//! and plot.

use crusty_gui::context::Ui;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::text::FontFamily;
use crusty_gui::widgets::{paint_chevron, ChevronDirection};

/// Room at the left and the right of the digits.
const SIDE: f32 = 6.0;
const ARROW_W: f32 = 14.0;

/// A moment as every playhead says it. Always as long, so that the chip stays still.
pub(super) fn moment(seconds: f32) -> String {
    format!("{seconds:.3} s")
}

/// ```ignore
/// let chip = ValueChip::new(moment(now));
/// let size = chip.size(ui);
/// chip.paint(ui, Rect::from_center_size(at, size));
/// ```
pub(super) struct ValueChip {
    text: String,
    /// To a playhead that is out of sight, and whether the pointer is on it: a button then.
    arrow: Option<(ChevronDirection, bool)>,
}

impl ValueChip {
    pub fn new(text: String) -> Self {
        Self { text, arrow: None }
    }

    /// The playhead is out of sight in this direction, and a click shows it.
    pub fn arrow(mut self, to: ChevronDirection, is_hovered: bool) -> Self {
        self.arrow = Some((to, is_hovered));
        self
    }

    fn digits(&self, ui: &mut Ui) -> Vec2 {
        let font = ui.style().fonts.small;
        ui.painter()
            .measure_text_family(&self.text, font, None, FontFamily::Mono)
    }

    pub fn size(&self, ui: &mut Ui) -> Vec2 {
        let arrow = self.arrow.map_or(0.0, |_| ARROW_W);
        self.digits(ui) + Vec2::new(2.0 * SIDE + arrow, 4.0)
    }

    pub fn paint(&self, ui: &mut Ui, rect: Rect) {
        let style = ui.style();
        let (fill, ink) = (style.palette.text, style.palette.input);
        let digits = self.digits(ui);
        let mut at = rect.center() - digits * 0.5;
        let fill = match self.arrow {
            Some((_, true)) => fill.lerp(ink, 0.15),
            _ => fill,
        };
        ui.painter().rect_filled(rect, style.rounding.small, fill);
        if let Some((to, _)) = self.arrow {
            let (x, shift) = match to {
                ChevronDirection::Left => (rect.min.x + 10.0, ARROW_W * 0.5),
                _ => (rect.max.x - 10.0, -ARROW_W * 0.5),
            };
            at.x += shift;
            let center = Pos2::new(x, rect.center().y);
            paint_chevron(&mut ui.ctx_mut().paint, center, 3.5, 1.5, to, ink);
        }
        let font = style.fonts.small;
        ui.painter()
            .text_family(at, &self.text, font, ink, None, FontFamily::Mono);
    }
}
