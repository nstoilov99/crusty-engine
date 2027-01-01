//! A line below a field that says what is wrong with it, and the signs of a wrong value.

use super::marked::find_letters;
use super::{Button, marked_text};
use crate::context::Ui;
use crate::math::{Color, Pos2, Rect, Vec2};
use crate::paint::TextureId;
use crate::ui_tree::WidgetKind;

/// A line that says something about what is above it: why a value cannot be changed, or,
/// as a [`warning`](Self::warning), what is wrong. With a button if there is one answer.
///
/// ```ignore
/// let note = Note::new("This name is taken").warning().button(Some("Use the other"));
/// if note.show(ui) { /* the button */ }
/// ```
pub struct Note<'a> {
    text: &'a str,
    is_warning: bool,
    pub(crate) blocking: bool,
    button: Option<&'a str>,
    also: Option<&'a str>,
    destructive: bool,
    mark: &'a str,
}

impl<'a> Note<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            is_warning: false,
            blocking: false,
            button: None,
            also: None,
            destructive: false,
            mark: "",
        }
    }

    /// A second button, before that of [`button`](Self::button): `Add https://`.
    pub fn also(mut self, label: Option<&'a str>) -> Self {
        self.also = label;
        self
    }

    /// What a search is for: these letters stand out in the text.
    pub fn mark(mut self, searched: &'a str) -> Self {
        self.mark = searched;
        self
    }

    /// With the icon and the colour of warnings.
    pub fn warning(mut self) -> Self {
        self.is_warning = true;
        self
    }

    /// A problem that prevents saving, as opposed to advice: with the icon of errors. In a
    /// [`FormRow`](super::FormRow) the field gets an edge in their colour.
    pub fn blocking(mut self, blocks: bool) -> Self {
        self.blocking = blocks;
        if blocks { self.warning() } else { self }
    }

    /// The button of [`also`](Self::also) would replace or delete data: it stands after the
    /// other, and has an edge in the colour of danger.
    pub fn also_destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    /// [`blocking`](Self::blocking), and the edge around the field, outside a
    /// [`FormRow`](super::FormRow).
    pub fn blocking_at(self, ui: &mut Ui, field: Rect) -> Self {
        error_edge(ui, field);
        self.blocking(true)
    }

    /// `Open the parent`, after the text, or below one of several lines.
    pub fn button(mut self, label: Option<&'a str>) -> Self {
        self.button = label;
        self
    }

    /// As wide as there is room. Returns whether its button was clicked.
    pub fn show(self, ui: &mut Ui) -> bool {
        self.show_both(ui)[0]
    }

    /// [`show`](Self::show) for one with a second button: whether the button was clicked, and
    /// whether that of [`also`](Self::also) was.
    pub fn show_both(self, ui: &mut Ui) -> [bool; 2] {
        const ICON: f32 = 16.0;
        const GAP: f32 = 6.0;
        let style = ui.style();
        let palette = style.palette;
        let font = style.fonts.body;
        let control = style.metrics.control_height;
        // After a click the keys are where they were: Ctrl+Z must still undo.
        let new = |label| Button::new(label).takes_focus(false).tab_stop();
        let button = self.button.map(new);
        let button_size = button.as_ref().map(|button| button.desired_size(ui));
        let also = self.also.map(new).map(|button| {
            if self.destructive {
                button.danger_outline()
            } else {
                button
            }
        });
        let also_w = also.as_ref().map_or(0.0, |it| it.desired_size(ui).x + GAP);
        let icons = ui.ctx().icons;
        let icon = match self.blocking {
            true => icons.error,
            false => icons.warning.filter(|_| self.is_warning),
        };
        let icon_w = icon.map_or(0.0, |_| ICON + GAP);
        let width = ui.available_size().x;
        let beside = button_size.map_or(0.0, |size| size.x + GAP) + also_w;
        // Beside a text of one line, or below one of several.
        let whole = ui.painter().measure_text(self.text, font, None).x.ceil();
        let is_below = beside > 0.0 && icon_w + whole + GAP + beside > width;
        let room = match is_below {
            true => width - icon_w,
            false => width - icon_w - beside,
        };
        let room = room.max(1.0);
        let text = ui.painter().measure_text(self.text, font, Some(room));
        let least = if button_size.is_some() && !is_below {
            control
        } else {
            18.0
        };
        let line_h = text.y.max(least);
        let button_h = if is_below { control + 4.0 } else { 0.0 };
        let rect = ui.allocate(Vec2::new(width, line_h + button_h));

        let id = ui.alloc_id(("note", self.text));
        if self.is_warning {
            ui.name_next("warning");
        }
        ui.record_named(id, WidgetKind::Label, self.text, rect);
        let one_line = ui.painter().measure_text("X", font, None).y;
        let top = rect.min.y + (line_h - text.y) * 0.5;
        // The icon says what it is. The words are to be read.
        let color = match (self.is_warning, icon.is_some()) {
            (_, true) => palette.text,
            _ if self.blocking => palette.danger_text,
            (true, false) => palette.warning,
            (false, _) => palette.text_secondary,
        };
        if let Some(icon) = icon {
            let center = Pos2::new(rect.min.x + ICON * 0.5, top + one_line * 0.5);
            let place = ui.ctx().snap_square(center, ICON);
            ui.painter().image(place, icon, Color::WHITE);
        }
        let at = Pos2::new(rect.min.x + icon_w, top);
        if find_letters(self.text, self.mark).is_none() {
            ui.painter().text(at, self.text, font, color, Some(room));
        } else {
            for (line, text) in lines_of(ui, self.text, room).iter().enumerate() {
                let at = at + Vec2::new(0.0, one_line * line as f32);
                marked_text(ui, at, text, self.mark, font, color);
            }
        }
        let (Some(button), Some(size)) = (button, button_size) else {
            return [false; 2];
        };
        // Give the safe alternative first place when the other destroys work.
        let left = match is_below {
            true => Pos2::new(rect.min.x, rect.max.y - control),
            // Right after the words, which it belongs to.
            false => Pos2::new(rect.min.x + icon_w + whole + GAP, rect.min.y),
        };
        let after = |width| Pos2::new(left.x + width, left.y);
        let at = if self.destructive {
            left
        } else {
            after(also_w)
        };
        let clicked = button.at(Rect::from_min_size(at, size)).show(ui).clicked;
        let alternate = also.is_some_and(|also| {
            let at = if self.destructive {
                after(size.x + GAP)
            } else {
                left
            };
            let size = Vec2::new(also_w - GAP, size.y);
            also.at(Rect::from_min_size(at, size)).show(ui).clicked
        });
        [clicked, alternate]
    }
}

/// The edge of a field whose value prevents saving.
pub(crate) fn error_edge(ui: &mut Ui, field: Rect) {
    let style = ui.style();
    ui.painter().rect_stroke(
        field,
        style.rounding.widget,
        style.metrics.border,
        style.palette.danger_text,
    );
}

/// The sign of a wrong value, inside its field at the right end. For one that has no [`Note`]
/// below it: a cell of a table, a field in a list. An edge would look like that of the field
/// that is typed in.
pub fn warning_sign(ui: &mut Ui, field: Rect) {
    let icon = ui.ctx().icons.warning;
    sign(ui, field, icon);
}

/// The same for a value with which nothing can be saved.
pub fn error_sign(ui: &mut Ui, field: Rect) {
    let icon = ui.ctx().icons.error;
    sign(ui, field, icon);
}

fn sign(ui: &mut Ui, field: Rect, icon: Option<TextureId>) {
    const SIGN: f32 = 14.0;
    let Some(icon) = icon else {
        return;
    };
    let center = Pos2::new(field.max.x - SIGN * 0.5 - 4.0, field.center().y);
    // Over the end of a long text.
    let ground = Rect::from_min_max(
        Pos2::new(center.x - SIGN * 0.5 - 3.0, field.min.y + 1.0),
        field.max - Vec2::splat(1.0),
    );
    let style = ui.style();
    let place = ui.ctx().snap_square(center, SIGN);
    let mut painter = ui.painter();
    painter.rect_filled(ground, style.rounding.widget, style.palette.input);
    painter.image(place, icon, Color::WHITE);
}

/// The lines of a text that is `room` wide: to draw a line by itself.
fn lines_of(ui: &mut Ui, text: &str, room: f32) -> Vec<String> {
    let font = ui.style().fonts.body;
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let last = lines.last().map_or("", String::as_str);
        let longer = format!("{last} {word}");
        let longer = longer.trim_start();
        if last.is_empty() || ui.painter().measure_text(longer, font, None).x <= room {
            let longer = longer.to_string();
            lines.pop();
            lines.push(longer);
        } else {
            lines.push(word.to_string());
        }
    }
    lines
}
