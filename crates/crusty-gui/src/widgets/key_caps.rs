//! Keys as caps, alone or with what they do.

use crate::context::Ui;
use crate::math::{Pos2, Rect, Vec2};
use crate::text::FontFamily;

/// A shortcut as the caps of its keys: `Ctrl` `Shift` `P`.
pub struct KeyCaps<'a> {
    keys: &'a str,
    dim: bool,
}

const CAP_H: f32 = 18.0;
const CAP_PAD: f32 = 5.0;
const CAP_GAP: f32 = 3.0;

impl<'a> KeyCaps<'a> {
    /// `keys` with a `+` between them, as `Ctrl+Shift+P`.
    pub fn new(keys: &'a str) -> Self {
        Self { keys, dim: false }
    }

    /// For a second shortcut, or of what cannot be done now.
    pub fn dim(mut self, dim: bool) -> Self {
        self.dim = dim;
        self
    }

    fn caps(&self) -> Vec<&'a str> {
        // `Ctrl++` ends in the key itself.
        match self.keys.strip_suffix("++") {
            Some(rest) => rest.split('+').chain(["+"]).collect(),
            None if self.keys == "+" => vec!["+"],
            None => self.keys.split('+').filter(|key| !key.is_empty()).collect(),
        }
    }

    fn cap_width(ui: &mut Ui, key: &str) -> f32 {
        let font = ui.style().fonts.small;
        let text = ui
            .painter()
            .measure_text_family(key, font, None, FontFamily::Mono);
        (text.x + CAP_PAD * 2.0).max(CAP_H).ceil()
    }

    pub fn width(&self, ui: &mut Ui) -> f32 {
        let caps = self.caps();
        let gaps = caps.len().saturating_sub(1) as f32 * CAP_GAP;
        caps.iter().map(|key| Self::cap_width(ui, key)).sum::<f32>() + gaps
    }

    /// Takes their room in the layout.
    pub fn show(self, ui: &mut Ui) -> Rect {
        let width = self.width(ui);
        let rect = ui.allocate(Vec2::new(width, CAP_H));
        self.paint(ui, Pos2::new(rect.min.x, rect.center().y));
        rect
    }

    /// From `left` on, with their middle at its height.
    pub fn paint(self, ui: &mut Ui, left: Pos2) {
        let style = ui.style();
        let palette = style.palette;
        let font = style.fonts.small;
        let mut x = left.x;
        for key in self.caps() {
            let width = Self::cap_width(ui, key);
            let at = Pos2::new(x, (left.y - CAP_H * 0.5).round());
            let rect = Rect::from_min_size(at, Vec2::new(width, CAP_H));
            ui.painter()
                .rect_filled(rect, style.rounding.widget, palette.hover);
            let border = style.metrics.border;
            ui.painter()
                .rect_stroke(rect, style.rounding.widget, border, palette.stroke_strong);
            let mono = FontFamily::Mono;
            let size = ui.painter().measure_text_family(key, font, None, mono);
            let color = match self.dim {
                true => palette.text_secondary,
                false => palette.text,
            };
            let at = rect.center() - size * 0.5;
            ui.painter().text_family(at, key, font, color, None, mono);
            x += width + CAP_GAP;
        }
    }
}

/// What the mouse and the keys do in a view, in one line: the key as a cap,
/// and what it does.
///
/// ```ignore
/// HintStrip::new(&[("Drag", "Orbit"), ("F", "Frame")]).show_in(ui, strip);
/// ```
pub struct HintStrip<'a> {
    hints: &'a [(&'a str, &'a str)],
}

impl<'a> HintStrip<'a> {
    pub const HEIGHT: f32 = 26.0;

    /// Pairs of keys, as in [`KeyCaps`], and what they do. The most useful first: in a
    /// narrow view the last ones are left out. Without a key (`""`) there are only the words.
    pub fn new(hints: &'a [(&'a str, &'a str)]) -> Self {
        Self { hints }
    }

    /// How wide it is with all its hints.
    pub fn width(&self, ui: &mut Ui) -> f32 {
        let widths = self.hints.iter().map(|hint| Self::one(ui, hint));
        widths.sum::<f32>() + HINT_GAP * self.hints.len().saturating_sub(1) as f32
    }

    fn one(ui: &mut Ui, (keys, what): &(&str, &str)) -> f32 {
        let font = ui.style().fonts.body;
        Self::caps_width(ui, keys) + ui.painter().measure_text(what, font, None).x
    }

    /// With the gap to the words.
    fn caps_width(ui: &mut Ui, keys: &str) -> f32 {
        match keys {
            "" => 0.0,
            keys => KeyCaps::new(keys).width(ui) + 6.0,
        }
    }

    /// From the left of `rect`, in the middle of its height.
    pub fn show_in(self, ui: &mut Ui, rect: Rect) {
        let style = ui.style();
        let font = style.fonts.body;
        let y = rect.center().y;
        let mut x = rect.min.x;
        for hint in self.hints {
            let width = Self::one(ui, hint);
            if x + width > rect.max.x {
                break;
            }
            let caps_w = Self::caps_width(ui, hint.0);
            KeyCaps::new(hint.0).dim(true).paint(ui, Pos2::new(x, y));
            let line = ui.painter().measure_text(hint.1, font, None).y;
            let at = Pos2::new(x + caps_w, y - line * 0.5);
            let color = style.palette.text_secondary;
            ui.painter().text(at, hint.1, font, color, None);
            x += width + HINT_GAP;
        }
    }
}

/// Four times what is between a key and its words: one can see which belong together.
const HINT_GAP: f32 = 24.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plus_is_a_key_too() {
        let caps = |keys| KeyCaps::new(keys).caps();
        assert_eq!(caps("Ctrl+Shift+P"), ["Ctrl", "Shift", "P"]);
        assert_eq!(caps("Ctrl++"), ["Ctrl", "+"]);
        assert_eq!(caps("+"), ["+"]);
        assert_eq!(caps("F5"), ["F5"]);
    }
}
