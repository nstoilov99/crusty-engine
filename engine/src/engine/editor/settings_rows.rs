//! The rows of a settings window: each says once what it is called, and the search, the marks
//! in the list of the pages and the way back come from that.
//!
//! A page is a function that names all its rows in every frame. Only those that are in view
//! draw; of the others the window learns that they are there, and whether they are changed.

use std::ops::RangeInclusive;

use crusty_gui::context::Ui;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::widgets::{
    format_number, show_tooltip_for, unit_suffix, Button, Checkbox, ComboBox, DragValue, FormRow,
    Label, SectionTitle, SelectableValue, TextEdit,
};

use super::widgets::segmented_control;

pub(super) const LABEL_W: f32 = 190.0;
/// All fields have the same width.
pub(super) const FIELD_W: f32 = 260.0;
/// Between two rows.
pub(super) const GAP: f32 = 4.0;

/// What a row is called, and what it is for.
pub(super) type Words<'a> = [&'a str; 2];

/// A number that has a range.
pub(super) struct Span {
    pub range: RangeInclusive<f32>,
    pub unit: &'static str,
    /// So many digits after the point at most.
    pub decimals: usize,
}

pub(super) struct Rows<'a> {
    query: String,
    pages: &'a [&'a str],
    selected: usize,
    /// The page whose rows are named now.
    at: usize,
    /// The title above the next rows, and whether it is there yet.
    title: String,
    has_title: bool,
    is_first: bool,
    /// Why the next rows do nothing.
    idle: Option<&'static str>,
    /// Whether the row before is in view.
    was_shown: bool,
    goes_back_to: &'static str,
    /// Of each page, how many rows the search found.
    pub found: Vec<usize>,
    /// Of each page, whether a row of it has a way back.
    pub changed: Vec<bool>,
    /// The page that a row of the search leads to.
    pub opened: Option<usize>,
}

impl<'a> Rows<'a> {
    pub fn new(
        query: &str,
        pages: &'a [&'a str],
        selected: usize,
        goes_back_to: &'static str,
    ) -> Self {
        Self {
            query: query.trim().to_lowercase(),
            pages,
            selected,
            at: 0,
            title: String::new(),
            has_title: false,
            is_first: true,
            idle: None,
            was_shown: false,
            goes_back_to,
            found: vec![0; pages.len()],
            changed: vec![false; pages.len()],
            opened: None,
        }
    }

    /// The rows from here on are of this page.
    pub fn page(&mut self, at: usize) {
        self.at = at;
        self.title.clear();
        self.idle = None;
    }

    pub fn pages(&self) -> &'a [&'a str] {
        self.pages
    }

    /// The page whose rows are named now.
    pub fn current(&self) -> usize {
        self.at
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn is_searching(&self) -> bool {
        !self.query.is_empty()
    }

    /// Whether the page is the one in view, and no search is.
    pub fn is_page_shown(&self) -> bool {
        !self.is_searching() && self.at == self.selected
    }

    /// The title of the rows from here on, which is there if one of them is.
    pub fn section(&mut self, title: &str) {
        self.has_title = false;
        let page = self.pages[self.at];
        self.title = match self.is_searching() && title != page {
            true => format!("{page} \u{b7} {title}"),
            false => title.into(),
        };
    }

    /// The rows from here on do nothing now if there is a reason. They are only in the way
    /// then, but a search says why.
    pub fn idle(&mut self, why: Option<&'static str>) {
        self.idle = why;
    }

    /// Whether the search is for one of these, or for the title above. That has to have a word
    /// that starts so: a few letters are in too many of them, and each brings all its rows.
    pub fn finds(&self, words: &[&str]) -> bool {
        let has = |text: &str| text.to_lowercase().contains(&self.query);
        let starts = |text: &str| {
            let text = text.to_lowercase();
            text.match_indices(&self.query)
                .any(|(at, _)| !text[..at].ends_with(char::is_alphanumeric))
        };
        starts(&self.title) || starts(self.pages[self.at]) || words.iter().any(|it| has(it))
    }

    /// Whether something that these words are for draws now. If so, the title is above it.
    pub fn shows(&mut self, ui: &mut Ui, words: &[&str]) -> bool {
        let shows = match self.is_searching() {
            true => self.finds(words),
            false => self.at == self.selected && self.idle.is_none(),
        };
        self.was_shown = shows;
        if shows {
            self.found[self.at] += 1;
            if !self.title.is_empty() && !std::mem::replace(&mut self.has_title, true) {
                let title = self.title.clone();
                self.title(ui, &title);
                ui.add_space(GAP);
            }
        }
        shows
    }

    /// A title in the list, with a line above it if something is there.
    pub fn title(&mut self, ui: &mut Ui, title: &str) {
        let bar = SectionTitle::new(title);
        match std::mem::take(&mut self.is_first) {
            true => bar.first().show(ui),
            false => bar.show(ui),
        };
    }

    /// Returns whether the user wants to go back to `default`, which is asked for if the value
    /// is another.
    pub fn row(
        &mut self,
        ui: &mut Ui,
        words: Words,
        is_changed: bool,
        default: impl FnOnce() -> String,
        field: impl FnOnce(&mut Ui),
    ) -> bool {
        self.changed[self.at] |= is_changed;
        if !self.shows(ui, &words) {
            return false;
        }
        let [label, help] = words;
        let idle = self.idle;
        let row = FormRow::new(label)
            .help(help)
            .label_width(LABEL_W)
            .max_field(FIELD_W)
            .goes_back_to(self.goes_back_to)
            .reset((is_changed && idle.is_none()).then(default))
            .show(ui, |ui| match idle {
                None => field(ui),
                Some(why) => {
                    let dim = ui.style().palette.text_secondary;
                    Label::new(why).color(dim).wrap(false).show(ui);
                }
            });
        ui.add_space(GAP);
        row.reset
    }

    pub fn check(&mut self, ui: &mut Ui, words: Words, value: &mut bool, default: bool) {
        let say = || if default { "on" } else { "off" }.into();
        let back = self.row(ui, words, *value != default, say, |ui| {
            Checkbox::new(value, "").show(ui);
        });
        if back {
            *value = default;
        }
    }

    pub fn text(&mut self, ui: &mut Ui, words: Words, value: &mut String, default: &str) {
        let say = || default.into();
        let back = self.row(ui, words, value != default, say, |ui| {
            let width = ui.available_size().x;
            TextEdit::new(value).width(width).show(ui);
        });
        if back {
            *value = default.into();
        }
    }

    pub fn number(&mut self, ui: &mut Ui, words: Words, value: &mut f32, default: f32, span: Span) {
        let say = || span.words(default);
        let back = self.row(ui, words, *value != default, say, |ui| {
            number(ui, value, &span);
        });
        if back {
            *value = default;
        }
    }

    pub fn count<T>(
        &mut self,
        ui: &mut Ui,
        words: Words,
        value: &mut T,
        default: T,
        range: RangeInclusive<i32>,
        unit: &str,
    ) where
        T: Copy + PartialEq + std::fmt::Display + TryFrom<i32> + TryInto<i32>,
    {
        let say = || format!("{default}{}", unit_suffix(unit));
        let back = self.row(ui, words, *value != default, say, |ui| {
            let width = ui.available_size().x;
            let limits = format!("From {} to {}", range.start(), range.end());
            // A file can have one that is out of the range.
            let mut now = (*value).try_into().unwrap_or(*range.end());
            let steps = f64::from(range.end() - range.start()) / f64::from(width);
            let field = DragValue::int(&mut now, range)
                .speed(steps.clamp(0.05, 10.0))
                .unit(unit)
                .range_line(false)
                .width(width)
                .show_full(ui);
            if field.response.hovered {
                show_tooltip_for(ui, field.response.rect, &limits);
            }
            if let (true, Ok(now)) = (field.changed, now.try_into()) {
                *value = now;
            }
        });
        if back {
            *value = default;
        }
    }

    /// Something of a page that has more than rows: only a search shows it, with the way to
    /// its page. Returns whether the user goes there.
    pub fn link(&mut self, ui: &mut Ui, words: Words, does: &str) -> bool {
        if !self.is_searching() {
            return false;
        }
        let mut is_wanted = false;
        self.row(ui, words, false, String::new, |ui| {
            is_wanted = Button::new(does).show(ui).clicked;
        });
        if is_wanted {
            self.opened = Some(self.at);
        }
        is_wanted
    }

    /// One of a few: side by side if there is room for all of them, or else in a list.
    pub fn choice<T: Copy + PartialEq>(
        &mut self,
        ui: &mut Ui,
        words: Words,
        value: &mut T,
        default: T,
        options: &[T],
        label: impl Fn(T) -> &'static str,
    ) {
        let say = || label(default).into();
        // Two sections can have a row of the same name.
        let id = format!("{} {}", self.title, words[0]);
        let back = self.row(ui, words, *value != default, say, |ui| {
            choice(ui, &id, value, options, &label);
        });
        if back {
            *value = default;
        }
    }

    /// A line under the field of the row before: what follows from its value, or what is wrong
    /// with it.
    pub fn note(&self, ui: &mut Ui, text: &str, is_warning: bool) {
        if self.was_shown {
            note(ui, text, is_warning);
        }
    }

    /// Nothing is called what the search is for.
    pub fn found_nothing(&self) -> bool {
        self.is_searching() && self.found.iter().all(|found| *found == 0)
    }
}

impl Span {
    /// The number as its field shows it.
    pub fn words(&self, number: f32) -> String {
        let number = format_number(number, 0, self.decimals);
        format!("{number}{}", unit_suffix(self.unit))
    }
}

/// The field of a number: a line at its bottom shows where it is in its range, and follows a
/// drag.
pub(super) fn number(ui: &mut Ui, value: &mut f32, span: &Span) {
    let width = ui.available_size().x;
    let (from, to) = (*span.range.start(), *span.range.end());
    let field = DragValue::new(value)
        .speed(f64::from(to - from) / f64::from(width))
        .range(span.range.clone())
        .decimals(span.decimals)
        .min_decimals(span.decimals.min(1))
        .unit(span.unit)
        .range_line(true)
        .width(width)
        .show(ui);
    if field.hovered {
        let [from, to] = [from, to].map(|it| span.words(it));
        show_tooltip_for(ui, field.rect, &format!("From {from} to {to}"));
    }
}

/// See [`Rows::choice`]. The value can be none of the options.
pub(super) fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    value: &mut T,
    options: &[T],
    label: impl Fn(T) -> &'static str,
) {
    let style = ui.style();
    let labels: Vec<_> = options.iter().map(|it| label(*it)).collect();
    let room = ui.available_size().x;
    let widths = labels
        .iter()
        .map(|it| ui.painter().measure_text(it, style.fonts.body, None).x);
    let widest = widths.fold(0.0, f32::max) + 12.0;
    let height = style.metrics.control_height;
    if widest * labels.len() as f32 <= room {
        let rect = Rect::from_min_size(ui.cursor(), Vec2::new(room, height));
        let active = options.iter().position(|it| it == value);
        let active = active.unwrap_or(usize::MAX);
        if let Some(at) = segmented_control(ui, id, rect, &labels, active, true) {
            *value = options[at];
        }
        ui.allocate(rect.size());
        return;
    }
    ComboBox::new(id)
        .selected_text(label(*value))
        .width(room)
        .show_ui(ui, |ui| {
            for option in options {
                SelectableValue::new(value, *option, label(*option)).show(ui);
            }
        });
}

fn note(ui: &mut Ui, text: &str, is_warning: bool) {
    let style = ui.style();
    let color = match is_warning {
        true => super::theme::Palette::invariant_status().warning,
        false => style.palette.text_secondary,
    };
    let start = ui.cursor();
    let width = (ui.available_size().x - LABEL_W).max(0.0);
    let size = ui
        .painter()
        .measure_text(text, style.fonts.body, Some(width));
    let at = Pos2::new(start.x + LABEL_W, start.y);
    ui.painter()
        .text(at, text, style.fonts.body, color, Some(width));
    ui.allocate(Vec2::new(width + LABEL_W, size.y));
    ui.add_space(GAP * 2.0);
}
