//! Rows of a small form in a menu flyout or a popup.

use crusty_gui::context::Ui;
use crusty_gui::math::Pos2;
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

/// What cannot be changed now, in line with the fields of a [`form_row`].
pub(super) fn form_row_value(ui: &mut Ui, text: &str) {
    let style = ui.style();
    let size = ui.text_mut().measure(text, style.fonts.body, None);
    let rect = ui.allocate(size);
    let at = Pos2::new(rect.min.x, rect.min.y);
    ui.painter()
        .text(at, text, style.fonts.body, style.palette.text, None);
}
