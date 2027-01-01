//! The parts that every panel has: a row with a label and a field, a search, the
//! title of a section, key caps, what an empty list says, and the buttons at the end
//! of a dialog. They give all panels one grid, so use them instead of placing text and
//! fields by hand.

use std::borrow::Cow;
use std::ops::Range;

use super::{Button, TextEdit, paint_cross, show_tooltip_for};
use crate::context::{Direction, Ui, UiOptions};
use crate::id::Id;
use crate::math::{Color, Pos2, Rect, Vec2};
use crate::paint::TextureId;
use crate::text::{Elide, FontFamily};
use crate::ui_tree::WidgetKind;

/// Pictures for the buttons that widgets have of their own.
/// See [`Context::icons`](crate::context::Context::icons).
#[derive(Clone, Copy, Debug, Default)]
pub struct WidgetIcons {
    /// Of a [`SearchField`].
    pub search: Option<TextureId>,
    /// Back to the value from before: at the end of a [`FormRow`].
    pub reset: Option<TextureId>,
    /// Before the text of a warning.
    pub warning: Option<TextureId>,
    /// Before the text of what stops a save.
    pub error: Option<TextureId>,
    /// Of [`Button::add`].
    pub add: Option<TextureId>,
}

const NO_ROOM: UiOptions = UiOptions {
    padding: Vec2::ZERO,
    spacing: 0.0,
};

/// At the end of a row, for the way back.
const END_W: f32 = 24.0;
/// Before it, where it [stands beside the field](FormRow::resets_beside).
const RESET_GAP: f32 = 6.0;
/// From the end of such a field to what comes after the way back.
pub const RESET_BESIDE_W: f32 = RESET_GAP + END_W;

/// The line of a label that stands above its field.
const LABEL_ABOVE_H: f32 = 20.0;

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
    warning: Option<&'a str>,
    blocking: bool,
    fix: Option<&'a str>,
    also_fix: Option<&'a str>,
    destructive: bool,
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
            warning: None,
            blocking: false,
            fix: None,
            also_fix: None,
            destructive: false,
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

    /// What is wrong with the value: below the field, which gets an edge in the colour of
    /// warnings.
    pub fn warning(mut self, text: Option<&'a str>) -> Self {
        self.warning = text;
        self
    }

    /// A problem that prevents saving, as opposed to advice.
    pub fn blocking(mut self, blocks: bool) -> Self {
        self.blocking = blocks;
        self
    }

    /// A button at the [`warning`](Self::warning), for when there is one answer to it.
    pub fn fix(mut self, label: Option<&'a str>) -> Self {
        self.fix = label;
        self
    }

    /// A second button at the [`warning`](Self::warning), before that of [`fix`](Self::fix):
    /// for when there are two answers to it.
    pub fn also_fix(mut self, label: Option<&'a str>) -> Self {
        self.also_fix = label;
        self
    }

    /// The second repair would replace or delete data.
    pub fn destructive_alternative(mut self) -> Self {
        self.destructive = true;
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
        let memory = &mut ui.ctx_mut().memory;
        (memory.field_of_row, memory.wrong_of_row) = (None, None);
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
        // What the field says of what is typed in it now comes first. Its button only takes the
        // keyboard from the field, which then has the number.
        let typed = ui.ctx_mut().memory.wrong_of_row.take();
        let is_typed = typed.is_some();
        let (text, answer) = match &typed {
            Some((why, fix)) => (Some(why.as_str()), Some(fix.as_str())),
            None => (self.warning, self.fix),
        };
        let blocks = self.blocking || is_typed;
        if text.is_some() && blocks {
            // Yellow would be what is selected, and orange what has the keyboard.
            let edge = Rect::from_min_max(place.min, Pos2::new(used.max.x, place.max.y));
            error_edge(ui, edge);
        }
        if let Some(text) = text {
            // The sign is below the field. Of several fields the one that is wrong has it, too.
            if let Some(wrong) = ui.ctx_mut().memory.field_of_row.take()
                && !blocks
            {
                warning_sign(ui, wrong);
            }
            let note = Note::new(text).warning().button(answer);
            let mut note = note.also(self.also_fix.filter(|_| !is_typed));
            note.destructive = self.destructive;
            note.blocking = blocks;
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

/// A line of text in which the letters that a search is for are white over a thin line, and the
/// others weaker. Every list, tree and panel shows this way what its search found. A ground
/// behind them would look as if the text were selected. `mark` is what is typed, as it is; with nothing in it, or if
/// it is not in the text, it is a line as every other.
pub fn marked_text(ui: &mut Ui, at: Pos2, text: &str, mark: &str, font: f32, color: Color) {
    marked_text_family(ui, at, text, mark, font, color, FontFamily::Ui);
}

/// [`marked_text`] in another font: the name of the row that is selected is bold, whatever was
/// found in it.
pub fn marked_text_family(
    ui: &mut Ui,
    at: Pos2,
    text: &str,
    mark: &str,
    font: f32,
    color: Color,
    family: FontFamily,
) {
    let found = find_letters(text, mark);
    marked_parts(ui, at, text, found.as_slice(), font, color, family);
}

/// The same for a search that finds more than one part. `parts` are in order, and apart from
/// each other.
pub fn marked_parts(
    ui: &mut Ui,
    at: Pos2,
    text: &str,
    parts: &[Range<usize>],
    font: f32,
    color: Color,
    family: FontFamily,
) {
    let palette = ui.style().palette;
    let mut painter = ui.painter();
    let size = painter.measure_text_family(text, font, None, family);
    let mut x_of = |end: usize| {
        let size = painter.measure_text_family(&text[..end], font, None, family);
        size.x
    };
    let places: Vec<(f32, f32)> = parts
        .iter()
        .map(|part| (x_of(part.start), x_of(part.end)))
        .collect();
    let rest = match parts {
        [] => color,
        _ => color.lerp(palette.text_secondary, 0.6),
    };
    let mut begin = (0.0, 0);
    for (part, (from, to)) in parts.iter().zip(places) {
        let before = &text[begin.1..part.start];
        painter.text_family(
            at + Vec2::new(begin.0, 0.0),
            before,
            font,
            rest,
            None,
            family,
        );
        let ground = Rect::from_min_size(
            at + Vec2::new(from - 1.0, 0.0),
            Vec2::new(to - from + 2.0, size.y),
        );
        painter.rect_filled(ground, 2.0, palette.text_secondary.with_alpha(0.3));
        let marked = &text[part.clone()];
        let place = at + Vec2::new(from, 0.0);
        painter.text_family(place, marked, font, Color::WHITE, None, family);
        begin = (to, part.end);
    }
    let after = at + Vec2::new(begin.0, 0.0);
    painter.text_family(after, &text[begin.1..], font, rest, None, family);
}

fn error_edge(ui: &mut Ui, field: Rect) {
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

/// Where `wanted` is in `text`, whatever its capitals.
fn find_letters(text: &str, wanted: &str) -> Option<std::ops::Range<usize>> {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return None;
    }
    let is_here = |at: &usize| {
        let part = text.get(*at..*at + wanted.len());
        part.is_some_and(|part| part.eq_ignore_ascii_case(wanted))
    };
    let found = || text.char_indices().map(|(at, _)| at).filter(is_here);
    // `rate` in "Operate at this rate" is the last word.
    let begins = |at: &usize| !text[..*at].ends_with(char::is_alphanumeric);
    let at = found().find(begins).or_else(|| found().next())?;
    Some(at..at + wanted.len())
}

/// A value that cannot be changed here: quieter than a field, with no edge, and the text as
/// easy to read. Say why with a [`Note`] below it, or a tooltip.
///
/// ```ignore
/// ReadSlot::new("0.35").unit("m").show(ui);
/// ```
pub struct ReadSlot<'a> {
    text: &'a str,
    unit: &'a str,
    icon: Option<TextureId>,
    why: &'a str,
    color: Option<Color>,
    cut: Elide,
    is_number: bool,
    width: Option<f32>,
    over: Option<Color>,
    before: f32,
    as_field: bool,
}

/// From the edge of a slot to its text, as in a field.
const SLOT_PAD: f32 = 6.0;
/// How much lighter a slot is than the row that it lies [`over`](ReadSlot::over).
const READ_OVER: f32 = 0.03;

impl<'a> ReadSlot<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            unit: "",
            icon: None,
            why: "",
            color: None,
            cut: Elide::Middle,
            is_number: false,
            width: None,
            over: None,
            before: 0.0,
            as_field: false,
        }
    }

    /// With the ground and the edge of a field: for the twin of a field in which somebody
    /// types elsewhere. It follows that one, and looks no different while it does.
    pub fn as_field(mut self) -> Self {
        self.as_field = true;
        self
    }

    /// Left free in front of the text, for a picture that the caller draws.
    pub fn room_before(mut self, width: f32) -> Self {
        self.before = width;
        self
    }

    /// The ground that it lies on, where that is not a panel's: the row of a list that is
    /// selected. It is lighter than that too, and so looks the same on every row.
    pub fn over(mut self, ground: Color) -> Self {
        self.over = Some(ground);
        self
    }

    /// Digits of one width, with the unit at the right end, as in a
    /// [`DragValue`](super::DragValue).
    pub fn number(text: &'a str, unit: &'a str) -> Self {
        Self {
            unit,
            cut: Elide::End,
            is_number: true,
            ..Self::new(text)
        }
    }

    /// Small and gray at the right end: where the value is from.
    pub fn note(mut self, note: &'a str) -> Self {
        self.unit = note;
        self
    }

    pub fn icon(mut self, icon: Option<TextureId>) -> Self {
        self.icon = icon;
        self
    }

    /// For what is no value, or a wrong one.
    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// Shown under the pointer: why it cannot be changed, and where it can.
    pub fn why(mut self, why: &'a str) -> Self {
        self.why = why;
        self
    }

    /// Where a text that is too long is cut, if not in the middle.
    pub fn cut(mut self, cut: Elide) -> Self {
        self.cut = cut;
        self
    }

    /// Instead of all that is left.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Takes its room in the layout.
    pub fn show(self, ui: &mut Ui) -> Rect {
        let width = self.width.unwrap_or_else(|| ui.available_size().x);
        let height = ui.style().metrics.control_height;
        let rect = ui.allocate(Vec2::new(width, height));
        self.show_in(ui, rect);
        rect
    }

    /// In a room that the caller has.
    pub fn show_in(self, ui: &mut Ui, rect: Rect) {
        let style = ui.style();
        let palette = style.palette;
        let ground = match (self.as_field, self.over) {
            (true, _) => palette.input,
            (false, Some(ground)) => ground.lerp(Color::WHITE, READ_OVER),
            (false, None) => style.read_ground(),
        };
        let round = style.rounding.widget;
        ui.painter().rect_filled(rect, round, ground);
        if self.as_field {
            ui.painter()
                .rect_stroke(rect, round, style.metrics.border, palette.stroke);
        }
        let mut left = rect.min.x + SLOT_PAD + self.before;
        let mut right = rect.max.x - SLOT_PAD;
        if let Some(icon) = self.icon {
            const ICON: f32 = 16.0;
            let center = Pos2::new(left + ICON * 0.5, rect.center().y);
            let place = ui.ctx().snap_square(center, ICON);
            ui.painter().image(place, icon, Color::WHITE);
            left += ICON + 4.0;
        }
        let mono = FontFamily::Mono;
        if !self.unit.is_empty() {
            let font = style.fonts.small;
            let size = ui
                .painter()
                .measure_text_family(self.unit, font, None, mono);
            let at = Pos2::new(right - size.x, rect.center().y - size.y * 0.5);
            let color = palette.text_secondary;
            ui.painter()
                .text_family(at, self.unit, font, color, None, mono);
            right = at.x - 4.0;
        }
        let (font, family) = match self.is_number {
            true => (style.fonts.mono, mono),
            false => (style.fonts.body, FontFamily::Ui),
        };
        let room = (right - left).max(0.0);
        let mut painter = ui.painter();
        let shown = painter.elide_family(self.text, font, room, self.cut, family);
        let line = painter.measure_text_family(&shown, font, None, family).y;
        let at = Pos2::new(left, rect.center().y - line * 0.5);
        let color = self.color.unwrap_or(palette.text);
        painter.text_family(at, &shown, font, color, None, family);

        let id = ui.alloc_id("read slot");
        ui.record_named(id, WidgetKind::Label, self.text, rect);
        let tip = match (shown == self.text, self.why.is_empty()) {
            (true, _) => self.why.to_string(),
            (false, true) => self.text.to_string(),
            (false, false) => format!("{}\n{}", self.text, self.why),
        };
        if !tip.is_empty() && ui.contains_pointer(rect) {
            show_tooltip_for(ui, rect, &tip);
        }
    }
}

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
    blocking: bool,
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

    /// For validation after a text field was edited, outside a FormRow.
    pub fn blocking_at(mut self, ui: &mut Ui, field: Rect) -> Self {
        error_edge(ui, field);
        self.blocking = true;
        self.warning()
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

/// The field to search a panel: the glass inside it, and a cross that clears it.
/// Escape clears it, too.
pub struct SearchField<'a> {
    text: &'a mut String,
    name: &'a str,
    hint: &'a str,
    width: Option<f32>,
    focus: bool,
    keeps_focus: bool,
}

const CLEAR_W: f32 = 22.0;

impl<'a> SearchField<'a> {
    /// `hint` says what it finds: `Search entities`.
    pub fn new(text: &'a mut String, hint: &'a str) -> Self {
        Self {
            text,
            name: "search",
            hint,
            width: None,
            focus: false,
            keeps_focus: false,
        }
    }

    /// Enter leaves the keyboard in it: with nothing to take, typing goes on.
    pub fn keeps_focus(mut self) -> Self {
        self.keeps_focus = true;
        self
    }

    /// What a script calls it, if not `search`.
    pub fn name(mut self, name: &'a str) -> Self {
        self.name = name;
        self
    }

    /// Instead of all that is left.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Give it the keyboard, in the frame in which its panel opens.
    pub fn request_focus(mut self, focus: bool) -> Self {
        self.focus = focus;
        self
    }

    pub fn show(self, ui: &mut Ui) -> super::TextEditOutput {
        let width = self.width.unwrap_or_else(|| ui.available_size().x);
        let has_text = !self.text.is_empty();
        ui.name_next(self.name);
        let icon = ui.ctx().icons.search;
        let field = TextEdit::new(self.text)
            .icon(icon)
            .width(width)
            .inert_end(if has_text { CLEAR_W } else { 0.0 })
            .hint(self.hint)
            .request_focus(self.focus)
            .keep_focus_on_submit(self.keeps_focus)
            .show_full(ui);
        let mut clears = field.cancelled;
        if has_text {
            let all = field.response.rect;
            let rect = Rect::from_min_max(Pos2::new(all.max.x - CLEAR_W, all.min.y), all.max);
            let id = field.response.id.with("clear");
            ui.name_next(&format!("clear {}", self.name));
            let clear = ui.interact(id, rect);
            ui.record(id, WidgetKind::Button, "Clear", rect);
            let palette = ui.style().palette;
            let color = match clear.hovered {
                true => palette.text,
                false => palette.text_secondary,
            };
            paint_cross(ui.painter().paint_mut(), rect.center(), 3.5, color);
            if clear.hovered {
                show_tooltip_for(ui, rect, "Clear");
            }
            clears |= clear.clicked;
        }
        if clears {
            self.text.clear();
        }
        field
    }
}

/// The title of a group of rows in a section: small capitals, and a line behind them. It is
/// the only heading there is below the bar of a section, so that nothing has to be bold.
pub struct SectionTitle<'a> {
    text: &'a str,
    is_first: bool,
    max_width: f32,
    note: Option<&'a str>,
}

impl<'a> SectionTitle<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            is_first: false,
            max_width: f32::INFINITY,
            note: None,
        }
    }

    /// Nothing is above it that it has to keep away from.
    pub fn first(mut self) -> Self {
        self.is_first = true;
        self
    }

    /// Stop the rule near the fields when the form is wider than its contents.
    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = width;
        self
    }

    /// Behind the title, as it is written: how many there are, or what they are for.
    pub fn note(mut self, note: &'a str) -> Self {
        self.note = Some(note);
        self
    }

    pub fn show(self, ui: &mut Ui) -> Rect {
        const HEIGHT: f32 = 18.0;
        const GAP: f32 = 6.0;
        let style = ui.style();
        let (font, color) = (style.fonts.small, style.palette.text_secondary);
        let above = if self.is_first { 0.0 } else { GAP };
        let width = ui.available_size().x.min(self.max_width);
        let rect = ui.allocate(Vec2::new(width, above + HEIGHT));
        let middle = rect.max.y - HEIGHT * 0.5;
        let mut left = rect.min.x;
        let mut write = |text: &str, family: FontFamily| {
            let room = (rect.max.x - left).max(0.0);
            let mut painter = ui.painter();
            let text = painter.elide_family(text, font, room, Elide::End, family);
            let size = painter.measure_text_family(&text, font, None, family);
            let at = Pos2::new(left, middle - size.y * 0.5);
            painter.text_family(at, &text, font, color, None, family);
            left += size.x + GAP;
        };
        write(&self.text.to_uppercase(), FontFamily::Mono);
        if let Some(note) = self.note {
            write(note, FontFamily::Ui);
        }
        let end = Pos2::new(rect.max.x, middle);
        if left < end.x {
            let (from, color) = (Pos2::new(left, middle), style.palette.stroke);
            ui.painter()
                .line_segment(from, end, style.metrics.border, color);
        }
        rect
    }
}

/// A shortcut as the caps of its keys: `Ctrl` `Shift` `P`.
pub struct KeyCaps<'a> {
    keys: &'a str,
    dim: bool,
}

const CAP_H: f32 = 18.0;
const CAP_PAD: f32 = 5.0;
const CAP_GAP: f32 = 3.0;

impl<'a> KeyCaps<'a> {
    /// `keys` with a `+` between them, as `Ctrl+Shift+P`.
    pub fn new(keys: &'a str) -> Self {
        Self { keys, dim: false }
    }

    /// For a second shortcut, or of what cannot be done now.
    pub fn dim(mut self, dim: bool) -> Self {
        self.dim = dim;
        self
    }

    fn caps(&self) -> Vec<&'a str> {
        // `Ctrl++` ends in the key itself.
        match self.keys.strip_suffix("++") {
            Some(rest) => rest.split('+').chain(["+"]).collect(),
            None if self.keys == "+" => vec!["+"],
            None => self.keys.split('+').filter(|key| !key.is_empty()).collect(),
        }
    }

    fn cap_width(ui: &mut Ui, key: &str) -> f32 {
        let font = ui.style().fonts.small;
        let text = ui
            .painter()
            .measure_text_family(key, font, None, FontFamily::Mono);
        (text.x + CAP_PAD * 2.0).max(CAP_H).ceil()
    }

    pub fn width(&self, ui: &mut Ui) -> f32 {
        let caps = self.caps();
        let gaps = caps.len().saturating_sub(1) as f32 * CAP_GAP;
        caps.iter().map(|key| Self::cap_width(ui, key)).sum::<f32>() + gaps
    }

    /// Takes their room in the layout.
    pub fn show(self, ui: &mut Ui) -> Rect {
        let width = self.width(ui);
        let rect = ui.allocate(Vec2::new(width, CAP_H));
        self.paint(ui, Pos2::new(rect.min.x, rect.center().y));
        rect
    }

    /// From `left` on, with their middle at its height.
    pub fn paint(self, ui: &mut Ui, left: Pos2) {
        let style = ui.style();
        let palette = style.palette;
        let font = style.fonts.small;
        let mut x = left.x;
        for key in self.caps() {
            let width = Self::cap_width(ui, key);
            let at = Pos2::new(x, (left.y - CAP_H * 0.5).round());
            let rect = Rect::from_min_size(at, Vec2::new(width, CAP_H));
            ui.painter()
                .rect_filled(rect, style.rounding.widget, palette.hover);
            let border = style.metrics.border;
            ui.painter()
                .rect_stroke(rect, style.rounding.widget, border, palette.stroke_strong);
            let mono = FontFamily::Mono;
            let size = ui.painter().measure_text_family(key, font, None, mono);
            let color = match self.dim {
                true => palette.text_secondary,
                false => palette.text,
            };
            let at = rect.center() - size * 0.5;
            ui.painter().text_family(at, key, font, color, None, mono);
            x += width + CAP_GAP;
        }
    }
}

/// What the mouse and the keys do in a view, in one line: the key as a cap,
/// and what it does.
///
/// ```ignore
/// HintStrip::new(&[("Drag", "Orbit"), ("F", "Frame")]).show_in(ui, strip);
/// ```
pub struct HintStrip<'a> {
    hints: &'a [(&'a str, &'a str)],
}

impl<'a> HintStrip<'a> {
    pub const HEIGHT: f32 = 26.0;

    /// Pairs of keys, as in [`KeyCaps`], and what they do. The most useful first: in a
    /// narrow view the last ones are left out. Without a key (`""`) there are only the words.
    pub fn new(hints: &'a [(&'a str, &'a str)]) -> Self {
        Self { hints }
    }

    /// How wide it is with all its hints.
    pub fn width(&self, ui: &mut Ui) -> f32 {
        let widths = self.hints.iter().map(|hint| Self::one(ui, hint));
        widths.sum::<f32>() + HINT_GAP * self.hints.len().saturating_sub(1) as f32
    }

    fn one(ui: &mut Ui, (keys, what): &(&str, &str)) -> f32 {
        let font = ui.style().fonts.body;
        Self::caps_width(ui, keys) + ui.painter().measure_text(what, font, None).x
    }

    /// With the gap to the words.
    fn caps_width(ui: &mut Ui, keys: &str) -> f32 {
        match keys {
            "" => 0.0,
            keys => KeyCaps::new(keys).width(ui) + 6.0,
        }
    }

    /// From the left of `rect`, in the middle of its height.
    pub fn show_in(self, ui: &mut Ui, rect: Rect) {
        let style = ui.style();
        let font = style.fonts.body;
        let y = rect.center().y;
        let mut x = rect.min.x;
        for hint in self.hints {
            let width = Self::one(ui, hint);
            if x + width > rect.max.x {
                break;
            }
            let caps_w = Self::caps_width(ui, hint.0);
            KeyCaps::new(hint.0).dim(true).paint(ui, Pos2::new(x, y));
            let line = ui.painter().measure_text(hint.1, font, None).y;
            let at = Pos2::new(x + caps_w, y - line * 0.5);
            let color = style.palette.text_secondary;
            ui.painter().text(at, hint.1, font, color, None);
            x += width + HINT_GAP;
        }
    }
}

/// Four times what is between a key and its words: one can see which belong together.
const HINT_GAP: f32 = 24.0;

/// What a panel says when there is nothing in it: what is missing, how to get it, and
/// a button for that if there is one.
pub struct EmptyState<'a> {
    title: Cow<'a, str>,
    /// What a script calls the title and the button.
    names: Option<[&'static str; 2]>,
    hint: &'a str,
    icon: Option<TextureId>,
    button: Option<Button>,
}

impl<'a> EmptyState<'a> {
    pub fn new(title: &'a str) -> Self {
        Self {
            title: Cow::Borrowed(title),
            names: None,
            hint: "",
            icon: None,
            button: None,
        }
    }

    /// For a search without a result, with a button that clears it: [`show`](Self::show)
    /// returns whether to do so.
    pub fn nothing_matches(text: &str) -> Self {
        const MOST: usize = 40;
        let text = text.trim();
        let mut shown: String = text.chars().take(MOST).collect();
        if shown.len() < text.len() {
            shown.push('\u{2026}');
        }
        let mut state = Self::new("").button(Button::new("Clear Search"));
        state.title = Cow::Owned(format!("Nothing matches \u{201C}{shown}\u{201D}"));
        state.names = Some(["nothing_found", "clear_search"]);
        state
    }

    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }

    pub fn icon(mut self, icon: Option<TextureId>) -> Self {
        self.icon = icon;
        self
    }

    pub fn button(mut self, button: Button) -> Self {
        self.button = Some(button);
        self
    }

    /// In the middle of `rect`. Returns whether its button was clicked.
    pub fn show(self, ui: &mut Ui, rect: Rect) -> bool {
        const ICON: f32 = 32.0;
        let style = ui.style();
        let palette = style.palette;
        let font = style.fonts.body;
        let medium = FontFamily::Medium;
        let room = (rect.width() - 24.0).clamp(40.0, 360.0);
        let title = ui
            .painter()
            .measure_text_family(&self.title, font, Some(room), medium);
        let hint = match self.hint {
            "" => Vec2::ZERO,
            hint => ui.painter().measure_text(hint, font, Some(room)),
        };
        let button = self.button.as_ref().map(|button| button.desired_size(ui));
        let icon_h = if self.icon.is_some() {
            ICON + 10.0
        } else {
            0.0
        };
        let hint_h = if hint.y > 0.0 { hint.y + 4.0 } else { 0.0 };
        let button_h = button.map_or(0.0, |size| size.y + 12.0);
        let height = icon_h + title.y + hint_h + button_h;
        let middle = rect.center().x;
        let mut y = (rect.center().y - height * 0.5).max(rect.min.y + 8.0);
        if let Some(icon) = self.icon {
            let center = Pos2::new(middle, y + ICON * 0.5);
            let place = ui.ctx().snap_square(center, ICON);
            ui.painter()
                .image(place, icon, palette.text_secondary.with_alpha(0.7));
            y += icon_h;
        }
        let at = Pos2::new(middle - title.x * 0.5, y);
        ui.painter()
            .text_family(at, &self.title, font, palette.text, Some(room), medium);
        if let Some([name, _]) = self.names {
            let id = ui.alloc_id("empty title");
            ui.name_next(name);
            ui.record(
                id,
                WidgetKind::Label,
                &self.title,
                Rect::from_min_size(at, title),
            );
        }
        y += title.y;
        if hint_h > 0.0 {
            let at = Pos2::new(middle - hint.x * 0.5, y + 4.0);
            ui.painter()
                .text(at, self.hint, font, palette.text_secondary, Some(room));
            y += hint_h;
        }
        let (Some(button), Some(size)) = (self.button, button) else {
            return false;
        };
        let at = Pos2::new(middle - size.x * 0.5, y + 12.0);
        if let Some([_, name]) = self.names {
            ui.name_next(name);
        }
        button.at(Rect::from_min_size(at, size)).show(ui).clicked
    }
}

/// The buttons at the end of a dialog, at the right: Cancel, and last the one that does
/// what the title says. One that is neither, such as Discard, can be at the left.
#[derive(Default)]
pub struct ButtonBar {
    left: Vec<Button>,
    note: String,
    right: Vec<Button>,
}

impl ButtonBar {
    pub fn new() -> Self {
        Self::default()
    }

    /// Away from the others.
    pub fn left(mut self, button: Button) -> Self {
        self.left.push(button);
        self
    }

    /// Gray words right before the buttons at the right: what comes of the first of them.
    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    /// From left to right.
    pub fn right(mut self, button: Button) -> Self {
        self.right.push(button);
        self
    }

    /// Returns which one was clicked: those at the left come first.
    pub fn show(self, ui: &mut Ui) -> Option<usize> {
        const LEAST: f32 = 84.0;
        const GAP: f32 = 8.0;
        let height = ui.style().metrics.control_height + 2.0;
        let row = ui.allocate(Vec2::new(ui.available_size().x, height));
        let id: Id = ui.alloc_id("button bar");
        let size_of = |ui: &mut Ui, button: &Button| {
            Vec2::new(button.desired_size(ui).x.max(LEAST).ceil(), height)
        };
        let rights: Vec<Vec2> = self
            .right
            .iter()
            .map(|button| size_of(ui, button))
            .collect();
        let lefts: Vec<Vec2> = self.left.iter().map(|button| size_of(ui, button)).collect();
        let wide = rights.iter().map(|size| size.x).sum::<f32>();
        let wide = wide + GAP * rights.len().saturating_sub(1) as f32;
        let count = self.left.len();
        if !self.note.is_empty() {
            let style = ui.style();
            let (font, color) = (style.fonts.body, style.palette.text_secondary);
            let from = lefts.iter().map(|size| size.x + GAP).sum::<f32>();
            let room = row.width() - wide - GAP - from;
            let shown = ui.painter().elide(&self.note, font, room, Elide::End);
            let size = ui.painter().measure_text(&shown, font, None);
            let at = Pos2::new(
                row.max.x - wide - GAP - size.x,
                row.center().y - size.y * 0.5,
            );
            ui.painter().text(at, &shown, font, color, None);
            ui.name_next("note");
            let area = Rect::from_min_size(at, size);
            ui.record(id.with("note"), WidgetKind::Label, &self.note, area);
        }
        let mut clicked = None;
        ui.run_at(row, Direction::LeftToRight, id, NO_ROOM, |ui| {
            let mut x = row.min.x;
            let buttons = self.left.into_iter().chain(self.right);
            for (at, (button, size)) in buttons.zip(lefts.into_iter().chain(rights)).enumerate() {
                if at == count {
                    x = row.max.x - wide;
                }
                let rect = Rect::from_min_size(Pos2::new(x, row.min.y), size);
                if button.at(rect).show(ui).clicked {
                    clicked = Some(at);
                }
                x += size.x + GAP;
            }
        });
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_marks_the_letters_it_is_for() {
        assert_eq!(find_letters("Load radius", "RA"), Some(5..7));
        assert_eq!(find_letters("Gr\u{f6}\u{df}e", "\u{df}e"), Some(4..7));
        assert_eq!(find_letters("Load radius", "vsync"), None);
        assert_eq!(find_letters("Load radius", " "), None);
    }

    #[test]
    fn a_plus_is_a_key_too() {
        let caps = |keys| KeyCaps::new(keys).caps();
        assert_eq!(caps("Ctrl+Shift+P"), ["Ctrl", "Shift", "P"]);
        assert_eq!(caps("Ctrl++"), ["Ctrl", "+"]);
        assert_eq!(caps("+"), ["+"]);
        assert_eq!(caps("F5"), ["F5"]);
    }
}
