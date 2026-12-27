//! Rows of a small form in a menu flyout or a popup.

use crusty_gui::context::Ui;
use crusty_gui::math::{Pos2, Vec2};

const LABEL_W: f32 = 64.0;

/// A label and its field, labels in a column of one width: the label is
/// centered against the field's height, and the field gets the width that is
/// left, so nothing overflows the popup.
pub(super) fn form_row(ui: &mut Ui, label: &str, field: impl FnOnce(&mut Ui, f32)) {
    let style = ui.style();
    let font = style.fonts.body;
    let dim = style.palette.text_secondary;
    let row_h = font + 12.0; // combo trigger height; TextEdit is font + 10
    let field_w = ui.available().width() - LABEL_W;
    let top = ui.cursor().y;
    ui.horizontal(|ui| {
        let start = ui.cursor();
        ui.painter().text(
            Pos2::new(start.x, start.y + (row_h - font * 1.25) * 0.5),
            label,
            font,
            dim,
            None,
        );
        ui.set_cursor(Pos2::new(start.x + LABEL_W, start.y));
        // The label names the row's field: `Build Game/Target`.
        ui.named_field(label.trim_end_matches(':'), |ui| field(ui, field_w));
    });
    let advanced = ui.cursor().y - top;
    if advanced < row_h {
        ui.add_space(row_h - advanced);
    }
}

/// Read-only value text aligned like the widgets in [`form_row`].
pub(super) fn form_row_value(ui: &mut Ui, text: &str) {
    let style = ui.style();
    let font = style.fonts.body;
    let row_h = font + 12.0;
    let w = ui.text_mut().measure(text, font, None).x;
    let rect = ui.allocate(Vec2::new(w, row_h));
    ui.painter().text(
        Pos2::new(rect.min.x, rect.min.y + (row_h - font * 1.25) * 0.5),
        text,
        font,
        style.palette.text,
        None,
    );
}
