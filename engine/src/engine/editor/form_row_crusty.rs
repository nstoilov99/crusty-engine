//! Rows of a small form in a menu flyout or a popup.

use crusty_gui::context::Ui;
use crusty_gui::widgets::FormRow;

const LABEL_W: f32 = 72.0;

/// A label and its field, which gets the width that is left.
pub(super) fn form_row(ui: &mut Ui, label: &str, field: impl FnOnce(&mut Ui, f32)) {
    let row = FormRow::new(label).label_width(LABEL_W).no_reset();
    row.show(ui, |ui| {
        let width = ui.available_size().x;
        field(ui, width);
    });
}
