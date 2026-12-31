//! The tab of a `.table` file: the grid with all rows beside the details of the marked one,
//! and the dialogs for a new key and for CSV files. It says which click or key asks for what;
//! `table_editor` does it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers};
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::FontFamily;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    context_menu_at, context_menu_opens, decimals_of, format_number, group_digits,
    show_tooltip_for, Button, ButtonBar, Checkbox, Column, ComboBox, DragValue, EmptyState,
    EyedropperState, FormRow, KeyCaps, Label, Note, Popup, ScrollArea, SelectableValue, SortDir,
    Table, TextEdit, Tooltip,
};
use game_shared::table::{inner_kind, Mistake};
use schema::{Angle, Case, Field, Kind, Name, Value};

use super::asset_browser::{AssetBrowserPanel, BrowserKind};
use super::dialogs_crusty::{
    dialog_window, file_dialog, message_lines, name_dialog, NameAnswer, NameState,
};
use super::document_frame::{section, section_named, DocumentFrame, Part};
use super::path_field::Browse;
use super::pick_list::line_text;
use super::property_panel::beside_bars;
use super::row_layout::{center_checkbox, sentence, FIELD_H, MARGIN};
use super::rows::{field_label, Colors, Object, Objects, Request, Rows};
use super::search_field::{search_field, SEARCH_H};
use super::table_csv::{self, text_of};
use super::table_editor::{
    ability_kind, uses_field, CellId, OpenCell, Preview, SortBy, TableDialog, TableEditorState,
};
use super::theme::Palette;
use crate::engine::assets::asset_type::AssetType;

const TOOLBAR_H: f32 = 34.0;
const STRIP_H: f32 = 30.0;
const ROW_H: f32 = 40.0;
const HEADER_H: f32 = 28.0;
const KEY_W: f32 = 106.0;
const CELL_PAD: f32 = 6.0;
/// The least of the field that searches the rows.
const SEARCH_LEAST: f32 = 80.0;
/// How much of the ground of a field a cell has while nobody is at its row.
const REST_GROUND: f32 = 0.45;

/// The rows of the details are no wider: a number needs no slider across the screen.
const DETAILS_W: f32 = 560.0;
/// The rows of a list in a dialog that are to be seen at once.
const LIST_ROWS: usize = 12;
const IMPORT_W: f32 = 520.0;
/// All of that dialog but the list, with some space around it.
const IMPORT_REST_H: f32 = 180.0;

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
    /// Ask for the key of a copy of the marked row.
    Duplicate,
    /// Take the marked row out.
    Delete,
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
    state.mark_only_row();
    let input = &ui.ctx().input;
    let is_pressed = input.pointer_down || input.pointer_pressed || input.pointer_released;
    let has_open = state.open_cell().is_some();
    state.hold_order(is_pressed || has_open);
    // Whether a text field has them is not known yet in this frame.
    let are_back = std::mem::take(&mut state.keys_are_back);
    let is_typing = ui.ctx().text_was_focused() && !are_back;
    let has_keys = focused && !ui.ctx().input_blocked_by_modal();
    let step = take_tab(ui, state, has_keys, is_typing);
    let has_keys = has_keys && !is_typing;
    ui.run_at(rect, Direction::TopDown, id, options, |ui| {
        let path = state.path.clone();
        let selection = state
            .selected()
            .filter(|_| !state.is_one_row())
            .and_then(|key| {
                let (index, (_, value)) = state
                    .table()
                    .rows()
                    .iter()
                    .enumerate()
                    .find(|(_, (k, _))| k == key)?;
                let name = match value.field("name") {
                    Some(Value::Text(name)) if !name.is_empty() => name.clone(),
                    _ => key.to_owned(),
                };
                let (icon, tint) = kind_icon(value);
                let subtitle = format!(
                    "Row {} of {}",
                    group_digits((index + 1) as u64),
                    stem(&path)
                );
                Some((name, subtitle, icon, tint))
            });
        let frame = DocumentFrame {
            path: &path,
            kind: BrowserKind::of_type(AssetType::Table),
            icons,
            part: selection.as_ref().map(|(name, kind, icon, color)| Part {
                name,
                kind,
                icon,
                color: *color,
            }),
            hints: &[
                ("F2", "Edit"),
                ("Tab", "Next cell"),
                ("Ctrl+D", "Duplicate row"),
                ("Ctrl+Del", "Delete row"),
                ("", "Drag a number to change it"),
                ("", "Click a heading to sort"),
            ],
        };
        let acts = if state.is_one_row() {
            toolbar(ui, icons, state);
            strips(ui, state);
            frame.pinned(
                ui,
                state,
                |ui, state| details(ui, id, icons, assets, state),
                row_actions,
            );
            Vec::new()
        } else {
            frame.split(
                ui,
                rect,
                state,
                |ui, _, state| {
                    toolbar(ui, icons, state);
                    strips(ui, state);
                    // A warning adds widgets above the table. Give the grid its
                    // own IDs so its scroll position, list and open cell survive.
                    ui.run_at(
                        Rect::from_min_size(ui.cursor(), ui.available_size()),
                        Direction::TopDown,
                        id.with("grid"),
                        options,
                        |ui| grid(ui, state, has_keys, step, icons),
                    )
                    .0
                },
                |ui, state| {
                    let mut body = |ui: &mut Ui, state: &mut TableEditorState| {
                        details(ui, id, icons, assets, state)
                    };
                    if selection.is_some() {
                        frame.pinned(ui, state, body, row_actions);
                    } else {
                        frame.details(ui, ui.available(), |ui| body(ui, state));
                    }
                },
            )
        };
        for act in acts {
            act.run(state);
        }
        if has_keys && handle_shortcuts {
            shortcuts(ui, state);
            let input = &ui.ctx().input;
            wants_save = input.modifiers == Modifiers::CTRL && input.key_pressed(Key::Char('s'));
        }
        dialog(ui, state);
    });
    let is_here = ui.contains_pointer(rect);
    let input = &ui.ctx().input;
    // A press on another tab hides this one before the release.
    state.is_pressed = input.pointer_down && (state.is_pressed || input.pointer_pressed && is_here);
    state.is_busy = state.is_pressed || ui.ctx().text_focused() || ui.ctx().modal_any_open();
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
            Act::Duplicate => {
                if let Some(row) = state.selected().map(String::from) {
                    state.leave_cell();
                    state.dialog = Some(TableDialog::new_row(state, Some(row)));
                }
            }
            Act::Delete => {
                if let Some(row) = state.selected().map(String::from) {
                    state.remove_row(&row);
                }
            }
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

fn toolbar(ui: &mut Ui, icons: &HashMap<String, TextureId>, state: &mut TableEditorState) {
    let style = ui.style();
    let bar = ui.allocate(Vec2::new(ui.available().width(), TOOLBAR_H));
    ui.painter().rect_filled(bar, 0.0, style.palette.header);
    let options = UiOptions {
        padding: Vec2::new(MARGIN, (TOOLBAR_H - SEARCH_H) * 0.5),
        spacing: 4.0,
    };
    let h = style.metrics.control_height;
    let button = |icon: &str, tip: &str| {
        Button::new("")
            .icon(icons.get(icon).copied())
            .ghost()
            .exact_size(Vec2::splat(h))
            .tooltip(tip)
    };
    let is_wrong = !state.mistakes().is_empty();
    let publish = state.publish.as_ref().map(|can| {
        let why = match can {
            _ if state.is_dirty() || state.is_editing() => Some("Save the table first"),
            _ if state.disk().is_some() => {
                Some("The file has changed: choose above the rows first")
            }
            _ if is_wrong => Some("The table has mistakes"),
            Err(why) => Some(why.as_str()),
            Ok(_) => None,
        };
        let server = can.as_deref().unwrap_or("the server of the Play settings");
        let tip = format!(
            "Publish to Server\nGives the saved table to the server that runs at {server}. \
             Players get it at once"
        );
        Button::new("Publish to Server").tooltip(tip).blocked(why)
    });
    // The end first: it keeps its room in a narrow panel.
    let publish_w = publish
        .as_ref()
        .map_or(0.0, |it| it.desired_size(ui).x + options.spacing);
    let end_w = h + publish_w + MARGIN * 2.0;
    let end = Rect::from_min_max(Pos2::new(bar.max.x - end_w, bar.min.y), bar.max);
    let id = ui.alloc_id("end");
    ui.run_at(end, Direction::LeftToRight, id, options, |ui| {
        if let Some(publish) = publish {
            ui.name_next("Publish");
            state.wants_publish |= publish.show(ui).clicked;
        }
        ui.name_next("more");
        let popup = id.with("csv");
        let tip = match state.is_one_row() {
            true => "More\nImport or export CSV",
            false => "More\nDuplicate or delete the marked row, import or export CSV",
        };
        let more = button("more", tip).open(Popup::is_open(ui, popup)).show(ui);
        if more.clicked {
            Popup::toggle(ui, popup);
        }
        Popup::new(popup, more.rect, 172.0).show(ui, |ui| {
            let has_row = state.selected().is_some();
            if !state.is_one_row() {
                if duplicate_item(ui, has_row) {
                    Act::Duplicate.run(state);
                }
                ui.separator();
            }
            for (name, label, writes) in [
                ("Export", "Export CSV…", true),
                ("Import", "Import CSV…", false),
            ] {
                ui.name_next(name);
                if ui.menu_item(label) {
                    state.leave_cell();
                    state.dialog = Some(TableDialog::Csv {
                        file: format!("exports/{}.csv", stem(&state.path)),
                        writes,
                        just_opened: true,
                    });
                }
            }
            if !state.is_one_row() {
                ui.separator();
                if delete_item(ui, has_row) {
                    Act::Delete.run(state);
                }
            }
        });
    });
    if state.is_one_row() {
        return;
    }
    let start = Rect::from_min_max(bar.min, Pos2::new(end.min.x, bar.max.y));
    let id = ui.alloc_id("start");
    ui.run_at(start, Direction::LeftToRight, id, options, |ui| {
        ui.set_clip(ui.clip_rect().intersect(start));
        ui.name_next("Add");
        let add = Button::add(ui, "Add").tooltip("Add Row (Insert)");
        if add.show(ui).clicked {
            state.leave_cell();
            state.dialog = Some(TableDialog::new_row(state, None));
        }
        ui.add_space(4.0);
        let wrong = state.mistakes().len();
        let mistakes = count(wrong, "mistake");
        let tip = format!("{mistakes}: see only their rows");
        let only = Button::new(&mistakes)
            .icon(icons.get("warning").copied())
            .tooltip(tip);
        let only = only.toggled(state.view.only_mistakes);
        let has_only = wrong > 0 || state.view.only_mistakes;
        let of = |state: &mut TableEditorState| {
            let (all, shown) = (state.table().rows().len(), state.shown().len());
            match shown == all {
                true => count(all, "row"),
                false => format!("{} of {}", group_digits(shown as u64), count(all, "row")),
            }
        };
        // The filter gives way to what comes after it.
        let text = of(state);
        let font = style.fonts.body;
        let text_w = ui.painter().measure_text(&text, font, None).x;
        let only_w = if has_only {
            only.desired_size(ui).x + 4.0
        } else {
            0.0
        };
        // What the grid has no room for is said here, where its columns are chosen.
        let chosen = state.chosen_columns();
        let more = chosen.len() - state.columns().len();
        let columns = Button::new("Columns").caret();
        let columns_w = columns.desired_size(ui).x + 12.0;
        let width_of = |ui: &mut Ui, text: &str| ui.painter().measure_text(text, font, None).x;
        // With the gaps between them.
        let rest = start.max.x - ui.cursor().x - only_w - MARGIN - columns_w - SEARCH_LEAST - 16.0;
        // In a narrow tab the number of rows gives way first, then the words get short.
        let long = match more {
            0 => String::new(),
            1 => "1 more column".to_string(),
            more => format!("{more} more columns"),
        };
        let short = format!("{more} more");
        let more_text = match more {
            0 => String::new(),
            _ if width_of(ui, &long) + 8.0 <= rest => long.clone(),
            _ => short,
        };
        let more_w = match more {
            0 => 0.0,
            _ => width_of(ui, &more_text) + 8.0,
        };
        let has_count = text_w + 16.0 + more_w <= rest;
        let count_w = if has_count { text_w + 16.0 } else { 0.0 };
        let show_columns = more_w <= rest;
        let room = match show_columns {
            true => rest + SEARCH_LEAST - more_w - count_w,
            false => rest + SEARCH_LEAST + columns_w - count_w,
        };
        let mut filter = std::mem::take(&mut state.view.filter);
        let width = room.clamp(SEARCH_LEAST, 180.0);
        search_field(ui, "filter", &mut filter, "Search rows", width);
        state.view.filter = filter;
        ui.add_space(4.0);
        let text = of(state);
        ui.name_next("count");
        let label = Label::new(text).color(style.palette.text_secondary);
        // A script reads it also where it has no room.
        match has_count {
            true => _ = centered(ui, |ui| label.show(ui)),
            false => {
                let nowhere = Rect::from_min_size(ui.cursor(), Vec2::ZERO);
                let id = ui.alloc_id("count");
                ui.record(id, WidgetKind::Label, &of(state), nowhere);
            }
        }
        if show_columns {
            ui.add_space(12.0);
            let list = ui.alloc_id("columns");
            ui.name_next("Columns");
            let columns = columns
                .open(Popup::is_open(ui, list))
                .tooltip("Columns\nWhich fields of a row the grid shows")
                .show(ui);
            if columns.clicked {
                Popup::toggle(ui, list);
            }
            column_list(ui, list, columns.rect, state);
            if more > 0 {
                ui.name_next("more columns");
                let label = Label::new(&more_text).color(style.palette.text_secondary);
                let said = centered(ui, |ui| label.show(ui));
                let names: Vec<String> = chosen[chosen.len() - more..]
                    .iter()
                    .map(|field| field_label(field))
                    .collect();
                let tip = format!(
                    "{long}\nNo room for {}. Make the tab wider, or take others out in Columns",
                    names.join(", ")
                );
                Tooltip::new(tip).show_for(ui, said.rect);
            }
        }
        if has_only {
            ui.name_next("mistakes");
            if only.show(ui).clicked {
                state.view.only_mistakes ^= true;
            }
        }
    });
}

/// The list with a check for each column. The first one names the row and stays.
fn column_list(ui: &mut Ui, id: Id, button: Rect, state: &mut TableEditorState) {
    let all = state.all_columns();
    let shown = state.columns().len();
    let chosen = state.chosen_columns();
    Popup::new(id, button, 200.0).show(ui, |ui| {
        for field in all.iter().skip(1) {
            let mut is_on = !state.is_hidden(&field.key);
            let place = chosen.iter().position(|it| it.key == field.key);
            let note = place.filter(|at| *at >= shown).map(|_| "no room");
            ui.name_next(&field.key);
            if ui.menu_check(&field_label(field), note, &mut is_on) {
                state.hide_column(&field.key, !is_on);
            }
        }
        if chosen.len() < all.len() {
            ui.separator();
            ui.name_next("all");
            if ui.menu_item("Show All") {
                for field in &all {
                    state.hide_column(&field.key, false);
                }
            }
        }
    });
}

/// "Duplicate Row" in a menu. It is off while no row is marked.
fn duplicate_item(ui: &mut Ui, has_row: bool) -> bool {
    let why = (!has_row).then_some("Select a row first");
    ui.name_next("Duplicate");
    ui.menu_item_blocked("Duplicate Row", Some("Ctrl+D"), why)
}

/// "Delete Row" in a menu: its last entry, after a divider.
fn delete_item(ui: &mut Ui, has_row: bool) -> bool {
    let why = (!has_row).then_some("Select a row first");
    ui.name_next("Delete");
    ui.menu_item_danger("Delete Row", Some("Ctrl+Del"), why)
}

fn count(number: usize, what: &str) -> String {
    let end = if number == 1 { "" } else { "s" };
    format!("{} {what}{end}", group_digits(number as u64))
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
        let text = format!("The game reads Content/{right}, and not this file.");
        strip(ui, "other place", &text, &[]);
    }
    if let Some(wrong) = state.open_cell().and_then(|cell| cell.wrong.as_deref()) {
        Note::new(wrong).warning().show(ui);
    }
    let mistakes = state.mistakes();
    if let Some(mistake) = mistakes.iter().find(|it| it.row.is_none()) {
        strip(ui, "whole file", &mistake.to_string(), &[]);
    }
    let Some(disk) = state.disk() else {
        return;
    };
    let (text, answers): (_, &[&str]) = match disk.error() {
        Some(error) => (
            format!("The file changed on disk, and cannot be read: {error}"),
            &["Keep Mine"],
        ),
        None => {
            let text = match state.is_dirty() {
                true => "The file changed on disk, and you have unsaved changes.",
                false => "The file changed on disk while you edit it.",
            };
            (text.into(), &["Reload", "Keep Mine"])
        }
    };
    match strip(ui, "changed on disk", &text, answers) {
        Some("Reload") => {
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
    let mut x = bar.min.x + MARGIN;
    if let Some(icon) = ui.ctx().icons.warning {
        super::icons::paint_icon(ui, icon, Pos2::new(x + 8.0, bar.center().y), 16.0, warning);
        x += 22.0;
    }
    let room = (bar.max.x - answers_w - MARGIN * 2.0 - x).max(0.0);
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
            button.show(ui).clicked
        });
        clicked.copied().last()
    });
    clicked
}

// ── the grid ─────────────────────────────────────────────────────────────

/// Whether the grid has the keyboard, if no text field has it: a box in the details can.
fn is_ours(ui: &Ui, state: &TableEditorState) -> bool {
    let focused = ui.ctx().memory.focused_widget;
    focused.is_none() || focused == state.list
}

/// Tab goes from cell to cell, and not on to another widget. By how many fields.
fn take_tab(
    ui: &mut Ui,
    state: &mut TableEditorState,
    has_keys: bool,
    is_typing: bool,
) -> Option<isize> {
    let is_open = state.open_cell().is_some_and(|open| open.has_keys);
    let is_free = !is_typing && is_ours(ui, state);
    let is_free = is_free && !state.is_one_row() && state.selected().is_some();
    if !has_keys || !(is_open || is_free) {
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
    /// The marked one opens its list.
    opens_list: bool,
    keyboard: bool,
    list: std::cell::Cell<Option<Id>>,
}

impl<'a> Cells<'a> {
    fn new(marked: Option<&'a CellId>, all: &'a [Mistake], opens_list: bool) -> Self {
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
            opens_list,
            keyboard: false,
            list: Default::default(),
        }
    }
}

fn grid(
    ui: &mut Ui,
    state: &mut TableEditorState,
    has_keys: bool,
    step: Option<isize>,
    icons: &HashMap<String, TextureId>,
) -> Vec<Act> {
    let chosen = state.chosen_columns();
    let joined = chosen.first().is_some_and(|field| field.key == "name");
    let offset = usize::from(!joined);
    let abilities = state.abilities();
    let font = ui.style().fonts.body;
    let name_width = joined.then(|| {
        state.name_width(font, |name| {
            ui.painter()
                .measure_text_family(name, font, None, FontFamily::Medium)
                .x
        })
    });
    // As many columns as have room, whole, and what is left over goes between them.
    let least: Vec<f32> = chosen
        .iter()
        .map(|field| match field.key == "name" {
            true => name_width.unwrap_or(116.0),
            false => width_of(field),
        })
        .collect();
    let key_w = if joined { 0.0 } else { KEY_W };
    let widths = fit(&least, ui.available().width() - ScrollArea::GUTTER - key_w);
    state.fit_columns(widths.len());
    let fields = state.columns();
    // A key is for the grid as it was when it was pressed.
    let is_new = state.open_cell().is_some_and(|open| open.is_new);
    if has_keys && !is_new {
        let count = state.shown().len();
        grid_keys(ui, state, count);
    }
    let shown = state.shown();
    let mistakes = state.mistakes();
    let opens_list = std::mem::take(&mut state.opens_list);
    let mut open = state.take_open();
    let mut is_drawn = false;
    let mut leave = None;

    let marked = state.marked.clone();
    let reveal = state.reveal.take();
    let is_row_only = std::mem::take(&mut state.reveals_row_only);
    let mut cells = Cells::new(marked.as_ref(), &mistakes, opens_list);
    let focus = ui.alloc_id("keyboard navigation");
    if ui.ctx().input.pointer_pressed {
        ui.ctx_mut().memory.data_insert(focus, false);
    } else if step.is_some()
        || has_keys && is_ours(ui, state) && !ui.ctx().input.key_presses.is_empty()
    {
        ui.ctx_mut().memory.data_insert(focus, true);
    }
    cells.keyboard = has_keys
        && is_ours(ui, state)
        && ui
            .ctx()
            .memory
            .data_get::<bool>(focus)
            .copied()
            .unwrap_or_default();
    let rows = state.table().rows();
    let place = |key: &str| shown.iter().position(|&at| rows[at].0 == key);
    // A warning strip or resize can hide the last visible row. Keep its
    // editor alive without fighting deliberate scrolling in later frames.
    let height = ui.available_size().y;
    let size_id = ui.alloc_id("grid height");
    let shrank = ui
        .ctx()
        .memory
        .data_get::<f32>(size_id)
        .is_some_and(|last| height < *last);
    ui.ctx_mut().memory.data_insert(size_id, height);
    let mut reveal_row = reveal.as_deref().and_then(place);
    if shrank && reveal_row.is_none() {
        reveal_row = open.as_ref().and_then(|cell| place(&cell.cell.0));
    }
    let column = marked.as_ref().filter(|_| reveal.is_some() && !is_row_only);
    let column = column.and_then(|(_, name)| fields.iter().position(|it| it.key == *name));

    let sort = state.view.sort.as_ref().map(|(by, is_down)| {
        let column = match by {
            SortBy::Key => 0,
            SortBy::Field(name) => {
                fields.iter().position(|it| it.key == *name).unwrap_or(0) + offset
            }
        };
        let down = SortDir::Descending;
        (column, if *is_down { down } else { SortDir::Ascending })
    });
    let room = ui.available();
    let mut table = Table::new("rows")
        .striped(false)
        .row_height(ROW_H)
        .max_height(room.height() - HEADER_H)
        .max_width(room.width())
        .sort(sort)
        .reveal_row(reveal_row)
        .reveal_column(column.map(|at| at + offset));
    if !joined {
        table = table.column(sortable("Key", KEY_W).help("Unique identifier for the row"));
    }
    for (field, width) in fields.iter().zip(&widths) {
        let col = sortable(field_label(field), *width)
            .help(column_help(field, abilities))
            .numeric(is_number(field));
        table = table.column(col);
    }

    let mut acts = Vec::new();
    let mut menu = None;
    let output = ui.named("rows", |ui| {
        table.show(ui, |body| {
            body.rows_named(
                shown.len(),
                |at| rows[shown[at]].0.clone(),
                |at, row| {
                    let (key, value) = &rows[shown[at]];
                    row.background(|ui, rect| {
                        if let Some(at) = context_menu_opens(ui, rect) {
                            menu = Some((key.clone(), at));
                        }
                        let style = ui.style();
                        if marked.as_ref().is_some_and(|(marked, _)| marked == key) {
                            ui.painter().selected_row(rect, 0.0, &style);
                        }
                        if !marked.as_ref().is_some_and(|(marked, _)| marked == key)
                            && ui.contains_pointer(rect)
                        {
                            ui.painter().hovered_row(rect, 0.0, &style);
                        }
                    });
                    if !joined {
                        row.cell(|ui| {
                            key_cell(ui, &cells, key, fields.first().copied(), &mut acts)
                        });
                    }
                    for field in &fields {
                        row.cell(|ui| {
                            if abilities && !uses_field(value, &field.key) {
                                let r = ui.available();
                                let dim = ui.style().palette.text_secondary;
                                line_text(ui, r.max.x - 12.0, r, 12.0, "–", dim);
                                return;
                            }
                            let mut area = ui.available();
                            let is_name = joined && field.key == "name";
                            if is_name
                                && !open
                                    .as_ref()
                                    .is_some_and(|it| it.cell.0 == *key && it.cell.1 == field.key)
                            {
                                let (icon, tint) = kind_icon(value);
                                if let Some(icon) = icons.get(icon) {
                                    let center = Pos2::new(area.min.x + 14.0, area.center().y);
                                    let tile = Rect::from_center_size(center, Vec2::splat(28.0));
                                    let bg = ui.style().palette.panel.lerp(tint, 0.12);
                                    ui.painter().rect_filled(tile, 6.0, bg);
                                    super::icons::paint_icon(ui, *icon, center, 20.0, tint);
                                    area.min.x += 34.0;
                                }
                                let key_area = Rect::from_min_max(
                                    Pos2::new(area.min.x, area.center().y + 1.0),
                                    area.max,
                                );
                                area.max.y = key_area.min.y;
                                let id = ui.alloc_id("row key");
                                ui.run_at(
                                    key_area,
                                    Direction::TopDown,
                                    id,
                                    UiOptions {
                                        padding: Vec2::ZERO,
                                        spacing: 0.0,
                                    },
                                    |ui| key_cell(ui, &cells, key, Some(field), &mut acts),
                                );
                            } else {
                                area = Rect::from_center_size(
                                    area.center(),
                                    Vec2::new(area.width(), ui.style().metrics.control_height),
                                );
                            }
                            let id = ui.alloc_id("value");
                            ui.run_at(
                                area,
                                Direction::TopDown,
                                id,
                                UiOptions {
                                    padding: Vec2::ZERO,
                                    spacing: 0.0,
                                },
                                |ui| {
                                    let is_open = |it: &&mut OpenCell| {
                                        it.cell.0 == *key && it.cell.1 == field.key
                                    };
                                    match open.as_mut().filter(is_open) {
                                        Some(open) => {
                                            is_drawn = true;
                                            leave = open_cell(ui, open, field);
                                            if open.has_keys && marked.as_ref() != Some(&open.cell)
                                            {
                                                // Somebody came back to a text that was wrong.
                                                acts.push(Act::Mark(open.cell.clone()));
                                            }
                                        }
                                        None => {
                                            let at = (&**key, *field);
                                            cell(
                                                ui,
                                                &cells,
                                                at,
                                                value.field(&field.key),
                                                &mut acts,
                                            );
                                        }
                                    }
                                },
                            );
                        });
                    }
                },
            );
        })
    });

    // The menu of a row. A press of the right button marks the row first: the menu is
    // about that one.
    let open_at = menu.as_ref().map(|(_, at)| *at);
    if let Some((key, _)) = menu {
        let field = marked.as_ref().map(|(_, field)| field.clone());
        if let Some(field) = field.or_else(|| fields.first().map(|it| it.key.clone())) {
            acts.push(Act::Mark((key, field)));
        }
    }
    if !state.is_one_row() {
        context_menu_at(ui, "row menu", open_at, |ui| {
            if duplicate_item(ui, true) {
                acts.push(Act::Duplicate);
            }
            ui.separator();
            if delete_item(ui, true) {
                acts.push(Act::Delete);
            }
        });
    }

    if shown.is_empty() {
        let filtered = !state.view.filter.is_empty() || state.view.only_mistakes;
        let searched = !state.view.filter.trim().is_empty() && !state.view.only_mistakes;
        let empty = match (filtered, searched) {
            (_, true) => EmptyState::nothing_matches(&state.view.filter),
            (true, _) => EmptyState::new("No matching rows").button(Button::new("Clear Filters")),
            (false, _) => EmptyState::new("No rows yet").button(Button::new("Add Row")),
        };
        let rest = Rect::from_min_max(ui.cursor(), room.max);
        if empty.show(ui, rest) {
            if filtered {
                state.view.filter.clear();
                state.view.only_mistakes = false;
            } else {
                state.dialog = Some(TableDialog::new_row(state, None));
            }
        }
    }
    let sorted = output.sort.map(|(column, dir)| {
        let by = match column.checked_sub(offset) {
            None => SortBy::Key,
            Some(at) => SortBy::Field(fields[at].key.clone()),
        };
        (by, dir == SortDir::Descending)
    });
    state.view.sort = sorted;
    state.list = cells.list.get();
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
                state.keys_are_back = has_open;
                state.step_mark(step);
                if has_open {
                    open_marked(state);
                }
            }
        }
        (None, Some(Leave::Enter)) => {
            if state.close_cell() {
                state.keys_are_back = true;
                state.move_mark(1, 0);
            } else if let Some(open) = state.open_cell() {
                // It goes on in there.
                open.is_new = true;
            }
        }
        (None, Some(Leave::Escape)) => {
            state.keys_are_back = true;
            state.drop_cell();
        }
        (None, Some(Leave::Click)) => _ = state.close_cell(),
        (None, None) if is_gone => {
            ui.ctx_mut().clear_focus();
            state.leave_cell();
        }
        (None, None) => {}
    }
    acts
}

/// The widths of the columns that have room in `room`, the first of them always: each
/// whole, and what is left over shared between all but the first, which fits its names.
/// None grows by more than half.
fn fit(least: &[f32], room: f32) -> Vec<f32> {
    let mut used = 0.0;
    let fits = |width: &&f32| {
        used += **width;
        used <= room
    };
    let count = least
        .iter()
        .take_while(fits)
        .count()
        .max(1)
        .min(least.len());
    let mut widths = least[..count].to_vec();
    let spare = room - widths.iter().sum::<f32>();
    if count > 1 && spare > 0.0 {
        let each = spare / (count - 1) as f32;
        for width in &mut widths[1..] {
            *width += each.min(*width * 0.5).floor();
        }
    }
    widths
}

/// Its values are numbers that one compares: at the right edge, the unit after them.
fn is_number(field: &Field) -> bool {
    let kind = inner_kind(&field.kind);
    matches!(kind, Kind::Int(_) | Kind::F32 | Kind::Angle(_)) && field.key != "slot"
}

fn sortable(header: impl Into<String>, width: f32) -> Column {
    Column::new(header, width)
        .min_width(64.0)
        .sortable(true)
        .resizable(true)
}

fn column_unit(field: &Field) -> &str {
    match inner_kind(&field.kind) {
        // As they are in the file.
        Kind::Angle(Angle::Radians) => "rad",
        Kind::Angle(Angle::Degrees) => "\u{b0}",
        _ => &field.unit,
    }
}

fn column_help(field: &Field, abilities: bool) -> &str {
    if !abilities {
        return &field.help;
    }
    match &*field.key {
        "name" => "Name shown to the player. The key below identifies this ability in the game.",
        "slot" => "Number key that casts the ability. Choose a unique slot from 1 to 4.",
        "kind" => "Determines the effect and targeting rules. Must match the ability key.",
        "amount" => "Health restored by Heal, or damage dealt to each target.",
        "cooldown_secs" => {
            "Seconds before using this ability again. Zero uses only the global cooldown."
        }
        "mana_cost" => "Mana spent on each cast.",
        "cast_secs" => "Time to finish a projectile or healing cast, in seconds.",
        "range_m" => "Target distance, or the radius around the caster for Nova.",
        "projectile_speed_mps" => "Distance the projectile travels each second.",
        _ => &field.help,
    }
}

fn kind_icon(row: &Value) -> (&'static str, Color) {
    kind_icon_for(ability_kind(row).unwrap_or_default())
}

fn kind_icon_for(name: &str) -> (&'static str, Color) {
    let (icon, hue) = match name {
        "Strike" => ("node-event", 0),
        "Projectile" => ("particles", 1),
        "NovaAoe" | "Nova AoE" | "Nova aoe" | "Nova Aoe" => ("point-light", 2),
        "Heal" => ("add", 5),
        _ => ("list-view", 6),
    };
    (icon, super::theme::ramp()[hue].bright)
}

/// The least that a column needs for its heading and its values.
fn width_of(field: &Field) -> f32 {
    if field.key == "slot" {
        return 64.0;
    }
    let least = match inner_kind(&field.kind) {
        Kind::Text => 116.0,
        Kind::Bool => 72.0,
        // The longest name of a case, its dot and the arrow of the list.
        Kind::Type(_) => 128.0,
        _ => 88.0,
    };
    // Room for the mark of the sort.
    (field_label(field).chars().count() as f32 * 6.7 + 24.0).max(least)
}

fn key_cell(ui: &mut Ui, cells: &Cells, key: &str, first: Option<&Field>, acts: &mut Vec<Act>) {
    let wrong = cells.mistakes.get(&(key, None)).copied();

    let style = ui.style();
    let color = match wrong {
        Some(_) => cells.error,
        None => style.palette.text_secondary,
    };
    // A field can be called `key`.
    ui.name_next("row key");
    let (response, room) = text_cell(ui, key, key, (color, FontFamily::Ui), wrong);
    if let Some(wrong) = wrong.filter(|_| response.hovered) {
        show_tooltip_for(ui, room, wrong);
    }
    if response.clicked {
        ui.ctx_mut().clear_focus();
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
    let room = ui.available();
    let style = ui.style();
    let selected = cells.marked.is_some_and(|(key, _)| key == row);
    let numeric = matches!(value, Some(Value::F32(_) | Value::Int(_)));
    // Every cell that can be edited is a field: quiet at rest, with its edge under the
    // pointer and in the marked row. The name is what the row is called, and a box has its own.
    let is_box = matches!((&field.kind, value), (Kind::Bool, Some(Value::Bool(_))));
    let is_near = selected || ui.contains_pointer(room);
    let is_name = field.key == "name";
    if !is_box && (!is_name || ui.contains_pointer(room)) {
        let ground = match is_near {
            true => style.palette.input,
            false => style.palette.input.with_alpha(REST_GROUND),
        };
        // The name begins where the other texts of its column do.
        let lead = if is_name { CELL_PAD - 2.0 } else { 0.0 };
        let area = Rect::from_min_max(room.min - Vec2::new(lead, 0.0), room.max);
        ui.painter()
            .rect_filled(area, style.rounding.widget, ground);
        if is_near {
            let edge = style.palette.stroke;
            ui.painter()
                .rect_stroke(area, style.rounding.widget, style.metrics.border, edge);
        }
    }
    if is_marked && wrong.is_none() && cells.keyboard {
        ui.painter().focus_ring(room, style.rounding.widget, &style);
    }
    if let Some(wrong) = wrong {
        // Also where there is no text that could be red.
        ui.painter().warning_edge(around(room), &style);
        if ui.contains_pointer(room) {
            show_tooltip_for(ui, room, wrong);
        }
    }
    ui.name_next(&field.key);
    if let (Kind::Bool, Some(Value::Bool(before))) = (&field.kind, value) {
        center_checkbox(ui);
        let mut now = *before;
        let clicked = Checkbox::new(&mut now, "").show(ui).clicked;
        if clicked {
            acts.push(Act::Set(id(), Value::Bool(now)));
            // The keys are for the marked cell, and not for the box of the last click.
            ui.ctx_mut().clear_focus();
        }
        if clicked || (ui.ctx().input.pointer_released && ui.contains_pointer(room)) {
            acts.push(Act::Mark(id()));
        }

        return;
    }
    if is_marked && !options(field).is_empty() {
        let (new, list) = list_cell(ui, field, value, cells.opens_list);
        cells.list.set(Some(list));
        acts.extend(new.map(|value| Act::Set(id(), value)));
        return;
    }
    let text = match value {
        Some(Value::Raw(text)) => text.to_string(),
        Some(Value::None) => "Not set".into(),
        Some(value) => shown_text(field, value),
        None => "Missing".into(),
    };
    let color = match value {
        Some(Value::None) => style.palette.text_secondary,
        _ => style.palette.text,
    };
    let held = value.and_then(|value| text_of(&field.kind, value));
    let held = held.unwrap_or_else(|| text.clone());
    let draw = |ui: &mut Ui| {
        let family = match value {
            Some(Value::Int(_) | Value::F32(_)) => FontFamily::Mono,
            _ if field.key == "name" => FontFamily::Medium,
            _ => FontFamily::Ui,
        };
        let widget = ui.alloc_id("cell");
        let target = room.expand(2.0);
        let drag = match value {
            Some(Value::F32(v)) if field.kind == Kind::F32 => {
                let mut n = *v;
                let range = field.range.min.unwrap_or(f32::MIN as f64) as f32
                    ..=field.range.max.unwrap_or(f32::MAX as f64) as f32;
                let result = DragValue::new(&mut n)
                    .speed(0.1)
                    .range(range)
                    .scrub_in(ui, widget, target);
                Some((result, Value::F32(n)))
            }
            Some(Value::Int(v)) => {
                let mut n = *v;
                let range = field.range.min.map_or(n.ty.min(), |m| m as i128)
                    ..=field.range.max.map_or(n.ty.max(), |m| m as i128);
                let result = DragValue::int(&mut n.value, range)
                    .speed(0.1)
                    .scrub_in(ui, widget, target);
                Some((result, Value::Int(n)))
            }
            _ => None,
        };
        let response = if let Some((result, after)) = drag {
            if result.changed {
                acts.push(Act::Mark(id()));
                acts.push(Act::Set(id(), after));
            }
            result.response
        } else {
            ui.interact(widget, target)
        };
        if let Some(node) = ui.record(widget, WidgetKind::Region, &text, room) {
            node.value = Some(held);
            node.enabled = wrong.is_none();
        }
        let font = style.fonts.body;
        if field.key == "kind" {
            // Where the list has them when the cell is marked.
            let tint = kind_icon_for(&text).1;
            let lead = ComboBox::DOT_LEAD;
            let at = Pos2::new(room.min.x + lead - 10.0, room.center().y);
            ui.painter().circle_filled(at, 4.0, tint);
            let width = (room.width() - lead - 22.0).max(0.0);
            super::pick_list::name_text(ui, room.min.x + lead, room, width, &text, color);
        } else if field.key == "slot" && numeric {
            // The key that casts it, as a key, also while it is edited.
            KeyCaps::new(&text).paint(ui, Pos2::new(room.min.x + CELL_PAD, room.center().y));
        } else if family == FontFamily::Mono {
            let unit = column_unit(field);
            let unit_size = ui.painter().measure_text(unit, font, None);
            let x = room.max.x - unit_size.x - CELL_PAD;
            if !unit.is_empty() {
                ui.painter().text(
                    Pos2::new(x, room.center().y - unit_size.y * 0.5),
                    unit,
                    font,
                    style.palette.text_secondary,
                    None,
                );
            }
            let size = ui.painter().measure_text_family(&text, font, None, family);
            let left = x - size.x - if unit.is_empty() { 0.0 } else { 4.0 };
            ui.painter().text_family(
                Pos2::new(left, room.center().y - size.y * 0.5),
                &text,
                font,
                color,
                None,
                family,
            );
        } else {
            // The name has no ground at rest, and begins where its picture ends.
            let pad = if is_name { 0.0 } else { CELL_PAD };
            let width = (room.width() - 2.0 * pad).max(0.0);
            let shown = ui
                .painter()
                .elide(&text, font, width, crusty_gui::text::Elide::Middle);
            let size = ui.painter().measure_text_family(&shown, font, None, family);
            ui.painter().text_family(
                Pos2::new(room.min.x + pad, room.center().y - size.y * 0.5),
                &shown,
                font,
                color,
                None,
                family,
            );
        }
        response
    };
    let response = draw(ui);
    if response.hovered && wrong.is_none() {
        let tip = if matches!(value, Some(Value::F32(_) | Value::Int(_))) {
            "Drag to adjust · F2 to edit"
        } else {
            "F2 to edit"
        };
        ui.tooltip_for(room, &format!("{text}\n{tip}"));
    }
    if !options(field).is_empty() {
        crusty_gui::widgets::paint_field_chevron(ui, room, false);
    }
    if response.clicked {
        ui.ctx_mut().clear_focus();
        acts.push(Act::Mark(id()));
        if (is_marked || response.double_clicked(ui)) && options(field).is_empty() {
            acts.push(Act::OpenMarked);
        }
    }
}

/// A value as people read it, in one line.
fn shown_text(field: &Field, value: &Value) -> String {
    match value {
        Value::Choice(case, _) => sentence(case),
        Value::F32(n) => match decimals_of(column_unit(field)) {
            Some((min, max)) => format_number(*n, min, max),
            None => text_of(&field.kind, value).unwrap_or_default(),
        },
        Value::Text(text) => text.replace(['\n', '\r'], " "),
        value => text_of(&field.kind, value).unwrap_or_default(),
    }
}

/// `held` is what a script reads.
fn text_cell(
    ui: &mut Ui,
    text: &str,
    held: &str,
    (color, family): (Color, FontFamily),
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
    match family {
        FontFamily::Ui => line_text(ui, room.min.x, room, room.width(), text, color),
        // A number: the fonts of the details, and never so long that it needs an end.
        _ => {
            let font = ui.style().fonts.body;
            let size = ui.painter().measure_text_family(text, font, None, family);
            let at = Pos2::new(room.max.x - size.x, room.center().y - size.y * 0.5);
            ui.painter()
                .text_family(at, text, font, color, None, family);
        }
    }
    (response, room)
}

/// Nearly all of the cell, which has this room for its widget.
fn around(room: Rect) -> Rect {
    let edge = Vec2::new(CELL_PAD - 4.0, 1.0);
    Rect::from_min_max(room.min - edge, room.max + edge)
}

/// What a list for this field has. Empty for a field in which one types.
fn options(field: &Field) -> Vec<(String, Value)> {
    let mut options = Vec::new();
    match inner_kind(&field.kind) {
        Kind::Bool => {
            options.extend([true, false].map(|on| {
                let text = if on { "On" } else { "Off" };
                (text.to_string(), Value::Bool(on))
            }));
        }
        Kind::Type(ty) => {
            let of = |case: &Case| Value::Choice(case.key.clone(), Vec::new());
            let cases = ty.cases().iter();
            options.extend(cases.map(|case| (sentence(&case.key), of(case))));
        }
        _ => {}
    }
    if !options.is_empty() && matches!(field.kind, Kind::Optional(_)) {
        options.insert(0, ("Not set".into(), Value::None));
    }
    options
}

/// Returns what was chosen, and the id of the list.
fn list_cell(
    ui: &mut Ui,
    field: &Field,
    value: Option<&Value>,
    opens: bool,
) -> (Option<Value>, Id) {
    let options = options(field);
    let now = options.iter().position(|(_, option)| Some(option) == value);
    let mut new = now;
    let shown = now.map_or("Missing", |now| &options[now].0);
    let width = ui.available().width();
    let list = ComboBox::new("case");
    let list = match field.key == "kind" {
        true => list.dot(kind_icon_for(shown).1),
        false => list,
    };
    let response = list
        .open_now(opens)
        .selected_text(shown)
        .width(width)
        .height(ui.style().metrics.control_height)
        .show_ui(ui, |ui| {
            for (place, (label, _)) in options.iter().enumerate() {
                SelectableValue::new(&mut new, Some(place), label.as_str()).show(ui);
            }
        });
    let new = new.filter(|_| new != now);
    (new.map(|new| options[new].1.clone()), response.id)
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
    open.has_keys = edit.focused || is_new;
    if let Some(wrong) = &open.wrong {
        let style = ui.style();
        ui.painter().warning_edge(room, &style);
        show_tooltip_for(ui, room, wrong);
    }
    match (edit.submitted, edit.cancelled, open.has_keys) {
        (true, ..) => Some(Leave::Enter),
        (_, true, _) => Some(Leave::Escape),
        (.., false) => Some(Leave::Click),
        _ => None,
    }
}

/// The keys on a grid in which nobody types.
fn grid_keys(ui: &mut Ui, state: &mut TableEditorState, count: usize) {
    let page = ((ui.available().height() / ROW_H) as isize - 2).max(1);
    // A button or a box that has the keyboard takes these two itself.
    let is_free = ui.ctx().memory.focused_widget.is_none();
    if is_free && !state.is_one_row() {
        let input = &ui.ctx().input;
        let ctrl = input.modifiers == Modifiers::CTRL;
        if input.key_pressed(Key::Insert) && input.modifiers.is_empty() {
            state.dialog = Some(TableDialog::new_row(state, None));
            return;
        }
        if let Some(key) = state.selected().map(String::from) {
            if ctrl && input.key_pressed(Key::Char('d')) {
                state.dialog = Some(TableDialog::new_row(state, Some(key)));
                return;
            }
            if ctrl && input.key_pressed(Key::Delete) {
                state.remove_row(&key);
                return;
            }
        }
    }
    let typed = &ui.ctx().input.typed_text;
    let is_typed = is_ours(ui, state) && typed.chars().any(|c| !c.is_control());
    for press in ui.ctx().input.key_presses.clone() {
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
            Key::Enter | Key::Escape if is_typed && !has_list(state) => {
                // It is the end of what was typed before it: nothing comes after it in a frame.
                let presses = &mut ui.ctx_mut().input.key_presses;
                presses.retain(|it| it.key == press.key);
                break;
            }
            Key::Enter | Key::Space if !is_free => continue,
            Key::Enter | Key::Space | Key::F(2) if toggle_marked(state) => continue,
            Key::Enter | Key::Space | Key::F(2) if has_list(state) => {
                state.opens_list = true;
                return;
            }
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
        // The keys are the grid's now, and not those of a list that was clicked.
        ui.ctx_mut().clear_focus();
        state.move_mark(moved.0, moved.1);
    }
    // Whoever types on a cell means another value, as in a spreadsheet. The cell opens with
    // all of its text selected, and takes what was typed.
    if is_typed {
        open_marked(state);
    }
}

fn has_list(state: &TableEditorState) -> bool {
    marked_field(state).is_some_and(|field| !options(field).is_empty())
}

/// Whether the marked cell is a checkbox. Then it has the other value now.
fn toggle_marked(state: &mut TableEditorState) -> bool {
    let Some((row, field)) = state.marked.clone() else {
        return false;
    };
    let value = state.row(&row).and_then(|row| row.field(&field));
    let is_box = marked_field(state).is_some_and(|field| field.kind == Kind::Bool);
    match value {
        Some(Value::Bool(on)) if is_box => {
            let other = Value::Bool(!on);
            set(state, &row, &field, other);
            true
        }
        _ => false,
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
    if input.modifiers.is_empty() && input.key_pressed(Key::Delete) {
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
    let Some(row) = state.selected().map(String::from) else {
        beside_bars(ui, |ui| {
            Note::new("Select a row to edit its fields.").show(ui)
        });
        return;
    };
    let mistakes = state.mistakes();
    let ty = state.table().ty().row;
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 4.0,
    };
    let is_one_row = state.is_one_row();
    let id = id.with(("details", row.as_str()));

    let Some(value) = state.row(&row).cloned() else {
        return;
    };
    let abilities = state.abilities();
    let kind = ability_kind(&value);
    let is_wrong = |field: &Field| {
        let of_field =
            |m: &Mistake| m.row.as_deref() == Some(&*row) && m.field.as_ref() == Some(&field.key);
        mistakes.iter().any(of_field)
    };
    // The fields in their sections: those of an ability under what they are about.
    let first = if is_one_row { "Fields" } else { "Row" };
    let mut groups: Vec<(&str, Vec<Shown>)> = vec![(first, Vec::new())];
    let known = value.fields().is_some();
    let fields = ty.fields().iter().filter(|_| known);
    for field in fields.filter(|field| !super::rows::is_hidden(field)) {
        let wrong = is_wrong(field);
        if abilities && !uses_field(&value, &field.key) && !wrong {
            continue;
        }
        let mut field = field.clone();
        let mut label = field_label(&field);
        if abilities {
            field.help = column_help(&field, true).to_string().into();
            let title = match &*field.key {
                "cast_secs" | "cooldown_secs" | "mana_cost" => Some("Timing and cost"),
                "range_m" | "projectile_speed_mps" => Some("Effect"),
                "amount" if kind == Some("Heal") => Some("Effect"),
                _ => None,
            };
            if let Some(title) = title.filter(|title| groups.last().map(|it| it.0) != Some(*title))
            {
                groups.push((title, Vec::new()));
            }
            match &*field.key {
                "amount" if kind == Some("Heal") => {
                    field.help = "Health restored to the target.".into();
                }
                "amount" => field.help = "Damage dealt to each target.".into(),
                "range_m" if kind == Some("NovaAoe") => label = "Radius".into(),
                _ => {}
            }
        }
        let saved = state.saved(&row).and_then(|v| v.field(&field.key));
        if let Some(saved) = saved.filter(|v| field.kind.is_of(v)) {
            field.default = saved.clone();
        }
        if let Some((_, group)) = groups.last_mut() {
            group.push(Shown {
                label,
                field,
                wrong,
            });
        }
    }
    // A table of another kind that nobody has edited shows its type as it is.
    let is_plain = !abilities && state.saved(&row).is_none() && mistakes.is_empty();

    let (mut swatches, mut eye) = (Vec::new(), EyedropperState::default());
    let colors = Colors {
        swatches: &mut swatches,
        eye: &mut eye,
        icon: None,
    };
    let mut rows = Rows::new(id, icons, assets, colors, &NoObjects);
    for (index, (title, group)) in groups.iter().enumerate() {
        let body = |ui: &mut Ui| {
            if index == 0 {
                row_mistakes(ui, &mistakes, ty, &row);
            }
            let width = ui.available().width().min(DETAILS_W);
            let place = Rect::from_min_size(ui.cursor(), Vec2::new(width, ui.available().height()));
            let rows_id = id.with(("rows", index));
            let (_, used) = ui.run_at(place, Direction::TopDown, rows_id, options, |ui| {
                if index == 0 && !is_one_row {
                    key_row(ui, id, state, &row);
                }
                if is_plain && known {
                    return rows.value(ui, ty, &value);
                }
                for shown in group {
                    let top = ui.cursor();
                    let now = value.field(&shown.field.key);
                    rows.field(ui, &shown.label, &shown.field, now);
                    if shown.wrong {
                        let style = ui.style();
                        let left = top.x + super::row_layout::label_width(ui.available_size().x);
                        let rect = Rect::from_min_size(
                            Pos2::new(left, top.y),
                            Vec2::new(
                                (ui.available().max.x - left - 24.0).max(0.0),
                                style.metrics.control_height,
                            ),
                        );
                        ui.painter().warning_edge(rect, &style);
                    }
                }
            });
            ui.allocate(used.size());
        };
        match index {
            0 => section_named(ui, "details", title, body),
            _ => section(ui, title, body),
        }
    }
    for request in rows.take() {
        let Request::Edit(edit) = request else {
            continue;
        };
        if let (Some(schema::Step::Field(field)), Some(new)) = (edit.path.first(), edit.after) {
            set(state, &row, field, new);
        }
    }
    unknown_fields(ui, icons, state, &row);
}

/// A field of the marked row as the details show it.
struct Shown {
    label: String,
    field: Field,
    wrong: bool,
}

/// The key of the row, which is typed and taken when the field is left.
fn key_row(ui: &mut Ui, id: Id, state: &mut TableEditorState, row: &str) {
    let key_id = id.with("key");
    let held = ui.ctx().memory.data_get::<String>(key_id).cloned();
    let mut key = held.unwrap_or_else(|| row.to_string());
    let wrong = (key != row).then(|| state.wrong_key(&key)).flatten();
    let edit = FormRow::new("Key")
        .warning(wrong.as_deref())
        .help("Lowercase letters, digits and _")
        .label_width(super::row_layout::label_width(ui.available_size().x))
        .show(ui, |ui| {
            ui.name_next("Row key");
            TextEdit::new(&mut key)
                .width(ui.available_size().x)
                .show_full(ui)
        });
    if edit.inner.cancelled {
        key = row.to_string();
    } else if (edit.inner.submitted || !edit.inner.focused) && key != row {
        let result = state.rename_row(row, &key);
        tell(state, result);
        key = row.to_string();
    }
    ui.ctx_mut().memory.data_insert(key_id, key);
}

/// What is wrong in the row, above its fields.
fn row_mistakes(ui: &mut Ui, mistakes: &[Mistake], ty: &schema::Type, row: &str) {
    let of_row = mistakes.iter().filter(|it| it.row.as_deref() == Some(row));
    for (index, mistake) in of_row.enumerate() {
        let text = match &mistake.field {
            Some(key) => {
                let field = ty.fields().iter().find(|field| field.key == *key);
                let label = field.map_or(key.to_string(), field_label);
                format!("{label}: {}", mistake.message)
            }
            None => mistake.message.clone(),
        };
        ui.named(&format!("mistake {index}"), |ui| {
            Note::new(&text).warning().show(ui)
        });
    }
}

fn row_actions(ui: &mut Ui, state: &mut TableEditorState) {
    let Some(row) = state.selected().map(String::from) else {
        return;
    };
    let is_one_row = state.is_one_row();
    let changed = state
        .saved(&row)
        .is_some_and(|saved| Some(saved) != state.row(&row));
    let defaults = state
        .row(&row)
        .is_some_and(|value| value == &state.table().new_row());
    let revert = Button::new(if is_one_row { "Revert" } else { "Revert Row" })
        .tooltip("Back to the last saved values")
        .blocked((!changed).then_some("No changes since the last save"));
    let reset = Button::new(if is_one_row { "Reset" } else { "Reset Row" })
        .tooltip("Back to the default values (Ctrl+Z to undo)")
        .blocked(defaults.then_some("All fields already have their default values"));
    let bar = ButtonBar::new().right(reset).right(revert);
    let mut area = ui.available();
    area.max.x = area
        .max
        .x
        .min(area.min.x + DETAILS_W - super::row_layout::END_W);
    let id = ui.alloc_id("row actions");
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    match ui
        .run_at(area, Direction::TopDown, id, options, |ui| bar.show(ui))
        .0
    {
        Some(0) => state.reset_row(&row),
        Some(1) => state.revert_row(&row),
        _ => {}
    }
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
            let button = button.exact_size(Vec2::splat(FIELD_H));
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
        Some(like) => format!("Duplicate {like}"),
        None => "Add Row".into(),
    };
    let texts = [
        &*title,
        "Add",
        "Choose a unique key using lowercase letters, digits and underscores.",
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
        true => ["Export CSV", "Export", "Write to"],
        false => ["Import CSV", "Preview", "Read from"],
    };
    let browse = match writes {
        true => Browse::Save("CSV", &["csv"]),
        false => Browse::Open("CSV", &["csv"]),
    };
    let answer = file_dialog(
        ui,
        texts,
        Some(browse),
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
            let wrong = match state.mistakes().len() {
                0 => String::new(),
                wrong => format!(
                    ". The game would not take it: it has {}",
                    count(wrong, "mistake")
                ),
            };
            let done = done.map(|()| format!("Wrote {}{wrong}", path.display()));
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

/// What an import does, for the user to say yes to, and the rows that go.
fn import_dialog(ui: &mut Ui, dialog: TableDialog, state: &mut TableEditorState) {
    let TableDialog::Import { file, found } = dialog else {
        return;
    };
    let (text, header, lines) = match &found {
        Ok(Preview { import, .. }) => {
            let gone = import.gone.len();
            let (changed, new) = (import.changed, import.new);
            let text = match (changed + new + gone, import.rows == state.table().rows()) {
                (0, true) => "The file has the same rows. There is nothing to import.".into(),
                (0, false) => "The rows are the same, in another order.".into(),
                _ => format!("Rows: {changed} changed, {new} new, {gone} removed."),
            };
            (text, "Not in the file, so removed", &import.gone)
        }
        Err(wrong) => {
            let text = format!("Nothing was changed: {}.", count(wrong.len(), "mistake"));
            (text, "What is wrong", wrong)
        }
    };
    let (mut takes, mut closes) = (false, ui.ctx().input.key_pressed(Key::Escape));
    dialog_window(&format!("Import {file}"), IMPORT_W).show(ui, |ui| {
        message_lines(ui, &text);
        ui.name_next("result");
        let at = Rect::from_min_size(ui.cursor(), Vec2::ZERO);
        ui.record(Id::new("table_import_result"), WidgetKind::Label, &text, at);
        if !lines.is_empty() {
            ui.add_space(8.0);
            line_list(ui, header, lines);
        }
        ui.add_space(12.0);
        let bar = match found.is_ok() {
            true => ButtonBar::new()
                .right(Button::new("Cancel"))
                .right(Button::new("Import").primary()),
            false => ButtonBar::new().right(Button::new("Close").primary()),
        };
        match bar.show(ui) {
            Some(0) => closes = true,
            Some(_) => takes = true,
            None => {}
        }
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

/// Lines of which there may be thousands.
fn line_list(ui: &mut Ui, header: &str, lines: &[String]) {
    // A low window keeps room for the buttons.
    let room = ui.ctx().screen_rect().height() - IMPORT_REST_H;
    let most = ((room / ROW_H) as usize).clamp(1, LIST_ROWS);
    let width = ui.available().width();
    let color = ui.style().palette.text;
    let table = Table::new("lines")
        .striped(false)
        .row_height(ROW_H)
        .max_width(width);
    let table = table.max_height(ROW_H * lines.len().min(most) as f32);
    let table = table.column(Column::new(header, width - ScrollArea::GUTTER));
    ui.named("lines", |ui| {
        table.show(ui, |body| {
            body.rows(lines.len(), |at, row| {
                row.cell(|ui| {
                    let line = &lines[at];
                    ui.name_next("line");
                    let (response, room) = text_cell(ui, line, line, (color, FontFamily::Ui), None);
                    if response.hovered {
                        show_tooltip_for(ui, room, line);
                    }
                });
            });
        })
    });
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn the_grid_takes_whole_columns_and_shares_what_is_left() {
        // All have room. What is left goes to all but the first, half of each at most.
        assert_eq!(fit(&[100.0, 50.0, 50.0], 220.0), [100.0, 60.0, 60.0]);
        assert_eq!(fit(&[100.0, 50.0, 50.0], 400.0), [100.0, 75.0, 75.0]);
        // The third has no room: it is not there, rather than cut.
        assert_eq!(fit(&[100.0, 50.0, 50.0], 190.0), [100.0, 75.0]);
        // The first names the row, and is there in the narrowest tab.
        assert_eq!(fit(&[100.0, 50.0], 60.0), [100.0]);
        assert!(fit(&[], 60.0).is_empty());
    }
}
