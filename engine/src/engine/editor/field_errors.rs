//! Values that cannot be saved. They have the error icon, and a red edge at the field. What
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

/// Between two links.
const BETWEEN: f32 = 16.0;

/// What the links say: each of two errors has its own, and more than that are a number
/// behind the first. Two that do not fit in `room` are one link, too.
fn link_texts(links: Vec<String>, both_fit: bool) -> Vec<String> {
    match links.as_slice() {
        [] | [_] => links,
        [_, _] if both_fit => links,
        [first, rest @ ..] => vec![format!("{first} and {} more", rest.len())],
    }
}

/// The sign of what stops a save, from `left` on. Returns the room that it takes with the gap
/// behind it.
pub(crate) fn error_icon(ui: &mut Ui, left: f32, middle: f32) -> f32 {
    const ICON: f32 = 14.0;
    let Some(icon) = ui.ctx().icons.error else {
        return 0.0;
    };
    let center = Pos2::new(left + ICON * 0.5, middle);
    let place = ui.ctx().snap_square(center, ICON);
    ui.painter().image(place, icon, Color::WHITE);
    ICON + 6.0
}

/// The links to `errors`, from the left of `room` and in the middle of its height. Returns
/// the one to go to if its link was clicked.
pub(crate) fn error_link<'a>(
    ui: &mut Ui,
    room: Rect,
    errors: &'a [FieldError],
    pages: &[&str],
) -> Option<&'a FieldError> {
    let style = ui.style();
    let palette = style.palette;
    let mut left = room.min.x + error_icon(ui, room.min.x, room.center().y);
    let font = style.fonts.body;
    let most = (room.max.x - left).max(0.0);
    let links: Vec<String> = errors.iter().map(|error| error.link(pages)).collect();
    let mut painter = ui.painter();
    let widths = links.iter().take(2);
    let widths: f32 = widths
        .map(|text| painter.measure_text(text, font, None).x)
        .sum();
    let texts = link_texts(links, widths + BETWEEN <= most);
    let mut clicked = None;
    for (nth, (error, text)) in errors.iter().zip(&texts).enumerate() {
        let most = (room.max.x - left).max(0.0);
        let shown = ui.painter().elide(text, font, most, Elide::End);
        let size = ui.painter().measure_text(&shown, font, None);
        let at = Pos2::new(left, room.center().y - size.y * 0.5);
        // As high as a button.
        let height = style.metrics.control_height;
        let place = Pos2::new(left, room.center().y - height * 0.5);
        let place = Rect::from_min_size(place, Vec2::new(size.x, height));

        let id = Id::new("link to an error").with((nth, error.field));
        // The first is `fix`, as when it is the only one.
        ui.name_next(if nth == 0 { "fix" } else { "fix 2" });
        let (link, focused) = ui.interact_focusable(id, place);
        ui.record(id, WidgetKind::Button, text, place);
        ui.painter().text(at, &shown, font, palette.text, None);
        // The line says that it leads somewhere.
        let line = Pos2::new(at.x, at.y + size.y);
        let line = Rect::from_min_size(line, Vec2::new(size.x, style.metrics.border));
        let color = if link.hovered {
            palette.text
        } else {
            palette.text_secondary
        };
        ui.painter().rect_filled(line, 0.0, color);
        if focused {
            ui.painter()
                .focus_ring(place, style.rounding.widget, &style);
        }
        if link.hovered {
            let whole = if shown == *text { "" } else { text };
            show_tooltip_for(ui, place, format!("{whole}\n{}", error.why).trim_start());
        }
        if link.clicked {
            clicked = Some(error);
        }
        left += size.x + BETWEEN;
    }
    clicked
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

    #[test]
    fn two_errors_have_a_link_each_if_there_is_room() {
        let all = ["Fix Name", "Fix Version", "Fix Scene"].map(String::from);
        let links = |count: usize, fits: bool| link_texts(all[..count].to_vec(), fits);
        assert_eq!(links(1, false), ["Fix Name"]);
        assert_eq!(links(2, true), ["Fix Name", "Fix Version"]);
        assert_eq!(links(2, false), ["Fix Name and 1 more"]);
        assert_eq!(links(3, true), ["Fix Name and 2 more"]);
        assert!(links(0, true).is_empty());
    }
}
