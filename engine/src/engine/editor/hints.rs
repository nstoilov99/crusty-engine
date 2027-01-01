//! What the mouse and the keys do in the canvas under the pointer. A canvas leaves its
//! hints while it is drawn, and the status bar, which is drawn after it, says them. A window
//! without a status bar has a line of its own for them.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::HintStrip;

type Hints = Vec<(String, String)>;

/// Those of this frame.
#[derive(Default)]
struct Left {
    /// The panel that is drawn now gets the keys.
    has_keys: bool,
    /// Of a field that somebody types in.
    of_field: Option<Hints>,
    of_pointer: Option<Hints>,
    of_keys: Option<Hints>,
}

impl Left {
    fn owned(hints: &[(&str, &str)]) -> Hints {
        let own = |(key, does): &(&str, &str)| (key.to_string(), does.to_string());
        hints.iter().map(own).collect()
    }

    fn leave(&mut self, has_pointer: bool, hints: &[(&str, &str)]) {
        let place = match (has_pointer, self.has_keys) {
            (true, _) => &mut self.of_pointer,
            (false, true) => &mut self.of_keys,
            (false, false) => return,
        };
        *place = Some(Self::owned(hints));
    }

    /// While the user types in a field no canvas has the keys.
    fn said(self, is_typing: bool) -> Option<Hints> {
        let of_canvas = self.of_pointer.or(self.of_keys.filter(|_| !is_typing));
        self.of_field.or(of_canvas)
    }
}

fn left<'a>(ui: &'a mut Ui<'_>) -> &'a mut Left {
    let memory = &mut ui.ctx_mut().memory;
    memory.data_get_or_insert_with(Id::new("hints of canvases"), Left::default)
}

/// Before a panel is drawn: whether the keys go to it. Its hints are said while the pointer
/// is over no canvas.
pub fn begin_panel(ui: &mut Ui, has_keys: bool) {
    left(ui).has_keys = has_keys;
}

/// Whether the panel that is drawn now gets the keys.
pub(super) fn panel_has_keys(ui: &mut Ui) -> bool {
    left(ui).has_keys
}

/// Called by a canvas that covers `canvas`, in each frame. Pairs as in [`HintStrip`], the most
/// useful first: four or five. Of two canvases over each other the last one counts.
pub fn leave_hints(ui: &mut Ui, canvas: Rect, hints: &[(&str, &str)]) {
    let has_pointer = ui.contains_pointer(canvas);
    left(ui).leave(has_pointer, hints);
}

/// Called by a field while somebody types in it: its keys go before those of all canvases.
pub fn leave_field_hints(ui: &mut Ui, hints: &[(&str, &str)]) {
    left(ui).of_field = Some(Left::owned(hints));
}

/// Says what was left, from the left of `rect`; the last ones go when it is too narrow.
/// Behind a dialog there is nothing to say: the mouse and the keys are its own. Returns
/// whether it said something.
pub(super) fn show_hints(ui: &mut Ui, rect: Rect) -> bool {
    let left = std::mem::take(left(ui));
    if ui.ctx().modal_window_open() {
        return false;
    }
    let hints = left.said(ui.ctx().text_focused()).unwrap_or_default();
    let hints: Vec<_> = hints
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    if hints.is_empty() || rect.width() <= 0.0 {
        return false;
    }
    let strip = HintStrip::new(&hints);
    let width = strip.width(ui).min(rect.width());
    let words: Vec<_> = hints
        .iter()
        .map(|(key, does)| format!("{key} {does}"))
        .collect();
    // Not `alloc_id`: what is drawn later, such as the search of the palette, would get another
    // id whenever the hints come or go, and lose the keys.
    let id = Id::new("hints in view");
    ui.name_next("hints");
    let place = Rect::from_min_max(rect.min, Pos2::new(rect.min.x + width, rect.max.y));
    ui.record(id, WidgetKind::Label, words.join(", ").trim(), place);
    strip.show_in(ui, rect);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is said with the pointer over one of two canvases beside each other, or over
    /// neither. The second has the keys.
    fn said(over: Option<&str>, is_typing: bool) -> Option<String> {
        let mut left = Left::default();
        for (canvas, has_keys) in [("graph", false), ("scene", true)] {
            left.has_keys = has_keys;
            left.leave(over == Some(canvas), &[("F", canvas)]);
        }
        left.said(is_typing).map(|hints| hints[0].1.clone())
    }

    #[test]
    fn the_canvas_under_the_pointer_goes_before_the_one_with_the_keys() {
        assert_eq!(said(Some("graph"), true).as_deref(), Some("graph"));
        assert_eq!(said(Some("scene"), false).as_deref(), Some("scene"));
        assert_eq!(said(None, false).as_deref(), Some("scene"));
        assert_eq!(said(None, true), None);
    }

    #[test]
    fn the_field_that_somebody_types_in_goes_first() {
        let mut left = Left::default();
        left.leave(true, &[("F", "Frame")]);
        left.of_field = Some(Left::owned(&[("Enter", "Rename")]));
        let said = left.said(true).expect("hints");
        assert_eq!(said, Left::owned(&[("Enter", "Rename")]));
    }

    #[test]
    fn without_a_canvas_nothing_is_said() {
        assert_eq!(Left::default().said(false), None);
    }
}
