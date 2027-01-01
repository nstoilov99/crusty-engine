//! Text in which the letters that a search found stand out.

use std::ops::Range;

use crate::context::Ui;
use crate::math::{Color, Pos2, Rect, Vec2};
use crate::text::FontFamily;

/// A line of text in which the letters that a search is for are white over a thin line, and the
/// others weaker. Every list, tree and panel shows this way what its search found. A ground
/// behind them would look as if the text were selected. `mark` is what is typed, as it is; with nothing in it, or if
/// it is not in the text, it is a line as every other.
pub fn marked_text(ui: &mut Ui, at: Pos2, text: &str, mark: &str, font: f32, color: Color) {
    marked_text_family(ui, at, text, mark, font, color, FontFamily::Ui);
}

/// [`marked_text`] in another font: the name of the row that is selected is bold, whatever was
/// found in it.
pub fn marked_text_family(
    ui: &mut Ui,
    at: Pos2,
    text: &str,
    mark: &str,
    font: f32,
    color: Color,
    family: FontFamily,
) {
    let found = find_letters(text, mark);
    marked_parts(ui, at, text, found.as_slice(), font, color, family);
}

/// The same for a search that finds more than one part. `parts` are in order, and apart from
/// each other.
pub fn marked_parts(
    ui: &mut Ui,
    at: Pos2,
    text: &str,
    parts: &[Range<usize>],
    font: f32,
    color: Color,
    family: FontFamily,
) {
    let palette = ui.style().palette;
    let mut painter = ui.painter();
    let size = painter.measure_text_family(text, font, None, family);
    let mut x_of = |end: usize| {
        let size = painter.measure_text_family(&text[..end], font, None, family);
        size.x
    };
    let places: Vec<(f32, f32)> = parts
        .iter()
        .map(|part| (x_of(part.start), x_of(part.end)))
        .collect();
    let rest = match parts {
        [] => color,
        _ => color.lerp(palette.text_secondary, 0.6),
    };
    let mut begin = (0.0, 0);
    for (part, (from, to)) in parts.iter().zip(places) {
        let before = &text[begin.1..part.start];
        painter.text_family(
            at + Vec2::new(begin.0, 0.0),
            before,
            font,
            rest,
            None,
            family,
        );
        let ground = Rect::from_min_size(
            at + Vec2::new(from - 1.0, 0.0),
            Vec2::new(to - from + 2.0, size.y),
        );
        painter.rect_filled(ground, 2.0, palette.text_secondary.with_alpha(0.3));
        let marked = &text[part.clone()];
        let place = at + Vec2::new(from, 0.0);
        painter.text_family(place, marked, font, Color::WHITE, None, family);
        begin = (to, part.end);
    }
    let after = at + Vec2::new(begin.0, 0.0);
    painter.text_family(after, &text[begin.1..], font, rest, None, family);
}

/// Where `wanted` is in `text`, whatever its capitals.
pub(crate) fn find_letters(text: &str, wanted: &str) -> Option<Range<usize>> {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return None;
    }
    let is_here = |at: &usize| {
        let part = text.get(*at..*at + wanted.len());
        part.is_some_and(|part| part.eq_ignore_ascii_case(wanted))
    };
    let found = || text.char_indices().map(|(at, _)| at).filter(is_here);
    // `rate` in "Operate at this rate" is the last word.
    let begins = |at: &usize| !text[..*at].ends_with(char::is_alphanumeric);
    let at = found().find(begins).or_else(|| found().next())?;
    Some(at..at + wanted.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_marks_the_letters_it_is_for() {
        assert_eq!(find_letters("Load radius", "RA"), Some(5..7));
        assert_eq!(find_letters("Gr\u{f6}\u{df}e", "\u{df}e"), Some(4..7));
        assert_eq!(find_letters("Load radius", "vsync"), None);
        assert_eq!(find_letters("Load radius", " "), None);
    }
}
