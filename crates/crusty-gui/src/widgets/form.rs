//! A row with a label and a field: the grid that every panel has, so use it instead of placing
//! text and fields by hand. The other parts that all panels share are modules of their own
//! beside this one: a search, the title of a section, key caps, what an empty list says, a note
//! below a field, a value only to read, and the buttons at the end of a dialog.

use super::note::error_edge;
use super::{Button, Note, marked_text, show_tooltip_for, warning_sign};
use crate::context::{Direction, Ui, UiOptions};
use crate::math::{Pos2, Rect, Vec2};
use crate::text::Elide;

pub(crate) const NO_ROOM: UiOptions = UiOptions {
    padding: Vec2::ZERO,
    spacing: 0.0,
};

/// At the end of a row, for the way back. The Inspector's rows (`row_layout::End`) use the
/// same column, so it is theirs too.
pub const END_W: f32 = 24.0;
/// Before it, where it [stands beside the field](FormRow::resets_beside).
const RESET_GAP: f32 = 6.0;
/// From the end of such a field to what comes after the way back.
pub const RESET_BESIDE_W: f32 = RESET_GAP + END_W;

/// The line of a label that stands above its field, where the column is too narrow for it to
/// stand beside. The Inspector's rows use the same.
pub const LABEL_ABOVE_H: f32 = 20.0;

/// How wide the labels are in rows of this width. The Inspector has the same column.
pub fn label_width(row: f32) -> f32 {
    // The least has room for `Receive Shadows`.
    (row * 0.4).clamp(116.0, 170.0)
}

/// A label, its field in a column that is the same in all rows, and at the end the way
/// back to the default.
///
/// ```ignore
/// let row = FormRow::new("Friction")
///     .help("How much it slows down on the ground")
///     .reset((friction != 0.5).then_some("0.5"))
///     .show(ui, |ui| DragValue::new(&mut friction).width(ui.available_size().x).show(ui));
/// if row.reset {
///     friction = 0.5;
/// }
/// ```
pub struct FormRow<'a> {
    label: &'a str,
    help: &'a str,
    label_w: Option<f32>,
    field_w: Option<f32>,
    height: Option<f32>,
    indent: f32,
    reset: Option<String>,
    reset_to: &'a str,
    resets_beside: bool,
    name: &'a str,
    has_end: bool,
    enabled: bool,
    note: Option<Note<'a>>,
    mark: &'a str,
    is_above: bool,
}

pub struct FormRowOutput<R> {
    /// What the field returned.
    pub inner: R,
    /// The user wants the default back.
    pub reset: bool,
    /// The button at the warning was clicked.
    pub fix: bool,
    /// The second one was.
    pub also_fix: bool,
    /// A number is still being typed outside its limits.
    pub invalid_entry: bool,
    pub rect: Rect,
}

impl<'a> FormRow<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            help: "",
            label_w: None,
            field_w: None,
            height: None,
            indent: 0.0,
            reset: None,
            reset_to: "the default",
            resets_beside: false,
            name: label,
            has_end: true,
            enabled: true,
            note: None,
            mark: "",
            is_above: false,
        }
    }

    /// The label has a line of its own above the field, which gets the whole width: for a
    /// panel too narrow for both side by side.
    pub fn label_above(mut self, is_above: bool) -> Self {
        self.is_above = is_above;
        self
    }

    /// What a search is for: these letters stand out in the label.
    pub fn mark(mut self, searched: &'a str) -> Self {
        self.mark = searched;
        self
    }

    /// Shown while the pointer is on the label.
    pub fn help(mut self, help: &'a str) -> Self {
        self.help = help;
        self
    }

    /// Instead of [`label_width`] of the row.
    pub fn label_width(mut self, width: f32) -> Self {
        self.label_w = Some(width);
        self
    }

    /// The field gets no more than this.
    pub fn max_field(mut self, width: f32) -> Self {
        self.field_w = Some(width);
        self
    }

    /// For a field that is higher than others.
    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    /// Belongs to the row above.
    pub fn indent(mut self, indent: f32) -> Self {
        self.indent = indent;
        self
    }

    /// The value is not the default, which is this: shows the way back. `None`: it is.
    pub fn reset(mut self, default: Option<impl Into<String>>) -> Self {
        self.reset = default.map(Into::into);
        self
    }

    /// Where [`reset`](Self::reset) goes back to, if that is not `the default`.
    pub fn reset_to(mut self, place: &'a str) -> Self {
        self.reset_to = place;
        self
    }

    /// The way back stands right after what the field drew, and not at the end of the column:
    /// for a wide window, whose fields are of different widths.
    pub fn resets_beside(mut self) -> Self {
        self.resets_beside = true;
        self
    }

    /// What a script calls the field, if not by its label.
    pub fn name(mut self, name: &'a str) -> Self {
        self.name = name;
        self
    }

    /// No column for the way back. For rows none of which has one, as in a dialog.
    pub fn no_reset(mut self) -> Self {
        self.has_end = false;
        self
    }

    /// Only for the label: the field knows itself.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// What is wrong with the value, below the field: as a rule a
    /// [`warning`](Note::warning), and one that is [`blocking`](Note::blocking) gives the field
    /// an edge in the colour of errors. Its [`button`](Note::button) answers with
    /// [`fix`](FormRowOutput::fix), and [`also`](Note::also) with
    /// [`also_fix`](FormRowOutput::also_fix).
    pub fn note(mut self, note: Option<Note<'a>>) -> Self {
        self.note = note;
        self
    }

    /// `field` draws in the column of the fields, where `ui.available_size().x` is its
    /// width, and everything in it is in the middle of the row.
    pub fn show<R>(self, ui: &mut Ui, field: impl FnOnce(&mut Ui) -> R) -> FormRowOutput<R> {
        let mut row = self;
        let reset = row.reset.take();
        row.show_with_reset(ui, |ui| (field(ui), reset))
    }

    /// Decide whether to offer a reset using the value after the field has been edited.
    pub fn show_with_reset<R>(
        self,
        ui: &mut Ui,
        field: impl FnOnce(&mut Ui) -> (R, Option<String>),
    ) -> FormRowOutput<R> {
        // As in a panel that scrolls: its tooltips do not cover the next row.
        let panel = ui.clip_rect();
        ui.rows_of_panel(panel, |ui| self.show_row(ui, field))
    }

    fn show_row<R>(
        self,
        ui: &mut Ui,
        field: impl FnOnce(&mut Ui) -> (R, Option<String>),
    ) -> FormRowOutput<R> {
        let style = ui.style();
        let palette = style.palette;
        let control = style.metrics.control_height;
        let height = self.height.unwrap_or(control);
        let id = ui.alloc_id(("form row", self.label));
        let start = ui.cursor();
        let width = ui.available_size().x;
        let lead = if self.is_above { LABEL_ABOVE_H } else { 0.0 };
        let row = Rect::from_min_size(start, Vec2::new(width, lead + height));
        let end = if self.has_end { END_W } else { 0.0 };
        let label_w = match self.is_above {
            true => self.indent,
            false => self.label_w.unwrap_or_else(|| label_width(width)),
        };

        // The label is in line with the first field, however many are below it.
        let (room, label_h) = match self.is_above {
            true => ((width - self.indent - end).max(0.0), lead),
            false => ((label_w - self.indent - 8.0).max(0.0), control),
        };
        let label = Rect::from_min_size(
            start + Vec2::new(self.indent, 0.0),
            Vec2::new(room, label_h),
        );
        let shown = ui
            .painter()
            .elide(self.label, style.fonts.body, room, Elide::End);
        let line = ui.painter().measure_text(&shown, style.fonts.body, None).y;
        let tip = match (shown == self.label, self.help.is_empty()) {
            (true, _) => self.help.to_string(),
            (false, true) => self.label.to_string(),
            (false, false) => format!("{}\n{}", self.label, self.help),
        };
        if !tip.is_empty() && ui.contains_pointer(label) {
            show_tooltip_for(ui, label, &tip);
        }

        let field_w = (width - label_w - end).max(0.0);
        let field_w = self.field_w.map_or(field_w, |most| field_w.min(most));
        let place = Rect::from_min_size(
            Pos2::new(start.x + label_w, start.y + lead),
            Vec2::new(field_w, height),
        );
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: 6.0,
        };
        // What the field says of itself goes to this row alone: a row inside the field of
        // another gets what that one had back.
        let memory = &mut ui.ctx_mut().memory;
        let outer = (memory.field_of_row.take(), memory.wrong_of_row.take());
        let ((inner, default), used) =
            ui.run_at(place, Direction::LeftToRight, id, options, |ui| {
                ui.named_field(self.name, |ui| ui.row(height, field))
            });

        let color = match (self.enabled, default.is_some()) {
            (false, _) => palette.text_disabled,
            (true, true) => palette.text,
            (true, false) => palette.label(),
        };
        let at = Pos2::new(label.min.x, label.center().y - line * 0.5);
        marked_text(ui, at, &shown, self.mark, style.fonts.body, color);
        let mut reset = false;
        if let (true, Some(default)) = (self.has_end, &default) {
            let x = match self.resets_beside {
                true => used.max.x + RESET_GAP,
                false => place.max.x,
            };
            let at = Pos2::new(x, start.y + lead);
            let rect = Rect::from_min_size(at, Vec2::new(END_W, control));
            let tip = format!("Back to {}: {default}", self.reset_to);
            let icon = ui.ctx().icons.reset;
            let button = Button::new(if icon.is_some() { "" } else { "\u{21BA}" })
                .icon(icon)
                .ghost()
                .icon_tint(match ui.contains_pointer(rect) {
                    true => palette.text,
                    false => palette.text_secondary,
                })
                .tooltip(tip)
                .takes_focus(false)
                .at(rect);
            (reset, _) = ui.run_at(row, Direction::LeftToRight, id.with("end"), NO_ROOM, |ui| {
                ui.named(self.name, |ui| {
                    ui.name_next("reset");
                    button.show(ui).clicked
                })
            });
        }
        ui.allocate(row.size());
        let mut fix = [false; 2];
        let memory = &mut ui.ctx_mut().memory;
        let typed = memory.wrong_of_row.take();
        let field_itself = memory.field_of_row.take();
        (memory.field_of_row, memory.wrong_of_row) = outer;
        // What the field says of what is typed in it now comes first. Its button only takes the
        // keyboard from the field, which then has the number.
        let is_typed = typed.is_some();
        let note = match &typed {
            Some((why, becomes)) => {
                Some(Note::new(why).blocking(true).button(Some(becomes.as_str())))
            }
            None => self.note,
        };
        if let Some(note) = note {
            let blocks = note.blocking;
            if blocks {
                // Yellow would be what is selected, and orange what has the keyboard.
                let edge = Rect::from_min_max(place.min, Pos2::new(used.max.x, place.max.y));
                error_edge(ui, edge);
            }
            // The sign is below the field. Of several fields the one that is wrong has it, too.
            if let (Some(wrong), false) = (field_itself, blocks) {
                warning_sign(ui, wrong);
            }
            // As wide as the field, so that the button is near. A narrow one has no room for text.
            const ENOUGH: f32 = 240.0;
            let room = match place.width() >= ENOUGH {
                true => place.width(),
                false => row.max.x - place.min.x,
            };
            let below = Pos2::new(place.min.x, row.max.y + 4.0);
            let below = Rect::from_min_size(below, Vec2::new(room, 0.0));
            let id = id.with("warning");
            let (clicked, used) = ui.run_at(below, Direction::TopDown, id, NO_ROOM, |ui| {
                ui.named(self.name, |ui| note.show_both(ui))
            });
            if !is_typed {
                fix = clicked;
            }
            ui.allocate(Vec2::new(width, 4.0 + used.height()));
        }
        FormRowOutput {
            inner,
            reset,
            fix: fix[0],
            also_fix: fix[1],
            invalid_entry: is_typed,
            rect: row,
        }
    }
}

/// Two fields beside each other in the column of one, equally wide.
///
/// ```ignore
/// FormRow::new("Range").show(ui, |ui| {
///     field_pair(ui, |ui| from.show(ui), |ui| to.show(ui))
/// });
/// ```
pub fn field_pair<A, B>(
    ui: &mut Ui,
    left: impl FnOnce(&mut Ui) -> A,
    right: impl FnOnce(&mut Ui) -> B,
) -> (A, B) {
    const GAP: f32 = 4.0;
    let height = ui.style().metrics.control_height;
    let all = Vec2::new(ui.available_size().x, height);
    let all = Rect::from_min_size(ui.cursor(), all);
    let half = Vec2::new(((all.width() - GAP) * 0.5).max(0.0), height);
    let id = ui.alloc_id("field pair");
    let row = Direction::LeftToRight;
    let place = Rect::from_min_size(all.min, half);
    let (left, _) = ui.run_at(place, row, id.with(0), NO_ROOM, left);
    let place = Rect::from_min_size(Pos2::new(all.max.x - half.x, all.min.y), half);
    let (right, _) = ui.run_at(place, row, id.with(1), NO_ROOM, right);
    ui.allocate(all.size());
    (left, right)
}
