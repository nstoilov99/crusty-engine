//! Values that break something, and so cannot be saved. The field has the edge of a warning
//! and says why, its page in the list has the icon, and the footer has a link to it. What
//! only looks unusual is a warning ([`Rows::problem`](super::settings_rows::Rows::problem)):
//! that one can be saved.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::show_tooltip_for;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FieldError {
    /// The page that it is on. A dialog has only one.
    pub page: usize,
    /// Which of the things on a page with many of them, or empty: `Jump`.
    pub thing: String,
    /// The label of its row.
    pub field: &'static str,
    /// Why it cannot be saved, for the line under the field.
    pub why: String,
}

impl FieldError {
    /// `None` if nothing is wrong.
    pub fn when(is_wrong: bool, page: usize, field: &'static str, why: &str) -> Option<Self> {
        is_wrong.then(|| Self {
            page,
            thing: String::new(),
            field,
            why: why.into(),
        })
    }

    /// `Fix World ▸ Unload radius`. `pages` are the names of the pages; a dialog has none.
    pub fn link(&self, pages: &[&str]) -> String {
        let page = pages.get(self.page).copied().unwrap_or_default();
        let path = [page, &self.thing, self.field];
        let path: Vec<&str> = path.into_iter().filter(|it| !it.is_empty()).collect();
        format!("Fix {}", path.join(" \u{25b8} "))
    }
}

const ICON: f32 = 16.0;

/// The link to the first of `errors`, from the left of `room` and in the middle of its height.
/// Returns the one to go to if it was clicked.
pub(crate) fn error_link<'a>(
    ui: &mut Ui,
    room: Rect,
    errors: &'a [FieldError],
    pages: &[&str],
) -> Option<&'a FieldError> {
    let first = errors.first()?;
    let style = ui.style();
    let palette = style.palette;
    let mut left = room.min.x;
    if let Some(icon) = ui.ctx().icons.warning {
        let center = Pos2::new(left + ICON * 0.5, room.center().y);
        let place = ui.ctx().snap_square(center, ICON);
        ui.painter().image(place, icon, Color::WHITE);
        left += ICON + 6.0;
    }
    let font = style.fonts.body;
    let text = match errors.len() {
        1 => first.link(pages),
        count => format!("{} and {} more", first.link(pages), count - 1),
    };
    let most = (room.max.x - left).max(0.0);
    let shown = ui.painter().elide(&text, font, most, Elide::End);
    let size = ui.painter().measure_text(&shown, font, None);
    let at = Pos2::new(left, room.center().y - size.y * 0.5);
    // As high as a button.
    let height = style.metrics.control_height;
    let place = Pos2::new(room.min.x, room.center().y - height * 0.5);
    let place = Rect::from_min_size(place, Vec2::new(at.x + size.x - room.min.x, height));

    let id = Id::new("link to an error");
    ui.name_next("fix");
    let (link, focused) = ui.interact_focusable(id, place);
    ui.record(id, WidgetKind::Button, &text, place);
    ui.painter().text(at, &shown, font, palette.text, None);
    // The line says that it leads somewhere.
    let line = Pos2::new(at.x, at.y + size.y);
    let line = Rect::from_min_size(line, Vec2::new(size.x, style.metrics.border));
    let color = match link.hovered {
        true => palette.text,
        false => palette.text_secondary,
    };
    ui.painter().rect_filled(line, 0.0, color);
    if focused {
        ui.painter()
            .focus_ring(place, style.rounding.widget, &style);
    }
    if link.hovered {
        let whole = if shown == text { "" } else { &text };
        show_tooltip_for(ui, place, format!("{whole}\n{}", first.why).trim_start());
    }
    link.clicked.then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_names_the_page_and_the_field() {
        let error = FieldError::when(true, 1, "Unload radius", "Too small");
        let error = error.expect("it is wrong");
        let link = "Fix World \u{25b8} Unload radius";
        assert_eq!(error.link(&["Project", "World"]), link);
        assert_eq!(error.link(&[]), "Fix Unload radius", "in a dialog");
        assert_eq!(FieldError::when(false, 1, "Unload radius", ""), None);
    }
}
