//! The tab of a `.table` file: the grid with all rows above the details of the marked one,
//! and the dialogs for a new key and for CSV files. What a click or a key does is decided in
//! `table_editor`; this file draws.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers};
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    show_tooltip_for, Button, Checkbox, Column, ComboBox, EyedropperState, Label, ScrollArea,
    SelectableValue, SortDir, Splitter, Table, TextEdit,
};
use game_shared::table::{unwrapped, Mistake};
use schema::{Angle, Case, Field, Kind, Name, Value};

use super::asset_browser::AssetBrowserPanel;
use super::dialogs_crusty::{
    dialog_window, message_lines, name_dialog, NameAnswer, NameState, BUTTON_SIZE,
};
use super::pick_list::line_text;
use super::row_layout::{center_checkbox, label_of, FIELD_H, MARGIN};
use super::rows::{field_label, Back, Colors, Object, Objects, Request, Rows};
use super::search_field::{search_field, SEARCH_H};
use super::table_csv::{self, text_of};
use super::table_editor::{CellId, OpenCell, Preview, SortBy, TableEditorState};
use super::theme::Palette;

const TOOLBAR_H: f32 = 34.0;
const STRIP_H: f32 = 30.0;
const ROW_H: f32 = 26.0;
const KEY_W: f32 = 160.0;
const CELL_PAD: f32 = 6.0;
/// The mistakes of a file that a dialog has room for.
const MOST_LINES: usize = 12;

pub struct TableEditorPanelCtx<'a> {
    pub state: &'a mut TableEditorState,
    pub icons: &'a HashMap<String, TextureId>,
    pub assets: &'a mut AssetBrowserPanel,
    /// This tab is the focused tab of its dock (gates the keyboard).
    pub focused: bool,
    /// True in float windows — the panel handles undo, redo and delete itself.
    /// False when docked, where `EditorAction` routing owns them.
    pub handle_shortcuts: bool,
}

/// The dialog over the tab.
pub enum TableDialog {
    /// The key of a new row, like another one if there is one here.
    NewRow {
        key: String,
        like: Option<String>,
        just_opened: bool,
    },
    Csv {
        file: String,
        writes: bool,
        just_opened: bool,
    },
    /// What a CSV file would do, or what is wrong with it.
    Import {
        file: String,
        found: Result<Preview, Vec<String>>,
    },
}

/// No field of a table names an object.
struct NoObjects;

impl Objects for NoObjects {
    fn find(&self, _: &str) -> Option<Object> {
        None
    }

    fn all(&self, _: Option<&str>) -> Vec<Object> {
        Vec::new()
    }
}

/// What the user did in the grid. It is done after the details are drawn: a field there
/// takes what was typed in it, which belongs to the row that was marked until then.
enum Act {
    Mark(CellId),
    OpenMarked,
    Set(CellId, Value),
}

/// Returns whether the user wants to save the table.
pub fn table_editor_panel(ui: &mut Ui, rect: Rect, ctx: TableEditorPanelCtx) -> bool {
    let TableEditorPanelCtx {
        state,
        icons,
        assets,
        focused,
        handle_shortcuts,
    } = ctx;
    let mut wants_save = false;
    let id = Id::new("table_editor").with(state.path.as_str());
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    // Whether a text field has them is not known yet in this frame.
    let is_free = !ui.ctx().modal_any_open() && !ui.ctx().text_was_focused();
    let has_keys = focused && is_free;
    let step = take_tab(ui, state, has_keys);
    ui.run_at(rect, Direction::TopDown, id, options, |ui| {
        wants_save = toolbar(ui, icons, state);
        strips(ui, state);
        let acts = match state.is_one_row() {
            true => {
                let room = Rect::from_min_max(ui.cursor(), rect.max);
                ui.run_at(room, Direction::TopDown, id.with("asset"), options, |ui| {
                    details(ui, id, icons, assets, state);
                });
                Vec::new()
            }
            false => {
                let splitter = Splitter::vertical("details").default_ratio(0.6);
                let mut acts = Vec::new();
                // Both sides need the state, one after the other.
                let shared = std::cell::RefCell::new(&mut *state);
                splitter.min_sizes(ROW_H * 3.0, ROW_H * 2.0).show(
                    ui,
                    |ui| acts = grid(ui, &mut shared.borrow_mut(), has_keys, step),
                    |ui| details(ui, id, icons, assets, &mut shared.borrow_mut()),
                );
                acts
            }
        };
        for act in acts {
            act.run(state);
        }
        if has_keys && handle_shortcuts {
            shortcuts(ui, state);
        }
        dialog(ui, state);
    });
    let input = &ui.ctx().input;
    let is_held = input.pointer_down || ui.ctx().text_focused();
    let is_other = input.pointer_pressed || input.key_pressed(Key::Tab);
    state.hold(is_held, is_other);
    wants_save
}

impl Act {
    fn run(self, state: &mut TableEditorState) {
        match self {
            Act::Mark(cell) => state.marked = Some(cell),
            Act::OpenMarked => _ = open_marked(state),
            Act::Set((row, field), value) => set(state, &row, &field, value),
        }
    }
}

fn set(state: &mut TableEditorState, row: &str, field: &Name, value: Value) {
    let done = state.set(row, field, value);
    tell(state, done);
}

fn tell(state: &mut TableEditorState, done: Result<(), String>) {
    state.messages.extend(done.err().map(Err));
}

/// Opens the marked cell if its field is one in which one types.
fn open_marked(state: &mut TableEditorState) -> bool {
    let is_text = marked_field(state).is_some_and(|field| options(field).is_empty());
    if is_text {
        state.open_marked();
    }
    is_text
}

// ── above the grid ───────────────────────────────────────────────────────

fn toolbar(ui: &mut Ui, icons: &HashMap<String, TextureId>, state: &mut TableEditorState) -> bool {
    let mut wants_save = false;
    let style = ui.style();
    let bar = ui.allocate(Vec2::new(ui.available().width(), TOOLBAR_H));
    ui.painter().rect_filled(bar, 0.0, style.palette.header);
    let options = UiOptions {
        padding: Vec2::new(MARGIN, (TOOLBAR_H - SEARCH_H) * 0.5),
        spacing: 4.0,
    };
    let button = |name: &str, icon: &str, tip: &str| {
        Button::new(name)
            .icon(icons.get(icon).copied())
            .min_size(Vec2::new(0.0, SEARCH_H))
            .tooltip(tip)
            .takes_focus(false)
    };
    // The end first: it keeps its room in a narrow panel.
    let end = Rect::from_min_max(Pos2::new(bar.max.x - 250.0, bar.min.y), bar.max);
    let id = ui.alloc_id("end");
    ui.run_at(end, Direction::LeftToRight, id, options, |ui| {
        let default = format!("exports/{}.csv", stem(&state.path));
        let mut csv = |writes| {
            state.dialog = Some(TableDialog::Csv {
                file: default.clone(),
                writes,
                just_opened: true,
            });
        };
        let export = button("Export", "eject", "Write all rows to a CSV file");
        if export.show(ui).clicked {
            csv(true);
        }
        let import = button("Import", "import", "Take all rows from a CSV file");
        if import.show(ui).clicked {
            csv(false);
        }
        let save = button("Save", "save", "Save the table");
        let save = if state.is_dirty() {
            save.primary()
        } else {
            save
        };
        wants_save = save.show(ui).clicked;
    });
    if state.is_one_row() {
        return wants_save;
    }
    let start = Rect::from_min_max(bar.min, Pos2::new(end.min.x, bar.max.y));
    let id = ui.alloc_id("start");
    ui.run_at(start, Direction::LeftToRight, id, options, |ui| {
        ui.set_clip(ui.clip_rect().intersect(start));
        let selected = state.selected().map(String::from);
        let is_some = selected.is_some();
        if button("Add", "add", "Add a row below the marked one")
            .show(ui)
            .clicked
        {
            state.dialog = Some(TableDialog::new_row(state, None));
        }
        let copy = button("Copy", "duplicate", "Add a row like the marked one").enabled(is_some);
        if copy.show(ui).clicked {
            state.dialog = Some(TableDialog::new_row(state, selected.clone()));
        }
        let delete = button("Delete", "delete", "Delete the marked row").enabled(is_some);
        if delete.show(ui).clicked {
            if let Some(row) = &selected {
                state.remove_row(row);
            }
        }
        ui.add_space(4.0);
        let mut filter = std::mem::take(&mut state.view.filter);
        search_field(ui, icons, "filter", &mut filter, "Filter rows", 180.0);
        state.view.filter = filter;
        ui.add_space(4.0);
        let (all, shown) = (state.table().rows().len(), state.shown().len());
        let text = match shown == all {
            true => count(all, "row"),
            false => format!("{shown} of {}", count(all, "row")),
        };
        ui.name_next("count");
        let label = Label::new(text).color(style.palette.text_secondary);
        centered(ui, |ui| label.show(ui));
        let wrong = state.mistakes().len();
        if wrong > 0 || state.view.only_mistakes {
            ui.name_next("mistakes");
            let only = button(
                &count(wrong, "mistake"),
                "warning",
                "Only the rows with a mistake",
            );
            if only.toggled(state.view.only_mistakes).show(ui).clicked {
                state.view.only_mistakes ^= true;
            }
        }
    });
    wants_save
}

fn count(number: usize, what: &str) -> String {
    let end = if number == 1 { "" } else { "s" };
    format!("{number} {what}{end}")
}

/// Text on the line of the buttons beside it.
fn centered<R>(ui: &mut Ui, draw: impl FnOnce(&mut Ui) -> R) -> R {
    let at = ui.cursor();
    let text_h = ui.style().fonts.body * 1.3;
    ui.set_cursor(Pos2::new(at.x, at.y + (SEARCH_H - text_h) * 0.5));
    let result = draw(ui);
    ui.set_cursor(Pos2::new(ui.cursor().x, at.y));
    result
}

fn stem(path: &str) -> String {
    let stem = Path::new(path).file_stem();
    stem.map_or(path.into(), |it| it.to_string_lossy().into_owned())
}

/// What there is to say about the file itself.
fn strips(ui: &mut Ui, state: &mut TableEditorState) {
    let right = state.table().ty().path;
    if state.path != right {
        let text = format!("The game reads content/{right}, and not this file.");
        strip(ui, "other place", &text, &[]);
    }
    let mistakes = state.mistakes();
    if let Some(mistake) = mistakes.iter().find(|it| it.row.is_none()) {
        strip(ui, "whole file", &mistake.to_string(), &[]);
    }
    let Some(disk) = &state.disk else {
        return;
    };
    let (text, answers): (_, &[&str]) = match disk.error() {
        Some(error) => (
            format!("The file changed on disk, and cannot be read: {error}"),
            &["Keep mine"],
        ),
        None => (
            "The file changed on disk, and you have unsaved changes.".into(),
            &["Load it", "Keep mine"],
        ),
    };
    match strip(ui, "changed on disk", &text, answers) {
        Some("Load it") => {
            let done = state.take_disk();
            tell(state, done);
        }
        Some(_) => state.keep_mine(),
        None => {}
    }
}

fn strip<'a>(ui: &mut Ui, name: &str, text: &str, answers: &[&'a str]) -> Option<&'a str> {
    let style = ui.style();
    let warning = Palette::invariant_status().warning;
    let bar = ui.allocate(Vec2::new(ui.available().width(), STRIP_H));
    ui.painter().rect_filled(bar, 0.0, style.palette.elevated);
    let edge = Vec2::new(style.metrics.edge_accent, bar.height());
    ui.painter()
        .rect_filled(Rect::from_min_size(bar.min, edge), 0.0, warning);
    let id = ui.alloc_id(name);
    let width = 86.0;
    let answers_w = answers.len() as f32 * (width + 4.0);
    let x = bar.min.x + MARGIN;
    let room = bar.max.x - answers_w - MARGIN * 2.0 - x;
    line_text(ui, x, bar, room, text, style.palette.text);
    let label = Rect::from_min_size(bar.min, Vec2::new(room, bar.height()));
    ui.name_next(name);
    ui.record(id, WidgetKind::Label, text, label);
    if ui.contains_pointer(label) {
        show_tooltip_for(ui, label, text);
    }
    let end = Pos2::new(bar.max.x - answers_w - MARGIN, bar.min.y);
    let options = UiOptions {
        padding: Vec2::new(0.0, (STRIP_H - FIELD_H) * 0.5),
        spacing: 4.0,
    };
    let across = Direction::LeftToRight;
    let end = Rect::from_min_max(end, bar.max);
    let (clicked, _) = ui.run_at(end, across, id.with("answers"), options, |ui| {
        let clicked = answers.iter().filter(|answer| {
            let button = Button::new(**answer).exact_size(Vec2::new(width, FIELD_H));
            button.takes_focus(false).show(ui).clicked
        });
        clicked.copied().last()
    });
    clicked
}

// ── the grid ─────────────────────────────────────────────────────────────

/// Tab goes from cell to cell, and not on to another widget. By how many fields.
fn take_tab(ui: &mut Ui, state: &mut TableEditorState, has_keys: bool) -> Option<isize> {
    let is_open = state.open_cell().is_some();
    let is_free = has_keys && !state.is_one_row() && state.selected().is_some();
    if !is_open && !is_free {
        return None;
    }
    let presses = &mut ui.ctx_mut().input.key_presses;
    let tab = presses.iter().position(|press| press.key == Key::Tab)?;
    let press = presses.remove(tab);
    let is_back = press.modifiers.contains(Modifiers::SHIFT);
    Some(if is_back { -1 } else { 1 })
}

/// What the grid knows about the cells in one frame.
struct Cells<'a> {
    marked: Option<&'a CellId>,
    mistakes: HashMap<(&'a str, Option<&'a str>), &'a str>,
    error: Color,
}

impl<'a> Cells<'a> {
    fn new(marked: Option<&'a CellId>, all: &'a [Mistake]) -> Self {
        let mut mistakes = HashMap::new();
        for mistake in all {
            let row = mistake.row.as_deref().unwrap_or_default();
            let at = (row, mistake.field.as_deref());
            mistakes.entry(at).or_insert(&*mistake.message);
        }
        Self {
            marked,
            mistakes,
            error: Palette::invariant_status().error,
        }
    }
}

fn grid(
    ui: &mut Ui,
    state: &mut TableEditorState,
    has_keys: bool,
    step: Option<isize>,
) -> Vec<Act> {
    let shown = state.shown();
    let mistakes = state.mistakes();
    let fields = state.table().ty().row.fields();
    // A key is for the grid as it was when it was pressed.
    let is_new = state.open_cell().is_some_and(|open| open.is_new);
    if has_keys && !is_new {
        grid_keys(ui, state, shown.len());
    }
    let mut open = state.take_open();
    let mut is_drawn = false;
    let mut leave = None;

    let marked = state.marked.clone();
    let reveal = state.reveal.take();
    let cells = Cells::new(marked.as_ref(), &mistakes);
    let rows = state.table().rows();
    let place = |key: &str| shown.iter().position(|&at| rows[at].0 == key);
    let reveal_row = reveal.as_deref().and_then(place);
    let column = marked.as_ref().filter(|_| reveal.is_some());
    let column = column.and_then(|(_, name)| fields.iter().position(|it| it.key == *name));

    let sort = state.view.sort.as_ref().map(|(by, is_down)| {
        let column = match by {
            SortBy::Key => 0,
            SortBy::Field(name) => fields.iter().position(|it| it.key == *name).unwrap_or(0) + 1,
        };
        let down = SortDir::Descending;
        (column, if *is_down { down } else { SortDir::Ascending })
    });
    let room = ui.available();
    let mut table = Table::new("rows")
        .row_height(ROW_H)
        .max_height(room.height() - ROW_H)
        .max_width(room.width())
        .sort(sort)
        .reveal_row(reveal_row)
        .reveal_column(column.map(|at| at + 1))
        .column(sortable("Key", KEY_W));
    for field in fields {
        table = table.column(sortable(header(field), width_of(field)));
    }

    let mut acts = Vec::new();
    let output = ui.named("rows", |ui| {
        table.show(ui, |body| {
            body.rows_named(
                shown.len(),
                |at| rows[shown[at]].0.clone(),
                |at, row| {
                    let (key, value) = &rows[shown[at]];
                    if marked.as_ref().is_some_and(|(marked, _)| marked == key) {
                        row.background(|ui, rect| {
                            let style = ui.style();
                            ui.painter().selected_row(rect, 0.0, &style);
                        });
                    }
                    row.cell(|ui| key_cell(ui, &cells, key, fields.first(), &mut acts));
                    for field in fields {
                        row.cell(|ui| {
                            let is_open =
                                |it: &&mut OpenCell| it.cell.0 == *key && it.cell.1 == field.key;
                            match open.as_mut().filter(is_open) {
                                Some(open) => {
                                    is_drawn = true;
                                    leave = open_cell(ui, open, field);
                                }
                                None => {
                                    let at = (&**key, field);
                                    cell(ui, &cells, at, value.field(&field.key), &mut acts);
                                }
                            }
                        });
                    }
                },
            );
        })
    });

    let sorted = output.sort.map(|(column, dir)| {
        let by = match column.checked_sub(1) {
            None => SortBy::Key,
            Some(at) => SortBy::Field(fields[at].key.clone()),
        };
        (by, dir == SortDir::Descending)
    });
    state.view.sort = sorted;
    let has_open = open.is_some();
    // Nobody can type in one that is not to be seen: it was scrolled or filtered away.
    let is_gone = has_open && !is_drawn;
    if let Some(open) = open {
        state.give_open(open);
    }
    match (step, leave) {
        (Some(step), _) => {
            // Text that is no value keeps its cell.
            if state.close_cell() {
                ui.ctx_mut().clear_focus();
                state.move_mark(0, step);
                if has_open {
                    open_marked(state);
                }
            }
        }
        (None, Some(Leave::Enter)) => {
            if state.close_cell() {
                state.move_mark(1, 0);
            } else if let Some(open) = state.open_cell() {
                // It goes on in there.
                open.is_new = true;
            }
        }
        (None, Some(Leave::Escape)) => state.drop_cell(),
        (None, Some(Leave::Click)) => _ = state.close_cell(),
        (None, None) if is_gone => {
            ui.ctx_mut().clear_focus();
            state.leave_cell();
        }
        (None, None) => {}
    }
    acts
}

fn sortable(header: impl Into<String>, width: f32) -> Column {
    Column::new(header, width).sortable(true).resizable(true)
}

fn header(field: &Field) -> String {
    let unit = match unwrapped(&field.kind) {
        // As they are in the file.
        Kind::Angle(Angle::Radians) => "rad",
        Kind::Angle(Angle::Degrees) => "\u{b0}",
        _ => &*field.unit,
    };
    match unit.is_empty() {
        true => field_label(field),
        false => format!("{} ({unit})", field_label(field)),
    }
}

fn width_of(field: &Field) -> f32 {
    let least = match unwrapped(&field.kind) {
        Kind::Text => 160.0,
        Kind::Bool => 80.0,
        Kind::Type(_) => 130.0,
        _ => 90.0,
    };
    // Room for the mark of the sort.
    (header(field).chars().count() as f32 * 7.5 + 28.0).max(least)
}

fn key_cell(ui: &mut Ui, cells: &Cells, key: &str, first: Option<&Field>, acts: &mut Vec<Act>) {
    let wrong = cells.mistakes.get(&(key, None)).copied();
    let is_marked = cells.marked.is_some_and(|(row, _)| row == key);
    let style = ui.style();
    let color = match wrong {
        Some(_) => cells.error,
        None if is_marked => style.palette.selection_text,
        None => style.palette.text,
    };
    ui.name_next("key");
    let (response, _) = text_cell(ui, key, key, color, wrong);
    if response.clicked {
        let column = cells.marked.map(|(_, column)| column.clone());
        let column = column.or(first.map(|field| field.key.clone()));
        acts.extend(column.map(|column| Act::Mark((key.into(), column))));
    }
}

/// A cell in which nobody types.
fn cell(
    ui: &mut Ui,
    cells: &Cells,
    (row, field): (&str, &Field),
    value: Option<&Value>,
    acts: &mut Vec<Act>,
) {
    let id = || (row.to_string(), field.key.clone());
    let is_marked = cells
        .marked
        .is_some_and(|(r, f)| r == row && *f == field.key);
    let wrong = cells.mistakes.get(&(row, Some(&*field.key))).copied();
    ui.name_next(&field.key);
    if let (Kind::Bool, Some(Value::Bool(before))) = (&field.kind, value) {
        let room = ui.available();
        center_checkbox(ui);
        let mut now = *before;
        let clicked = Checkbox::new(&mut now, "").show(ui).clicked;
        if clicked {
            acts.push(Act::Set(id(), Value::Bool(now)));
        }
        if clicked || (ui.ctx().input.pointer_released && ui.contains_pointer(room)) {
            acts.push(Act::Mark(id()));
        }
        if is_marked {
            mark(ui, room);
        }
        return;
    }
    if is_marked && !options(field).is_empty() {
        let new = list_cell(ui, field, value);
        acts.extend(new.map(|value| Act::Set(id(), value)));
        return;
    }
    let style = ui.style();
    let (text, color) = match value {
        Some(Value::Raw(text)) => (text.to_string(), cells.error),
        Some(Value::None) => ("Not set".into(), style.palette.text_disabled),
        Some(value) => {
            let text = shown_text(field, value);
            let color = match wrong {
                Some(_) => cells.error,
                None => style.palette.text,
            };
            (text, color)
        }
        None => ("Missing".into(), cells.error),
    };
    let held = value.and_then(|value| text_of(&field.kind, value));
    let held = held.unwrap_or_else(|| text.clone());
    let (response, room) = text_cell(ui, &text, &held, color, wrong);
    if is_marked {
        mark(ui, room);
    }
    if response.clicked {
        acts.push(Act::Mark(id()));
        if (is_marked || response.double_clicked(ui)) && options(field).is_empty() {
            acts.push(Act::OpenMarked);
        }
    }
}

/// A value as people read it, in one line.
fn shown_text(field: &Field, value: &Value) -> String {
    match value {
        Value::Choice(case, _) => label_of(case),
        Value::Text(text) => text.replace(['\n', '\r'], " "),
        value => text_of(&field.kind, value).unwrap_or_default(),
    }
}

/// `held` is what a script reads.
fn text_cell(
    ui: &mut Ui,
    text: &str,
    held: &str,
    color: Color,
    wrong: Option<&str>,
) -> (crusty_gui::response::Response, Rect) {
    let room = ui.available();
    let id = ui.alloc_id("cell");
    let response = ui.interact(id, room.expand(3.0));
    if let Some(node) = ui.record(id, WidgetKind::Region, text, room) {
        node.value = Some(held.into());
        // What is wrong with it, for a script.
        node.enabled = wrong.is_none();
    }
    line_text(ui, room.min.x, room, room.width(), text, color);
    if let Some(wrong) = wrong.filter(|_| response.hovered) {
        show_tooltip_for(ui, room, wrong);
    }
    (response, room)
}

fn mark(ui: &mut Ui, room: Rect) {
    let style = ui.style();
    let around = Rect::from_min_max(
        room.min - Vec2::new(CELL_PAD - 1.0, 2.0),
        room.max + Vec2::new(CELL_PAD - 1.0, 2.0),
    );
    let color = style.palette.accent_active;
    let (rounding, width) = (style.rounding.small, style.metrics.border);
    ui.painter().rect_stroke(around, rounding, width, color);
}

/// What a list for this field has. Empty for a field in which one types.
fn options(field: &Field) -> Vec<(String, Value)> {
    let mut options = Vec::new();
    match unwrapped(&field.kind) {
        Kind::Bool => {
            options.extend([true, false].map(|on| {
                let text = if on { "On" } else { "Off" };
                (text.to_string(), Value::Bool(on))
            }));
        }
        Kind::Type(ty) => {
            let of = |case: &Case| Value::Choice(case.key.clone(), Vec::new());
            let cases = ty.cases().iter();
            options.extend(cases.map(|case| (label_of(&case.key), of(case))));
        }
        _ => {}
    }
    if !options.is_empty() && matches!(field.kind, Kind::Optional(_)) {
        options.insert(0, ("Not set".into(), Value::None));
    }
    options
}

fn list_cell(ui: &mut Ui, field: &Field, value: Option<&Value>) -> Option<Value> {
    let options = options(field);
    let now = options.iter().position(|(_, option)| Some(option) == value);
    let mut new = now;
    let shown = now.map_or("Missing", |now| &options[now].0);
    let width = ui.available().width();
    ComboBox::new("case")
        .field()
        .selected_text(shown)
        .width(width)
        .height(ROW_H - 6.0)
        .show_ui(ui, |ui| {
            for (place, (label, _)) in options.iter().enumerate() {
                SelectableValue::new(&mut new, Some(place), label.as_str()).show(ui);
            }
        });
    let new = new.filter(|_| new != now)?;
    Some(options[new].1.clone())
}

/// How the user went out of the cell.
enum Leave {
    Enter,
    Escape,
    Click,
}

fn open_cell(ui: &mut Ui, open: &mut OpenCell, field: &Field) -> Option<Leave> {
    let room = ui.available();
    let is_new = std::mem::take(&mut open.is_new);
    let id = ui.alloc_id("open");
    ui.name_next(&field.key);
    let edit = TextEdit::new(&mut open.text)
        .id(id)
        .width(room.width())
        .height(room.height())
        .request_focus(is_new)
        .show_full(ui);
    if let Some(wrong) = &open.wrong {
        let style = ui.style();
        let error = Palette::invariant_status().error;
        let (rounding, width) = (style.rounding.small, style.metrics.border);
        ui.painter().rect_stroke(room, rounding, width, error);
        show_tooltip_for(ui, room, wrong);
    }
    match (edit.submitted, edit.cancelled, edit.focused || is_new) {
        (true, ..) => Some(Leave::Enter),
        (_, true, _) => Some(Leave::Escape),
        (.., false) => Some(Leave::Click),
        _ => None,
    }
}

/// The keys on a grid in which nobody types.
fn grid_keys(ui: &mut Ui, state: &mut TableEditorState, count: usize) {
    let input = &ui.ctx().input;
    let page = ((ui.available().height() / ROW_H) as isize - 2).max(1);
    for press in input.key_presses.clone() {
        let moved = match press.key {
            _ if press.modifiers.intersects(Modifiers::CTRL | Modifiers::ALT) => continue,
            Key::ArrowUp => (-1, 0),
            Key::ArrowDown => (1, 0),
            Key::ArrowLeft => (0, -1),
            Key::ArrowRight => (0, 1),
            Key::PageUp => (-page, 0),
            Key::PageDown => (page, 0),
            Key::Home => (-(count as isize), 0),
            Key::End => (count as isize, 0),
            Key::Enter | Key::F(2) => {
                if open_marked(state) {
                    // The cell is drawn in this frame, and would take it as its end.
                    ui.ctx_mut().input.key_presses.clear();
                }
                return;
            }
            Key::Escape => {
                state.drop_cell();
                continue;
            }
            _ => continue,
        };
        state.move_mark(moved.0, moved.1);
    }
    // Whoever types on a cell means another value, as in a spreadsheet. The cell opens with
    // all of its text selected, and takes what was typed.
    if ui.ctx().input.typed_text.chars().any(|c| !c.is_control()) {
        open_marked(state);
    }
}

fn marked_field(state: &TableEditorState) -> Option<&'static Field> {
    state.selected()?;
    let (_, name) = state.marked.as_ref()?;
    let ty = state.table().ty().row;
    ty.fields().iter().find(|field| field.key == *name)
}

/// The keys that the dock gives to the document, for a tab in its own window.
fn shortcuts(ui: &Ui, state: &mut TableEditorState) {
    let input = &ui.ctx().input;
    let ctrl = input.modifiers == Modifiers::CTRL;
    let both = input.modifiers == Modifiers::CTRL.union(Modifiers::SHIFT);
    if ctrl && input.key_pressed(Key::Char('z')) {
        state.undo();
    }
    if (ctrl && input.key_pressed(Key::Char('y'))) || (both && input.key_pressed(Key::Char('z'))) {
        state.redo();
    }
    if input.key_pressed(Key::Delete) {
        state.clear_marked();
    }
}

// ── the details ──────────────────────────────────────────────────────────

fn details(
    ui: &mut Ui,
    id: Id,
    icons: &HashMap<String, TextureId>,
    assets: &mut AssetBrowserPanel,
    state: &mut TableEditorState,
) {
    let room = ui.available();
    let style = ui.style();
    ui.painter().rect_filled(room, 0.0, style.palette.panel);
    let Some(row) = state.selected().map(String::from) else {
        let text = "Click a row to see all of it.";
        let color = style.palette.text_disabled;
        let line = Rect::from_min_size(room.min, Vec2::new(room.width(), ROW_H));
        line_text(ui, line.min.x + MARGIN, line, room.width(), text, color);
        return;
    };
    let mistakes = state.mistakes();
    let ty = state.table().ty().row;
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 3.0,
    };
    let id = id.with(("details", row.as_str()));
    let area = ScrollArea::new(room.height()).inset(MARGIN).spacing(3.0);
    let draw = |ui: &mut Ui| {
        ui.add_space(6.0);
        Label::new(row.as_str()).size(style.fonts.title).show(ui);
        let of_row = mistakes.iter().filter(|it| it.row.as_deref() == Some(&row));
        for mistake in of_row {
            let text = match &mistake.field {
                Some(key) => {
                    let field = ty.fields().iter().find(|field| field.key == *key);
                    let label = field.map_or(key.to_string(), field_label);
                    format!("{label}: {}", mistake.message)
                }
                None => mistake.message.clone(),
            };
            let error = Palette::invariant_status().error;
            Label::new(text).color(error).wrap(true).show(ui);
        }
        let Some(value) = state.row(&row).cloned() else {
            return;
        };
        if value.fields().is_none() {
            let reset = Button::new("Make a new row of it").takes_focus(false);
            if reset.show(ui).clicked {
                state.reset_row(&row);
            }
            return;
        }
        let (mut swatches, mut eye) = (Vec::new(), EyedropperState::default());
        let colors = Colors {
            swatches: &mut swatches,
            eye: &mut eye,
            icon: None,
        };
        let mut rows = Rows::new(id, icons, assets, colors, &NoObjects);
        rows.back = Back::Nowhere;
        rows.value(ui, ty, &value);
        for request in rows.take() {
            let Request::Edit(edit) = request else {
                continue;
            };
            if let (Some(schema::Step::Field(field)), Some(new)) = (edit.path.first(), edit.after) {
                set(state, &row, field, new);
            }
        }
        unknown_fields(ui, icons, state, &row);
        ui.add_space(6.0);
    };
    ui.run_at(room, Direction::TopDown, id, options, |ui| {
        ui.named("details", |ui| area.auto_shrink(false).show(ui, draw))
    });
}

/// What a newer version or a slip of the pen left in the row. The game goes without it.
fn unknown_fields(
    ui: &mut Ui,
    icons: &HashMap<String, TextureId>,
    state: &mut TableEditorState,
    row: &str,
) {
    let unknown = state.table().unknown_fields().filter(|(of, _)| *of == row);
    let unknown: Vec<String> = unknown.map(|(_, field)| field.into()).collect();
    if unknown.is_empty() {
        return;
    }
    let color = ui.style().palette.text_secondary;
    ui.add_space(6.0);
    let text = "Fields that this version does not know, and the game goes without:";
    Label::new(text).color(color).wrap(true).show(ui);
    for field in unknown {
        let value = state.row(row).and_then(|value| value.field(&field));
        let text = match value {
            Some(Value::Raw(text)) => format!("{field}: {text}"),
            _ => field.clone(),
        };
        ui.horizontal(|ui| {
            ui.name_next(&format!("remove {field}"));
            let button = Button::new("").icon(icons.get("delete").copied()).ghost();
            let button = button.exact_size(Vec2::splat(FIELD_H)).takes_focus(false);
            if button.tooltip("Take it out of the row").show(ui).clicked {
                state.remove_unknown(row, &field);
            }
            Label::new(text).mono().show(ui);
        });
    }
}

// ── the dialogs ──────────────────────────────────────────────────────────

impl TableDialog {
    fn new_row(state: &TableEditorState, like: Option<String>) -> Self {
        let free = |key: &String| state.wrong_key(key).is_none();
        let key = like.as_ref().and_then(|like| {
            let mut keys = (2..).map(|number| format!("{like}_{number}")).take(1000);
            keys.find(free)
        });
        Self::NewRow {
            key: key.unwrap_or_default(),
            like,
            just_opened: true,
        }
    }
}

fn dialog(ui: &mut Ui, state: &mut TableEditorState) {
    let Some(mut dialog) = state.dialog.take() else {
        return;
    };
    let next = match &mut dialog {
        TableDialog::NewRow { .. } => new_row_dialog(ui, &mut dialog, state),
        TableDialog::Csv { .. } => csv_dialog(ui, &mut dialog, state),
        TableDialog::Import { .. } => return import_dialog(ui, dialog, state),
    };
    match next {
        Next::Stay => state.dialog = Some(dialog),
        Next::Close => ui.ctx_mut().clear_focus(),
        Next::Open(next) => {
            ui.ctx_mut().clear_focus();
            state.dialog = Some(next);
        }
    }
}

enum Next {
    Stay,
    Close,
    Open(TableDialog),
}

fn new_row_dialog(ui: &mut Ui, dialog: &mut TableDialog, state: &mut TableEditorState) -> Next {
    let TableDialog::NewRow {
        key,
        like,
        just_opened,
    } = dialog
    else {
        return Next::Close;
    };
    let title = match like {
        Some(like) => format!("Copy {like}"),
        None => "Add Row".into(),
    };
    let texts = [
        &*title,
        "Add",
        "Key of the new row. It cannot be changed later.",
    ];
    let answer = name_dialog(
        ui,
        texts,
        &mut (&mut *key, just_opened),
        |(key, just_opened)| (key, just_opened),
        |(key, _)| match state.wrong_key(key) {
            _ if key.is_empty() => NameState::Incomplete,
            Some(wrong) => NameState::Blocked(wrong),
            None => NameState::Free,
        },
    );
    match answer {
        None => Next::Stay,
        Some(NameAnswer::Cancel) => Next::Close,
        Some(NameAnswer::Save | NameAnswer::Replace) => {
            let done = state.add_row(key, like.as_deref());
            tell(state, done);
            Next::Close
        }
    }
}

fn csv_dialog(ui: &mut Ui, dialog: &mut TableDialog, state: &mut TableEditorState) -> Next {
    let TableDialog::Csv {
        file,
        writes,
        just_opened,
    } = dialog
    else {
        return Next::Close;
    };
    let writes = *writes;
    let texts = match writes {
        true => [
            "Export CSV",
            "Export",
            "File, from the folder of the project:",
        ],
        false => [
            "Import CSV",
            "Read",
            "File, from the folder of the project:",
        ],
    };
    let answer = name_dialog(
        ui,
        texts,
        &mut (&mut *file, just_opened),
        |(file, just_opened)| (file, just_opened),
        |(file, _)| {
            let path = Path::new(file.trim());
            let ending = path.extension().map(|it| it.to_ascii_lowercase());
            match (ending.is_some_and(|it| it == "csv"), path.is_file()) {
                (false, _) if path.as_os_str().is_empty() => NameState::Incomplete,
                (false, _) => NameState::Blocked("The name has to end in .csv.".into()),
                (true, true) if writes => {
                    NameState::Taken(format!("{} is there already. Replace it?", path.display()))
                }
                (true, false) if !writes => {
                    NameState::Blocked(format!("There is no file {}.", path.display()))
                }
                _ => NameState::Free,
            }
        },
    );
    let path = PathBuf::from(file.trim());
    match answer {
        None => Next::Stay,
        Some(NameAnswer::Cancel) => Next::Close,
        Some(_) if writes => {
            let done = export(state, &path);
            let done = done.map(|()| format!("Wrote {}", path.display()));
            state.messages.push(done);
            Next::Close
        }
        Some(_) => Next::Open(TableDialog::Import {
            file: path.display().to_string(),
            found: read(state, &path),
        }),
    }
}

/// Makes the text first: a file that is there stays as it is if there can be none.
fn export(state: &TableEditorState, path: &Path) -> Result<(), String> {
    let text = table_csv::write(state.table()).map_err(|mistakes| {
        let mistakes: Vec<_> = mistakes.iter().map(Mistake::to_string).collect();
        format!("No CSV file was written: {}", mistakes.join("; "))
    })?;
    let failed = |error: std::io::Error| format!("{}: {error}", path.display());
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    crate::engine::utils::atomic_file::atomic_write(path, &text).map_err(failed)
}

fn read(state: &TableEditorState, path: &Path) -> Result<Preview, Vec<String>> {
    let bytes = std::fs::read(path).map_err(|error| vec![error.to_string()])?;
    let text = String::from_utf8(bytes).map_err(|_| {
        vec!["It is no UTF-8 text. In a spreadsheet, save it as \"CSV UTF-8\".".to_string()]
    })?;
    let lines = |mistakes: Vec<Mistake>| mistakes.iter().map(Mistake::to_string).collect();
    state.read_csv(&text).map_err(lines)
}

/// What an import does, for the user to say yes to.
fn summary(preview: &Preview) -> String {
    let import = &preview.import;
    let mut lines = vec![format!(
        "Rows: {} changed, {} new, {} removed.",
        import.changed,
        import.new,
        import.gone.len()
    )];
    if !import.gone.is_empty() {
        let mut gone = import.gone[..import.gone.len().min(MOST_LINES)].join(", ");
        if import.gone.len() > MOST_LINES {
            gone += &format!(" and {} more", import.gone.len() - MOST_LINES);
        }
        lines.push(format!("Not in the file: {gone}"));
    }
    lines.join("\n")
}

fn import_dialog(ui: &mut Ui, dialog: TableDialog, state: &mut TableEditorState) {
    let TableDialog::Import { file, found } = dialog else {
        return;
    };
    let text = match &found {
        Ok(preview) => summary(preview),
        Err(wrong) => {
            let mut lines = vec![format!(
                "Nothing was changed. {}:",
                count(wrong.len(), "mistake")
            )];
            lines.extend(wrong.iter().take(MOST_LINES).cloned());
            if wrong.len() > MOST_LINES {
                lines.push(format!("and {} more", wrong.len() - MOST_LINES));
            }
            lines.join("\n")
        }
    };
    let (mut takes, mut closes) = (false, ui.ctx().input.key_pressed(Key::Escape));
    dialog_window(&format!("Import {file}"), 460.0).show(ui, |ui| {
        message_lines(ui, &text);
        ui.name_next("result");
        let at = Rect::from_min_size(ui.cursor(), Vec2::ZERO);
        ui.record(Id::new("table_import_result"), WidgetKind::Label, &text, at);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let close = match found.is_ok() {
                true => {
                    let import = Button::new("Import").primary().min_size(BUTTON_SIZE);
                    takes = import.show(ui).clicked;
                    ui.add_space(8.0);
                    Button::new("Cancel").ghost()
                }
                false => Button::new("Close").primary(),
            };
            closes |= close.min_size(BUTTON_SIZE).show(ui).clicked;
        });
    });
    if !takes && !closes {
        state.dialog = Some(TableDialog::Import { file, found });
        return;
    }
    ui.ctx_mut().clear_focus();
    if let (true, Ok(preview)) = (takes, found) {
        let done = state.import(preview);
        state
            .messages
            .push(done.map(|()| format!("Imported {file}")));
    }
}
