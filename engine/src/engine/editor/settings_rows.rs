//! The rows of a settings window: each says once what it is called, and the search, the marks
//! in the list of the pages and the way back come from that.
//!
//! A page is a function that names all its rows in every frame. Only those that are in view
//! draw; of the others the window learns that they are there, and whether they are changed.

use std::ops::RangeInclusive;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::text::FontFamily;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    decimals_of, format_number, quantity, show_tooltip_for, with_unit_of, Button, Checkbox,
    ComboBox, DragValue, DragValueOutput, FormRow, Note, ReadSlot, SectionTitle, SelectableValue,
    TextEdit, RESET_BESIDE_W,
};
use game_shared::net::local::{LOCAL_HOST, LOCAL_MODULE};
use game_shared::net::protocol::ModuleAddr;

use super::field_errors::FieldError;
use super::widgets::SegmentedControl;

/// Keep the same field alignment inside and outside a fold.
pub(super) fn group_is_open(ui: &mut Ui, id: Id, name: &str, title: &str, initially: bool) -> bool {
    let style = ui.style();
    let row = ui.allocate(Vec2::new(
        ui.available_size().x,
        style.metrics.control_height,
    ));
    let first = ui.ctx().memory.get(id).is_none();
    ui.name_next(name);
    let (response, focused) = ui.interact_focusable(id, row);
    let memory = ui.ctx_mut().memory.get_or_default(id);
    if first {
        memory.bool_state = initially;
    }
    memory.bool_state ^= response.clicked;
    let open = memory.bool_state;
    if let Some(node) = ui.record(id, WidgetKind::Header, title, row) {
        node.checked = Some(open);
    }
    if response.hovered {
        ui.painter().hovered_row(row, style.rounding.widget, &style);
    }
    if focused {
        ui.painter().focus_ring(row, style.rounding.widget, &style);
    }
    super::pick_list::name_text(
        ui,
        row.min.x + 18.0,
        row,
        row.width() - 18.0,
        title,
        style.palette.text,
    );
    super::property_panel::chevron(
        ui,
        Pos2::new(row.min.x + 6.0, row.center().y),
        open,
        response.hovered,
    );
    open
}

pub(super) const LABEL_W: f32 = 190.0;
/// Room for the field, its range or a repair.
pub(super) const FIELD_W: f32 = 460.0;
/// Of a number, however long its range: the unit is at its end, and near.
pub(super) const NUMBER_W: f32 = 160.0;
/// Of a list, a path or a short text.
pub(super) const LIST_W: f32 = CHOICE_W;
pub(super) const CHOICE_W: f32 = 360.0;
const SECTION_W: f32 = LABEL_W + CHOICE_W + 32.0;
/// Between two rows.
pub(super) const GAP: f32 = 4.0;
/// A number with a longer range than this has no line for it, as in the Inspector.
const RANGE_LINE_MOST: f32 = 200.0;

/// What a row is called, and what it is for.
pub(super) type Words<'a> = [&'a str; 2];

/// A number that has a range.
pub(super) struct Span {
    pub range: RangeInclusive<f32>,
    pub unit: &'static str,
    /// So many digits after the point at most, if the unit does not say it: `decimals_of`.
    pub decimals: usize,
}

/// Why a search shows something: it is called so, or it is about it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Found {
    ByName,
    ByHelp,
}

/// Why rows do nothing now, and the row that changes that.
#[derive(Clone, Copy)]
pub(super) struct Idle {
    pub why: &'static str,
    /// The label of that row.
    pub row: &'static str,
    /// What the button says that leads there: `Show Wire Style`.
    pub shows: &'static str,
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
    idle: Option<Idle>,
    /// What the next row is set to, in words: one that does nothing shows it.
    value: String,
    /// Whether the row before is in view, and why if there is a search.
    was_shown: bool,
    found_by: Option<Found>,
    /// A search names all rows twice: first those draw that are called so, then those that
    /// are only about it.
    pass: Found,
    /// What is wrong with the value of the next row, and what the button says that solves it.
    problem: Option<(String, Option<String>)>,
    /// What a second button says that solves it in another way, and whether it was clicked.
    also: Option<&'static str>,
    is_also_fixed: bool,
    /// What cannot be saved, on all pages.
    errors: Vec<FieldError>,
    /// The field that a link leads to: it comes into view and takes the keyboard.
    goes_to: Option<String>,
    /// That button was clicked.
    is_fixed: bool,
    reset_to: &'static str,
    /// Of each page, how many rows the search found.
    pub found: Vec<usize>,
    /// Of each page, how many rows have a way back.
    pub changed: Vec<usize>,
    /// Of each page, what is wrong with a value in it.
    pub problems: Vec<Option<String>>,
    /// The user wants the other window of settings.
    pub opens_other: bool,
    pub invalid_entry: Option<String>,
    /// The page that a row of the search leads to.
    pub opened: Option<usize>,
    /// The row on it that is to take the keyboard.
    pub leads_to: Option<&'static str>,
}

impl<'a> Rows<'a> {
    pub fn new(query: &str, pages: &'a [&'a str], selected: usize, reset_to: &'static str) -> Self {
        Self {
            query: query.trim().to_lowercase(),
            pages,
            selected,
            at: 0,
            title: String::new(),
            has_title: false,
            is_first: true,
            idle: None,
            value: String::new(),
            was_shown: false,
            found_by: None,
            pass: Found::ByName,
            problem: None,
            also: None,
            is_also_fixed: false,
            errors: Vec::new(),
            goes_to: None,
            is_fixed: false,
            reset_to,
            found: vec![0; pages.len()],
            changed: vec![0; pages.len()],
            problems: vec![None; pages.len()],
            opens_other: false,
            invalid_entry: None,
            opened: None,
            leads_to: None,
        }
    }

    /// How often a page names its rows in a frame, with [`next_pass`](Self::next_pass)
    /// in between.
    pub fn passes(&self) -> usize {
        if self.is_searching() {
            2
        } else {
            1
        }
    }

    /// From here on the rows draw that the search finds by what they are for.
    pub fn next_pass(&mut self) {
        self.pass = Found::ByHelp;
        self.title.clear();
        self.idle = None;
    }

    /// Whether rows are named for the first time in this frame: what is counted is counted
    /// now.
    pub fn is_first_pass(&self) -> bool {
        self.pass == Found::ByName
    }

    /// The rows show which of them cannot be saved, and the way goes to the field `goes_to`.
    pub fn errors(mut self, errors: Vec<FieldError>, goes_to: Option<String>) -> Self {
        (self.errors, self.goes_to) = (errors, goes_to);
        self
    }

    /// Why page `at` has the icon of a warning in the list: first what cannot be saved.
    pub fn problem_of(&self, at: usize) -> Option<&str> {
        let error = self.errors.iter().find(|error| error.page == at);
        let error = error.map(|error| &*error.why);
        error.or(self.problems[at].as_deref())
    }

    pub fn blocked(&self, page: usize) -> bool {
        self.errors.iter().any(|error| error.page == page)
    }

    /// What the search is for.
    pub fn query(&self) -> &str {
        &self.query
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
    pub fn idle(&mut self, why: Option<Idle>) {
        self.idle = why;
    }

    /// How the search finds something with this name and these words about it: by any letters
    /// of the name, or by how a word begins in the others and in the title above. A few letters
    /// are in too many of them, and nobody sees why they were found.
    pub fn finds(&self, name: &str, about: &[&str]) -> Option<Found> {
        let begins = |text: &str| {
            let text = text.to_lowercase();
            let mut found = text.match_indices(&self.query);
            found.any(|(at, _)| !text[..at].ends_with(char::is_alphanumeric))
        };
        let is_named = name.to_lowercase().contains(&self.query);
        if is_named || begins(&self.title) || begins(self.pages[self.at]) {
            return Some(Found::ByName);
        }
        let is_about = about.iter().any(|it| begins(it));
        is_about.then_some(Found::ByHelp)
    }

    /// Whether something with this name draws now. If so, the title is above it.
    pub fn shows(&mut self, ui: &mut Ui, name: &str, about: &[&str]) -> bool {
        let is_searching = self.is_searching();
        self.found_by = is_searching.then(|| self.finds(name, about)).flatten();
        let shows = match is_searching {
            true => self.found_by == Some(self.pass),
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
        // Keep the heading with its first field at the bottom of the viewport.
        if ui.cursor().y + 2.0 * ui.style().metrics.control_height > ui.clip_rect().max.y {
            ui.add_space(if std::mem::take(&mut self.is_first) {
                18.0
            } else {
                24.0
            });
            return;
        }
        let bar = SectionTitle::new(title).max_width(SECTION_W);
        let bar = match self.pass {
            Found::ByName => bar,
            Found::ByHelp => bar.note("in an explanation"),
        };
        match std::mem::take(&mut self.is_first) {
            true => bar.first().show(ui),
            false => bar.show(ui),
        };
    }

    /// What a button says that solves the [`error`](Self::errors) of the next row, if it has
    /// one: then [`is_fixed`](Self::is_fixed) says whether it was clicked.
    pub fn solved_by(&mut self, fix: String) {
        self.problem = Some((String::new(), Some(fix)));
    }

    /// The next row has a value that looks wrong and can still be saved, and why. `fix` is what a button says that solves it:
    /// then [`is_fixed`](Self::is_fixed) says whether it was clicked.
    pub fn problem(&mut self, why: Option<impl Into<String>>, fix: Option<String>) {
        self.problem = why.map(|why| (why.into(), fix));
    }

    /// Whether the user wants the [`problem`](Self::problem) of the row before solved.
    pub fn is_fixed(&self) -> bool {
        self.is_fixed
    }

    /// The [`problem`](Self::problem) of the next row has a second answer, which this button
    /// gives: then [`is_also_fixed`](Self::is_also_fixed) says whether it was clicked.
    pub fn also_solved_by(&mut self, fix: Option<&'static str>) {
        self.also = fix;
    }

    pub fn is_also_fixed(&self) -> bool {
        self.is_also_fixed
    }

    /// Returns whether the user wants to go back to `default`, which is asked for if the value
    /// is another.
    pub fn row(
        &mut self,
        ui: &mut Ui,
        words: Words,
        is_changed: bool,
        default: impl FnOnce() -> String,
        field: impl FnOnce(&mut Ui) -> bool,
    ) -> bool {
        (self.is_fixed, self.is_also_fixed) = (false, false);
        let also = self.also.take();
        let value = std::mem::take(&mut self.value);
        let [label, help] = words;
        let is_here = |error: &&FieldError| error.page == self.at && error.field == label;
        let error = self.errors.iter().find(is_here).map(|it| it.why.clone());
        let (advice, fix) = self.problem.take().unwrap_or_default();
        let blocks = error.is_some();
        let why = error.unwrap_or(advice);
        let problem = (!why.is_empty() && self.idle.is_none()).then_some((why, fix));
        if let Some((why, _)) = &problem {
            self.problems[self.at] = Some(why.clone());
        }
        if !self.shows(ui, label, &[help]) {
            if self.is_first_pass() {
                self.changed[self.at] += usize::from(is_changed);
            }
            return false;
        }
        let idle = self.idle;
        let (why, fix) = problem.unzip();
        let goes_here = self.goes_to.take_if(|to| *to == label).is_some();
        let mut leads = false;
        highlight_target(ui, label, goes_here);
        let script = match label {
            "Online game" => "Connect at the start",
            "Play in editor" => "Play as",
            "Loading time per frame" => "Streaming budget",
            _ => label,
        };
        let row = FormRow::new(label)
            .name(script)
            .help(help)
            .mark(&self.query)
            .note(why.as_deref().map(|why| {
                Note::new(why)
                    .warning()
                    .blocking(blocks)
                    .button(fix.as_ref().and_then(|fix| fix.as_deref()))
                    .also(also)
            }))
            .label_width(LABEL_W)
            .max_field(FIELD_W)
            .reset_to(self.reset_to)
            .resets_beside()
            .show_with_reset(ui, |ui| {
                let changed = match idle {
                    None if goes_here => ui.focus_first(field),
                    None => field(ui),
                    // What it is set to, to read, and the way to the row that brings it to life.
                    Some(idle) => {
                        if !value.is_empty() {
                            ReadSlot::new(&value).width(NUMBER_W).show(ui);
                        }
                        ui.name_next("show");
                        leads = Button::new(idle.shows).show(ui).clicked;
                        is_changed
                    }
                };
                (changed, (changed && idle.is_none()).then(default))
            });
        if row.inner && !row.reset && (self.is_first_pass() || !is_changed) {
            self.changed[self.at] += 1;
        } else if !self.is_first_pass() && is_changed && (!row.inner || row.reset) {
            self.changed[self.at] -= 1;
        }
        if row.invalid_entry {
            self.invalid_entry = Some(label.to_owned());
        }
        if leads {
            self.opened = Some(self.at);
            self.leads_to = idle.map(|idle| idle.row);
        }
        if goes_here {
            // With the line that says what is wrong.
            ui.scroll_to(row.rect.expand(row.rect.height()));
        }
        ui.add_space(GAP);
        (self.is_fixed, self.is_also_fixed) = (row.fix, row.also_fix);
        // The label does not have what the search is for: here is where it is.
        if self.found_by == Some(Found::ByHelp) {
            under_field(ui, Note::new(help).mark(&self.query));
        }
        if let Some(idle) = idle {
            under_field(ui, Note::new(idle.why));
        }
        row.reset
    }

    pub fn check(&mut self, ui: &mut Ui, words: Words, value: &mut bool, default: bool) {
        let say = || if default { "on" } else { "off" }.into();
        self.value = if *value { "On" } else { "Off" }.into();
        let back = self.row(ui, words, *value != default, say, |ui| {
            let start = ui.cursor() - Vec2::new(LABEL_W, 0.0);
            Checkbox::new(value, "").show(ui);
            label_toggles(ui, start, (LABEL_W, words[0]), value);
            *value != default
        });
        if back {
            *value = default;
        }
    }

    /// A short text, such as a name.
    pub fn text(&mut self, ui: &mut Ui, words: Words, value: &mut String, default: &str) {
        let say = || default.into();
        self.value.clone_from(value);
        let back = self.row(ui, words, value != default, say, |ui| {
            let width = ui.available_size().x.min(CHOICE_W);
            let field = TextEdit::new(value).width(width).show(ui);
            // The edge of a warning goes around the field, which is shorter than its room.
            ui.mark_row_field(field.rect);
            *value != default
        });
        if back {
            *value = default.into();
        }
    }

    pub fn number(&mut self, ui: &mut Ui, words: Words, value: &mut f32, default: f32, span: Span) {
        let say = || span.words(default);
        self.value = span.words(*value);
        let is_changed = *value != default;
        let back = self.row(ui, words, is_changed, say, |ui| {
            number(ui, value, &span, is_changed, default, None);
            *value != default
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
        let say = || with_unit_of(&default.to_string(), unit);
        self.value = with_unit_of(&value.to_string(), unit);
        let is_changed = *value != default;
        let back = self.row(ui, words, is_changed, say, |ui| {
            let width = ui.available_size().x.min(NUMBER_W);
            let limits = [range.start().to_string(), range.end().to_string()];
            // A file can have one that is out of the range.
            let mut now = (*value).try_into().unwrap_or(*range.end());
            let steps = f64::from(range.end() - range.start()) / f64::from(width);
            let suffix = if unit == "cells" && now == 1 {
                "cell"
            } else {
                unit
            };
            let field = DragValue::int(&mut now, range)
                .speed(steps.clamp(0.05, 10.0))
                .unit(suffix)
                .range_line(false)
                .width(width)
                .show_full(ui);
            limits_beside(ui, &field, &limits, unit, is_changed, Some(&say()));
            if let (true, Ok(now)) = (field.changed, now.try_into()) {
                *value = now;
            }
            *value != default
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
            false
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
        self.value = label(*value).into();
        let back = self.row(ui, words, *value != default, say, |ui| {
            let width = ui.available_size().x.min(CHOICE_W);
            choice_in(ui, &id, width, width.min(LIST_W), value, options, &label);
            *value != default
        });
        if back {
            *value = default;
        }
    }

    /// A line under the field of the row before: what it is for, or what follows from its
    /// value. For what is wrong with it there is [`problem`](Self::problem).
    pub fn note(&self, ui: &mut Ui, text: &str) {
        if self.was_shown && self.found_by != Some(Found::ByHelp) {
            note(ui, text);
        }
    }

    /// The same with a button that leads to the other window of settings.
    pub fn note_of_other(&mut self, ui: &mut Ui, text: &str, opens: &str) {
        if self.is_page_shown() {
            self.opens_other |= under_field(ui, Note::new(text).button(Some(opens)));
        }
    }

    /// Nothing is called what the search is for.
    pub fn found_nothing(&self) -> bool {
        self.is_searching() && self.found.iter().all(|found| *found == 0)
    }
}

impl Span {
    /// How many times as large.
    pub fn times(range: RangeInclusive<f32>) -> Self {
        Self {
            range,
            unit: "\u{d7}",
            decimals: 2,
        }
    }

    /// The number as its field shows it.
    pub fn words(&self, number: f32) -> String {
        match decimals_of(self.unit) {
            Some(_) => quantity(number, self.unit),
            None => with_unit_of(&format_number(number, 0, self.decimals), self.unit),
        }
    }
}

/// A click on the label of a row with a checkbox does the same as one on the box. The row
/// began at `start`; the label is its width and its text.
pub(super) fn label_toggles(ui: &mut Ui, start: Pos2, label: (f32, &str), value: &mut bool) {
    let (label_w, text) = label;
    let height = ui.style().metrics.control_height;
    // Not up to the box, whose own target is larger than it.
    let label = Rect::from_min_size(start, Vec2::new(label_w - 8.0, height));
    let id = ui.alloc_id("label of a checkbox");
    ui.name_next(&format!("{text} label"));
    if ui.interact(id, label).clicked {
        *value = !*value;
    }
}

/// Keep a jump visible after the first frame scrolls the field into view.
fn highlight_target(ui: &mut Ui, label: &str, goes_here: bool) {
    let id = ui.alloc_id(("settings jump", label));
    let now = ui.ctx().time();
    if goes_here {
        ui.ctx_mut().memory.data_insert(id, now + 2.0);
    }
    if let Some(&until) = ui.ctx().memory.data_get::<f64>(id) {
        if until > now {
            let style = ui.style();
            let size = Vec2::new(
                ui.available_size().x.min(SECTION_W),
                style.metrics.control_height,
            );
            let rect = Rect::from_min_size(ui.cursor(), size);
            ui.painter().rect_filled(
                rect.expand(2.0),
                style.rounding.widget,
                style.palette.selection_fill,
            );
            ui.ctx_mut()
                .request_repaint_after(std::time::Duration::from_secs_f64(until - now));
        } else {
            ui.ctx_mut().memory.data_remove::<f64>(id);
        }
    }
}

/// The field of a number: a line at its bottom shows where it is in its range, and follows a
/// drag. A row that `is_changed` has the way back after it.
pub(super) fn number(
    ui: &mut Ui,
    value: &mut f32,
    span: &Span,
    is_changed: bool,
    default: f32,
    step: Option<&mut bool>,
) {
    let width = ui.available_size().x.min(NUMBER_W);
    let (from, to) = (*span.range.start(), *span.range.end());
    let is_step = step.is_some();
    let quiet = if let Some(on) = step {
        ui.set_spacing(0.0);
        Checkbox::new(on, "").show(ui);
        ui.add_space((8.0 - ui.style().spacing.box_label_gap).max(0.0));
        ui.name_next("value");
        !*on
    } else {
        false
    };
    let field = DragValue::new(value).quiet(quiet);
    let field = match decimals_of(span.unit) {
        Some(_) => field,
        None => {
            let least = if span.unit == "%" {
                0
            } else {
                span.decimals.min(1)
            };
            field.decimals(span.decimals).min_decimals(least)
        }
    };
    let field = field
        .speed(f64::from(to - from) / f64::from(width))
        .range(span.range.clone())
        .unit(span.unit)
        .keep_unit(is_step)
        // Of a long range it says next to nothing, and with a sign the least is not the left.
        .range_line(from >= 0.0 && to - from <= RANGE_LINE_MOST)
        .width(width)
        .show_full(ui);
    let digits = decimals_of(span.unit).map_or(span.decimals, |(_, most)| most);
    let limits = [from, to].map(|it| format_number(it, 0, digits));
    limits_beside(
        ui,
        &field,
        &limits,
        span.unit,
        is_changed,
        (!is_step).then(|| span.words(default)).as_deref(),
    );
}

/// How far a number goes: in the tooltip, and beside the field while somebody types in it,
/// where a short field leaves the room. One that is typed beyond that is wrong.
fn limits_beside(
    ui: &mut Ui,
    field: &DragValueOutput,
    [from, to]: &[String; 2],
    unit: &str,
    is_changed: bool,
    default: Option<&str>,
) {
    let from = with_unit_of(from, unit);
    let to = with_unit_of(to, unit);
    if let Some(becomes) = &field.becomes {
        let why = format!("Has to be from {from} to {to}.");
        ui.report_invalid_entry(why, format!("Use {becomes}"));
    }
    let limits = match default {
        Some(default) => format!("{from} to {to} · Reset to {default}"),
        None => format!("{from} to {to}"),
    };
    let is_wrong = field.becomes.is_some();
    let field = &field.response;
    ui.mark_row_field(field.rect);
    // A field that is typed in answers with its text, which has the keyboard itself.
    if default.is_none() || ui.ctx().memory.focused_widget != Some(field.id) {
        if field.hovered {
            show_tooltip_for(ui, field.rect, &limits);
        }
        return;
    }
    let style = ui.style();
    let font = style.fonts.small;
    let size = ui.painter().measure_text(&limits, font, None);
    let gap = 2.0 * GAP + if is_changed { RESET_BESIDE_W } else { 0.0 };
    // The line below the field says it then.
    if is_wrong || ui.available_size().x < size.x + gap {
        return;
    }
    let at = Pos2::new(ui.cursor().x + gap, field.rect.center().y - size.y * 0.5);
    let dim = style.palette.text_secondary;
    ui.painter().text(at, &limits, font, dim, None);
}

/// See [`Rows::choice`]: as wide as there is room. The value can be none of the options.
pub(super) fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    value: &mut T,
    options: &[T],
    label: impl Fn(T) -> &'static str,
) {
    let room = ui.available_size().x;
    choice_in(ui, id, room, room, value, options, label);
}

/// [`choice`] that is `room` wide.
fn choice_in<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    room: f32,
    list_w: f32,
    value: &mut T,
    options: &[T],
    label: impl Fn(T) -> &'static str,
) {
    let labels: Vec<_> = options.iter().map(|it| label(*it)).collect();
    let height = ui.style().metrics.control_height;
    let padding = if labels.len() == 3 { 24.0 } else { 4.0 };
    let width = room / labels.len().max(1) as f32;
    let font = ui.style().fonts.body;
    if labels.iter().all(|label| {
        ui.painter()
            .measure_text_family(label, font, None, FontFamily::Medium)
            .x
            + padding
            <= width
    }) {
        let rect = Rect::from_min_size(ui.cursor(), Vec2::new(room, height));
        let active = options.iter().position(|it| it == value);
        let active = active.unwrap_or(usize::MAX);
        if let Some(at) = SegmentedControl::new(id, &labels).show(ui, rect, active) {
            *value = options[at];
        }
        ui.allocate(rect.size());
        return;
    }
    ComboBox::new(id)
        .selected_text(label(*value))
        .width(list_w)
        .show_ui(ui, |ui| {
            for option in options {
                SelectableValue::new(value, *option, label(*option)).show(ui);
            }
        });
}

fn note(ui: &mut Ui, text: &str) {
    under_field(ui, Note::new(text));
}

/// In line with the fields, and as wide. Returns whether its button was clicked.
fn under_field(ui: &mut Ui, note: Note) -> bool {
    below(ui, LABEL_W, FIELD_W, |ui| note.show(ui))
}

/// Draws under the field of a row whose label is `label_w` wide, as wide as the field.
pub(super) fn below<R>(
    ui: &mut Ui,
    label_w: f32,
    field_w: f32,
    body: impl FnOnce(&mut Ui) -> R,
) -> R {
    let start = ui.cursor() + Vec2::new(label_w, 0.0);
    let width = field_w.min(ui.available_size().x - label_w);
    let place = Rect::from_min_size(start, Vec2::new(width, 0.0));
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let id = ui.alloc_id("below a field");
    let (shown, used) = ui.run_at(place, Direction::TopDown, id, options, body);
    ui.allocate(Vec2::new(label_w + width, used.height()));
    ui.add_space(GAP * 2.0);
    shown
}

/// Why this cannot be the address of a server.
pub(super) fn address_problem(host: &str) -> Option<&'static str> {
    let with_name = ModuleAddr {
        host: host.into(),
        module: LOCAL_MODULE.into(),
    };
    let is_wrong = with_name.check().is_err();
    is_wrong.then_some("Enter an address starting with http:// or https://.")
}

/// What a button says that puts the usual beginning before an address without one.
pub(super) const ADD_HTTPS: &str = "Add https://";

/// `host` with `https://` before it, if that makes it an address.
pub(super) fn with_https(host: &str) -> Option<String> {
    let host = host.trim();
    let with = format!("https://{host}");
    let is_bare = !host.is_empty() && !host.contains("://");
    (is_bare && address_problem(&with).is_none()).then_some(with)
}

/// Why this cannot be the name of a module on a server.
pub(super) fn module_problem(module: &str) -> Option<&'static str> {
    let on_this_pc = ModuleAddr {
        host: LOCAL_HOST.into(),
        module: module.into(),
    };
    let is_wrong = on_this_pc.check().is_err();
    is_wrong.then_some("Use lowercase letters, digits and single hyphens.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_finds_names_first_and_says_why_it_finds_others() {
        let pages = ["General", "World"];
        let found = |query: &str, name: &str, help: &str| {
            Rows::new(query, &pages, 0, "").finds(name, &[help])
        };
        assert_eq!(found("ra", "Load radius", ""), Some(Found::ByName));
        assert_eq!(
            found("rate", "Speed", "The rate of it"),
            Some(Found::ByHelp)
        );
        assert_eq!(found("ra", "VSync", "Whether a frame waits"), None);
        assert_eq!(found("gen", "VSync", ""), Some(Found::ByName), "its page");
    }

    #[test]
    fn an_address_that_nobody_can_reach_is_a_problem() {
        assert_eq!(address_problem(LOCAL_HOST), None);
        assert!(address_problem("127.0.0.1:3100").is_some());
        assert_eq!(module_problem(LOCAL_MODULE), None);
        assert!(module_problem("My Game").is_some());
    }

    #[test]
    fn an_address_without_its_beginning_gets_one() {
        let with = with_https(" game.example.com:3100 ");
        assert_eq!(with.as_deref(), Some("https://game.example.com:3100"));
        assert_eq!(with_https("ftp://game.example.com"), None, "it has another");
        assert_eq!(with_https(""), None);
    }

    /// Or the same row would be there twice, or not at all.
    #[test]
    fn each_pass_of_a_search_shows_the_rows_of_one_kind() {
        let pages = ["General"];
        let mut rows = Rows::new("rate", &pages, 0, "");
        assert_eq!(rows.passes(), 2);
        assert!(rows.is_first_pass());
        rows.next_pass();
        assert!(!rows.is_first_pass());
        assert_eq!(Rows::new("", &pages, 0, "").passes(), 1);
    }
}
