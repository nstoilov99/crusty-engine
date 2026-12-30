//! The field to search a panel: its picture inside, and a button that clears it.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::widgets::{Button, TextEdit};

pub(super) const SEARCH_H: f32 = 24.0;
/// Between the edges of a panel and what is in it.
pub(super) const MARGIN: f32 = 8.0;
const CLEAR_W: f32 = 20.0;

/// `width` wide, for what is to be found by `text`. A script calls it `name`. Escape
/// clears it, too.
pub(super) fn search_field(
    ui: &mut Ui,
    icons: &HashMap<String, TextureId>,
    name: &str,
    text: &mut String,
    hint: &str,
    width: f32,
) {
    let at = ui.cursor();
    let has_text = !text.is_empty();
    ui.name_next(name);
    let field = TextEdit::new(text)
        .icon(icons.get("search").copied())
        .width(width)
        .height(SEARCH_H)
        .fill(ui.style().palette.input)
        .inert_end(if has_text { CLEAR_W } else { 0.0 })
        .hint(hint)
        .show_full(ui);
    // It is there or not, and what follows keeps its id.
    let id = field.response.id.with("clear");
    let at = Pos2::new(at.x + width - CLEAR_W, at.y + 2.0);
    let rect = Rect::from_min_size(at, Vec2::new(CLEAR_W - 2.0, SEARCH_H - 4.0));
    let clear = Button::new("")
        .icon(icons.get("close").copied())
        .ghost()
        .takes_focus(false)
        .tooltip("Clear")
        .at(rect);
    if has_text {
        ui.name_next(&format!("clear {name}"));
    }
    let across = Direction::LeftToRight;
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let clicked = has_text
        && ui
            .run_at(rect, across, id, options, |ui| clear.show(ui).clicked)
            .0;
    if clicked || field.cancelled {
        text.clear();
    }
}
