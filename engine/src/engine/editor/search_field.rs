//! The field to search a panel, `width` wide.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::widgets::SearchField;

pub(super) const SEARCH_H: f32 = 24.0;

/// For what is to be found by `text`. A script calls it `name`. Returns what it is for the
/// keyboard: Down leads from it to what it found.
pub(super) fn search_field(
    ui: &mut Ui,
    name: &str,
    text: &mut String,
    hint: &str,
    width: f32,
) -> Id {
    let field = SearchField::new(text, hint).name(name).width(width);
    field.show(ui).response.id
}
