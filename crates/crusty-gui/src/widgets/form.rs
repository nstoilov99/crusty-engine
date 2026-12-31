//! The parts that every panel has: a row with a label and a field, a search, the
//! title of a section, key caps, what an empty list says, and the buttons at the end
//! of a dialog. They give all panels one grid, so use them instead of placing text and
//! fields by hand.

use super::{Button, TextEdit, paint_cross, show_tooltip_for};
use crate::context::{Direction, Ui, UiOptions};
use crate::id::Id;
use crate::math::{Pos2, Rect, Vec2};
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
}

const NO_ROOM: UiOptions = UiOptions {
    padding: Vec2::ZERO,
    spacing: 0.0,
};

/// At the end of a row, for the way back.
const END_W: f32 = 24.0;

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
    name: &'a str,
    has_end: bool,
    enabled: bool,
}

pub struct FormRowOutput<R> {
    /// What the field returned.
    pub inner: R,
    /// The user wants the default back.
    pub reset: bool,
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
            name: label,
            has_end: true,
            enabled: true,
        }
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

    /// `field` draws in the column of the fields, where `ui.available_size().x` is its
    /// width, and everything in it is in the middle of the row.
    pub fn show<R>(self, ui: &mut Ui, field: impl FnOnce(&mut Ui) -> R) -> FormRowOutput<R> {
        let style = ui.style();
        let palette = style.palette;
        let control = style.metrics.control_height;
        let height = self.height.unwrap_or(control);
        let id = ui.alloc_id(("form row", self.label));
        let start = ui.cursor();
        let width = ui.available_size().x;
        let row = Rect::from_min_size(start, Vec2::new(width, height));
        let label_w = self.label_w.unwrap_or_else(|| label_width(width));

        // The label is in line with the first field, however many are below it.
        let room = (label_w - self.indent - 8.0).max(0.0);
        let label = Rect::from_min_size(
            start + Vec2::new(self.indent, 0.0),
            Vec2::new(room, control),
        );
        let shown = ui
            .painter()
            .elide(self.label, style.fonts.body, room, Elide::End);
        let line = ui.painter().measure_text(&shown, style.fonts.body, None).y;
        let color = match (self.enabled, self.reset.is_some()) {
            (false, _) => palette.text_disabled,
            (true, true) => palette.text,
            (true, false) => palette.text_secondary,
        };
        let at = Pos2::new(label.min.x, label.center().y - line * 0.5);
        ui.painter().text(at, &shown, style.fonts.body, color, None);
        let tip = match (shown == self.label, self.help.is_empty()) {
            (true, _) => self.help.to_string(),
            (false, true) => self.label.to_string(),
            (false, false) => format!("{}\n{}", self.label, self.help),
        };
        if !tip.is_empty() && ui.contains_pointer(label) {
            show_tooltip_for(ui, label, &tip);
        }

        let end = if self.has_end { END_W } else { 0.0 };
        let field_w = (width - label_w - end).max(0.0);
        let field_w = self.field_w.map_or(field_w, |most| field_w.min(most));
        let place = Rect::from_min_size(
            Pos2::new(start.x + label_w, start.y),
            Vec2::new(field_w, height),
        );
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: 6.0,
        };
        let (inner, _) = ui.run_at(place, Direction::LeftToRight, id, options, |ui| {
            ui.named_field(self.name, |ui| ui.row(height, field))
        });

        let mut reset = false;
        if let (true, Some(default)) = (self.has_end, &self.reset) {
            let at = Pos2::new(place.max.x + 4.0, start.y + 2.0);
            let rect = Rect::from_min_size(at, Vec2::splat(control - 4.0));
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
        FormRowOutput {
            inner,
            reset,
            rect: row,
        }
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
        }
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

/// The title of a group of rows, with a thin line above it that keeps it apart from the
/// group before.
pub struct SectionTitle<'a> {
    text: &'a str,
    is_first: bool,
    note: Option<&'a str>,
}

impl<'a> SectionTitle<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            is_first: false,
            note: None,
        }
    }

    /// Nothing is above it, so it has no line.
    pub fn first(mut self) -> Self {
        self.is_first = true;
        self
    }

    /// Quieter, behind the title: how many there are, or what they are for.
    pub fn note(mut self, note: &'a str) -> Self {
        self.note = Some(note);
        self
    }

    pub fn show(self, ui: &mut Ui) -> Rect {
        let style = ui.style();
        let above = if self.is_first { 0.0 } else { 12.0 };
        let width = ui.available_size().x;
        let rect = ui.allocate(Vec2::new(width, above + style.metrics.control_height));
        if !self.is_first {
            let line = Pos2::new(rect.min.x, rect.min.y + 6.0);
            let line = Rect::from_min_size(line, Vec2::new(width, style.metrics.border));
            ui.painter().rect_filled(line, 0.0, style.palette.stroke);
        }
        let medium = FontFamily::Medium;
        let font = style.fonts.body;
        let size = ui
            .painter()
            .measure_text_family(self.text, font, None, medium);
        let y = rect.min.y + above + (style.metrics.control_height - size.y) * 0.5;
        let at = Pos2::new(rect.min.x, y);
        ui.painter()
            .text_family(at, self.text, font, style.palette.text, None, medium);
        if let Some(note) = self.note {
            let at = Pos2::new(rect.min.x + size.x + 8.0, y);
            let color = style.palette.text_secondary;
            let room = (rect.max.x - at.x).max(0.0);
            let shown = ui.painter().elide(note, font, room, Elide::End);
            ui.painter().text(at, &shown, font, color, None);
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

/// What a panel says when there is nothing in it: what is missing, how to get it, and
/// a button for that if there is one.
pub struct EmptyState<'a> {
    title: &'a str,
    hint: &'a str,
    icon: Option<TextureId>,
    button: Option<Button>,
}

impl<'a> EmptyState<'a> {
    pub fn new(title: &'a str) -> Self {
        Self {
            title,
            hint: "",
            icon: None,
            button: None,
        }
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
            .measure_text_family(self.title, font, Some(room), medium);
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
            .text_family(at, self.title, font, palette.text, Some(room), medium);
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
        button.at(Rect::from_min_size(at, size)).show(ui).clicked
    }
}

/// The buttons at the end of a dialog, at the right: Cancel, and last the one that does
/// what the title says. One that is neither, such as Discard, can be at the left.
#[derive(Default)]
pub struct ButtonBar {
    left: Vec<Button>,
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
    fn a_plus_is_a_key_too() {
        let caps = |keys| KeyCaps::new(keys).caps();
        assert_eq!(caps("Ctrl+Shift+P"), ["Ctrl", "Shift", "P"]);
        assert_eq!(caps("Ctrl++"), ["Ctrl", "+"]);
        assert_eq!(caps("+"), ["+"]);
        assert_eq!(caps("F5"), ["F5"]);
    }
}
