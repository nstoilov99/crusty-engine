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
    EyedropperState, FormRow, Label, Note, Popup, ReadSlot, ScrollArea, SelectableValue, SortDir,
    Table, TextEdit, Tooltip,
};
use game_shared::table::{inner_kind, Mistake};
use schema::{Angle, Case, Field, Kind, Name, Value};

use super::asset_browser::{AssetBrowserPanel, BrowserKind};
use super::dialogs_crusty::{
    dialog_window, file_dialog, message_lines, name_dialog, NameAnswer, NameState,
};
use super::document_frame::{section, section_named, DocumentFrame, Part, PartMenu};
use super::file_menu::{FileMenu, Own};
use super::hints::leave_field_hints;
use super::path_field::Browse;
use super::pick_list::line_text;
use super::property_panel::{beside_bars, Tile};
use super::row_layout::{center_checkbox, sentence, FIELD_H, MARGIN};
use super::rows::{field_label, Colors, Object, Objects, Request, Rows};
use super::search_field::{search_field, SEARCH_H};
use super::table_csv::{self, text_of};
use super::table_editor::{
    ability_kind, uses_field, CellId, OpenCell, Preview, SortBy, TableDialog, TableEditorState,
    Typed,
};
use super::theme::Palette;
use crate::engine::assets::asset_type::AssetType;

const TOOLBAR_H: f32 = 34.0;
const STRIP_H: f32 = 30.0;
const ROW_H: f32 = 32.0;
const HEADER_H: f32 = 28.0;
const CELL_PAD: f32 = 6.0;
/// What a column has beside its widest value: the edges of the field around it, and the room
/// to the next one.
const COLUMN_AIR: f32 = 4.0 * CELL_PAD;
/// What a heading has beside its words: its edges, and the mark of the sort.
const HEADING_AIR: f32 = 2.0 * CELL_PAD + 16.0;
/// The arrow of a list in its cell.
const LIST_ARROW: f32 = 22.0;
/// Between a number and its unit.
const UNIT_GAP: f32 = 4.0;
/// While somebody types in a cell: the keys of the grid are not for it. Enter takes the
/// value and saves no file.
const TYPING_HINTS: &[(&str, &str)] = &[("Enter", "Apply"), ("Esc", "Cancel")];
/// The digits after the point that a number with a unit has at least, in the grid and in
/// the details.
const LEAST_DIGITS: usize = 1;
/// How many letters of the name of a row its menu shows.
const MENU_NAME: usize = 24;
/// The picture of the kind before a name, and the gap after it.
const TILE: f32 = 24.0;
const TILE_W: f32 = TILE + 6.0;
/// The least of the column of the names, with the picture: a name is typed there.
const NAME_LEAST: f32 = 160.0;
/// The names get what is free in the tab up to this. The other columns grow after that, each
/// to this many times its own width at most: a number does not stand far from the next one.
const NAME_MOST: f32 = 320.0;
const GROW: f32 = 1.5;
/// How much of the ground of a field a cell has at rest: it says that the cell can be
/// changed, and a grid full of fields would be louder than the row that is edited.
const REST_GROUND: f32 = 0.5;
/// How strong the arrow of a list is in a row that is not marked.
const REST_ARROW: f32 = 0.5;
/// The least of the field that searches the rows, and from where on its hint is whole.
const SEARCH_LEAST: f32 = 88.0;
const SEARCH_WHOLE: f32 = 116.0;

/// The rows of the details are no wider: a number needs no slider across the screen.
const DETAILS_W: f32 = 555.0;
/// Of the field of a number in the details.
const NUMBER_W: f32 = 160.0;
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
    /// The marked row gets the values of a new one, or those that are saved.
    Reset,
    Revert,
    /// Another key for the row with this one.
    Rename(String, String),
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
    // What the details had in the last frame is for the grid, which is drawn first.
    let in_details = state.typed.take().filter(|typed| !typed.in_grid);
    ui.run_at(rect, Direction::TopDown, id, options, |ui| {
        let path = state.path.clone();
        let selection = state
            .selected()
            .filter(|_| !state.is_one_row())
            .and_then(|key| {
                let (_, value) = state.table().rows().iter().find(|(k, _)| k == key)?;
                let name = match value.field("name") {
                    Some(Value::Text(name)) if !name.is_empty() => name.clone(),
                    _ => key.to_owned(),
                };
                let (icon, tint) = kind_icon(value);
                // Not its number: in a sorted grid that is another one.
                let subtitle = format!("{} \u{b7} {key}", stem(&path));
                Some((name, subtitle, icon, tint))
            });
        // The menu of the file is at the end of the bar, also while the details are put
        // away. That of a row is its own: at the head of the details, and under the right
        // button. A table of one row has no rows to tell apart.
        let entries = row_entries(state);
        let row_name = state.selected().map(|key| name_of(state, key));
        let row_name = row_name.unwrap_or_default();
        let file = FileMenu::new(&path, assets).elsewhere();
        let file = match state.is_one_row() {
            true => file.with(row_entries(state)),
            false => file,
        };
        let chosen = std::cell::Cell::new(None);
        let of_row = PartMenu {
            word: "Row",
            tip: "Row Actions\nDuplicate, reset, revert or delete this row",
            entries: &|ui| chosen.set(row_menu(ui, &entries, &row_name).or(chosen.take())),
        };
        let frame = DocumentFrame {
            path: &path,
            file: &file,
            kind: BrowserKind::of_type(AssetType::Table),
            icons,
            part: selection.as_ref().map(|(name, kind, icon, color)| Part {
                name,
                kind,
                icon,
                color: *color,
                menu: Some(of_row),
            }),
            // Four at most. That a heading sorts is seen under the pointer.
            hints: &[
                ("F2", "Edit"),
                ("Tab", "Next cell"),
                ("Ctrl+D", "Duplicate row"),
                ("", "Drag a number to change it"),
            ],
        };
        let acts = if state.is_one_row() {
            toolbar(ui, icons, state, &file);
            strips(ui, state);
            let sheet = Rect::from_min_size(ui.cursor(), ui.available_size());
            frame.details(ui, sheet, |ui| details(ui, id, icons, assets, state));
            Vec::new()
        } else {
            let has_details = !state.details_hidden;
            frame.split_some(
                ui,
                rect,
                state,
                |ui, _, state| {
                    toolbar(ui, icons, state, &file);
                    strips(ui, state);
                    // A warning adds widgets above the table. Give the grid its
                    // own IDs so its scroll position, list and open cell survive.
                    ui.run_at(
                        Rect::from_min_size(ui.cursor(), ui.available_size()),
                        Direction::TopDown,
                        id.with("grid"),
                        options,
                        |ui| {
                            let keys = Keys { has_keys, step };
                            grid(ui, state, keys, icons, &entries, in_details.as_ref())
                        },
                    )
                    .0
                },
                has_details.then_some(|ui: &mut Ui, state: &mut TableEditorState| {
                    let mut sheet = ui.available();
                    let act = row_footer(ui, &mut sheet, &entries);
                    chosen.set(act.or(chosen.take()));
                    frame.details(ui, sheet, |ui| details(ui, id, icons, assets, state));
                }),
            )
        };
        for act in acts.into_iter().chain(chosen.take()) {
            act.run(state);
        }
        if let Some(row) = state.selected().map(String::from) {
            match file.take_own() {
                Some(0) => state.reset_row(&row),
                Some(_) => state.revert_row(&row),
                None => {}
            }
        }
        file.act(assets);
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
            Act::Reset => {
                if let Some(row) = state.selected().map(String::from) {
                    state.reset_row(&row);
                }
            }
            Act::Revert => {
                if let Some(row) = state.selected().map(String::from) {
                    state.revert_row(&row);
                }
            }
            Act::Rename(old, new) => {
                let done = state.rename_row(&old, &new);
                tell(state, done);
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

fn toolbar(
    ui: &mut Ui,
    icons: &HashMap<String, TextureId>,
    state: &mut TableEditorState,
    file: &FileMenu,
) {
    let style = ui.style();
    let bar = ui.allocate(Vec2::new(ui.available().width(), TOOLBAR_H));
    ui.painter().rect_filled(bar, 0.0, style.palette.header);
    let options = UiOptions {
        padding: Vec2::new(MARGIN, (TOOLBAR_H - SEARCH_H) * 0.5),
        spacing: 4.0,
    };
    let h = style.metrics.control_height;
    let is_one_row = state.is_one_row();
    let is_wrong = !state.mistakes().is_empty();
    // Its tooltip, and why it is off.
    let publish = state.publish.as_ref().map(|can| {
        let why = match can {
            _ if state.is_dirty() || state.is_editing() => Some("Save first"),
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
        (tip, why.map(String::from))
    });
    let publish_button = |(tip, why): &(String, Option<String>)| {
        Button::new("Publish to Server")
            .tooltip(tip.as_str())
            .blocked(why.as_deref())
    };

    let wrong = state.mistakes().len();
    let mistakes = count(wrong, "mistake");
    let only = Button::new(&mistakes)
        .icon(icons.get("warning").copied())
        .tooltip(format!("{mistakes}: see only their rows"))
        .toggled(state.view.only_mistakes);
    let has_only = wrong > 0 || state.view.only_mistakes;
    let of = |state: &mut TableEditorState| {
        let (all, shown) = (state.table().rows().len(), state.shown().len());
        match shown == all {
            true => count(all, "row"),
            false => format!("{} of {}", group_digits(shown as u64), count(all, "row")),
        }
    };
    // It says when the grid shows less than the rows have.
    let hidden = hidden_columns(state);
    let columns = match hidden {
        0 => "Columns".to_string(),
        hidden => format!("Columns \u{b7} {hidden} hidden"),
    };
    let columns = Button::new(&columns).caret();
    let details = Button::new("Row Details").toggled(!state.details_hidden);
    // What the server has, where this tab knows it.
    let published = state.unpublished().filter(|_| publish.is_some());
    let published = published.map(|rows| match rows {
        0 => ("Published", String::new()),
        rows => (
            "Changed since publish",
            format!("\n{} differ", count(rows, "row")),
        ),
    });
    let words_w = published.as_ref().map_or(0.0, |(text, _)| {
        ui.painter().measure_text(text, style.fonts.body, None).x + 12.0
    });
    let text_w = ui
        .painter()
        .measure_text(&of(state), style.fonts.body, None)
        .x;
    let room = Room {
        width: bar.width(),
        only: match has_only {
            true => only.desired_size(ui).x + 4.0,
            false => 0.0,
        },
        columns: columns.desired_size(ui).x + 12.0 + details.desired_size(ui).x + 4.0,
        publish: publish
            .as_ref()
            .map(|it| publish_button(it).desired_size(ui).x + options.spacing),
        published: words_w,
        count: text_w + 16.0,
        end: h + MARGIN * 2.0,
    };
    let fit = match is_one_row {
        true => Fit {
            has_publish: room.publish.is_some(),
            ..Fit::default()
        },
        false => room.fit(),
    };

    // The end first: it keeps its room in a narrow panel.
    let publish_w = room.publish.filter(|_| fit.has_publish).unwrap_or(0.0);
    let published = published.filter(|_| fit.has_published);
    let end_w = room.end + publish_w + published.as_ref().map_or(0.0, |_| room.published);
    let end = Rect::from_min_max(Pos2::new(bar.max.x - end_w, bar.min.y), bar.max);
    let id = ui.alloc_id("end");
    ui.run_at(end, Direction::LeftToRight, id, options, |ui| {
        if let Some((text, differ)) = &published {
            let tip = format!(
                "What the server has\nCompared with the rows that this tab last gave to it. \
                 Changed, new and removed rows count{differ}"
            );
            ui.name_next("published");
            let label = Label::new(*text).color(style.palette.text_secondary);
            let label = centered(ui, |ui| label.show(ui));
            Tooltip::new(tip).show_for(ui, label.rect);
            ui.add_space(12.0 - options.spacing);
        }
        if let Some(publish) = publish.as_ref().filter(|_| fit.has_publish) {
            ui.name_next("Publish");
            state.wants_publish |= publish_button(publish).show(ui).clicked;
        }
        ui.name_next("more");
        let popup = id.with("csv");
        let tip = "Table File\nImport or export CSV, show the file in Assets or in its folder";
        let more = button(icons, h, "more", tip);
        let more = more.open(Popup::is_open(ui, popup)).show(ui);
        if more.clicked {
            Popup::toggle(ui, popup);
        }
        Popup::new(popup, more.rect, 184.0).show(ui, |ui| {
            for (name, label, writes) in [
                ("Import", "Import CSV…", false),
                ("Export", "Export CSV…", true),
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
            // What the bar has no room for.
            let lacks_details = !is_one_row && !fit.has_columns;
            let lacks_publish = publish.as_ref().filter(|_| !fit.has_publish);
            if lacks_details || lacks_publish.is_some() {
                ui.separator();
            }
            if lacks_details {
                let mut is_on = !state.details_hidden;
                ui.name_next("show details");
                if ui.menu_check("Row Details", None, &mut is_on) {
                    state.details_hidden = !is_on;
                }
            }
            if let Some((_, why)) = lacks_publish {
                ui.name_next("Publish");
                state.wants_publish |=
                    ui.menu_item_blocked("Publish to Server", None, why.as_deref());
            }
            ui.separator();
            file.entries(ui);
        });
    });
    if is_one_row {
        return;
    }
    let start = Rect::from_min_max(bar.min, Pos2::new(end.min.x, bar.max.y));
    let id = ui.alloc_id("start");
    ui.run_at(start, Direction::LeftToRight, id, options, |ui| {
        ui.set_clip(ui.clip_rect().intersect(start));
        let mut filter = std::mem::take(&mut state.view.filter);
        // A hint that would be cut says less.
        let hint = match fit.search >= SEARCH_WHOLE {
            true => "Search rows",
            false => "Search",
        };
        search_field(ui, "filter", &mut filter, hint, fit.search);
        state.view.filter = filter;
        ui.add_space(4.0);
        let text = of(state);
        ui.name_next("count");
        // A script reads it also where it has no room.
        match fit.has_count {
            true => {
                let label = Label::new(text).color(style.palette.text_secondary);
                centered(ui, |ui| label.show(ui));
            }
            false => {
                let nowhere = Rect::from_min_size(ui.cursor(), Vec2::ZERO);
                let id = ui.alloc_id("count");
                ui.record(id, WidgetKind::Label, &text, nowhere);
            }
        }
        if fit.has_columns {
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
            ui.name_next("Row Details");
            let tip = "Row Details\nThe fields of the selected row beside the grid. \
                       Without them the grid has room for more columns";
            if details.tooltip(tip).show(ui).clicked {
                state.details_hidden ^= true;
            }
        }
        if has_only {
            ui.name_next("mistakes");
            if only.show(ui).clicked {
                state.show_only_mistakes(!state.view.only_mistakes);
            }
        }
    });
}

/// A key of the bar that is an icon alone.
fn button(icons: &HashMap<String, TextureId>, size: f32, icon: &str, tip: &str) -> Button {
    Button::new("")
        .icon(icons.get(icon).copied())
        .ghost()
        .exact_size(Vec2::splat(size))
        .tooltip(tip)
}

/// How wide the bar is, and what its parts need, each with the gap before it.
struct Room {
    width: f32,
    /// The key for the rows with mistakes. 0 without one.
    only: f32,
    /// "Columns" and "Row Details".
    columns: f32,
    /// `None`: this table is not one for a server.
    publish: Option<f32>,
    /// What the server has, in words before that key. 0 where nobody knows it.
    published: f32,
    count: f32,
    /// The key of the menu.
    end: f32,
}

/// What of the bar is drawn in it. The rest is in the menu at its end.
#[derive(Default, Debug, PartialEq)]
struct Fit {
    has_columns: bool,
    has_publish: bool,
    has_published: bool,
    has_count: bool,
    /// How wide the search is: all of it is seen.
    search: f32,
}

impl Room {
    /// The search keeps its least. Then come "Columns" and "Row Details", then "Publish to
    /// Server" if the search stays easy to type in, then more of the search, then what the
    /// server has, then the number of rows.
    fn fit(&self) -> Fit {
        const SEARCH_MOST: f32 = 180.0;
        // With the edges of the bar and the gap after the search.
        let fixed = MARGIN + 4.0 + self.only + MARGIN + self.end;
        let mut rest = self.width - fixed - SEARCH_LEAST;
        let has_columns = rest >= self.columns;
        if has_columns {
            rest -= self.columns;
        }
        let easy = SEARCH_WHOLE + 24.0 - SEARCH_LEAST;
        let publish = self
            .publish
            .filter(|width| has_columns && rest >= width + easy);
        rest -= publish.unwrap_or(0.0);
        let grown = rest.clamp(0.0, SEARCH_MOST - SEARCH_LEAST);
        let has_published =
            publish.is_some() && self.published > 0.0 && rest - grown >= self.published;
        if has_published {
            rest -= self.published;
        }
        let has_count = rest - grown >= self.count;
        Fit {
            has_columns,
            has_publish: publish.is_some(),
            has_published,
            has_count,
            // A bar narrower than its least cuts nothing in half either.
            search: (SEARCH_LEAST + rest.min(grown)).max(56.0),
        }
    }
}

/// The list with a check for each column. The first one names the row and stays.
fn column_list(ui: &mut Ui, id: Id, button: Rect, state: &mut TableEditorState) {
    let all = state.all_columns();
    let shown = state.columns().len();
    // The keys have a column beside the names. Without names they are the first one.
    let joined = is_joined(&all);
    Popup::new(id, button, 200.0).show(ui, |ui| {
        let mut has_key = !joined || state.shows_key();
        if joined {
            ui.name_next("row key");
            if ui.menu_check("Key", None, &mut has_key) {
                state.show_key(has_key);
            }
        }
        for field in all.iter().skip(1) {
            let mut is_on = !state.is_hidden(&field.key);
            ui.name_next(&field.key);
            if ui.menu_check(&field_label(field), None, &mut is_on) {
                state.hide_column(&field.key, !is_on);
            }
        }
        if shown < all.len() || !has_key {
            ui.separator();
            ui.name_next("all");
            if ui.menu_item("Show All") {
                for field in &all {
                    state.hide_column(&field.key, false);
                }
                state.show_key(true);
            }
        }
    });
}

/// How many columns somebody took out in "Columns". The grid hides none by itself: without
/// room for all of them it scrolls.
fn hidden_columns(state: &TableEditorState) -> usize {
    let all = state.all_columns();
    let taken_out = all.len() - state.columns().len();
    let has_key = !is_joined(&all) || state.shows_key();
    taken_out + usize::from(!has_key)
}

/// The name of a row is its first column, and the key has one of its own after it.
fn is_joined(fields: &[&Field]) -> bool {
    fields.first().is_some_and(|field| field.key == "name")
}

/// How wide each column of the grid is: its widest value and [`COLUMN_AIR`], and its heading
/// at least. What is left of the tab is free, at the right end.
fn column_widths(ui: &mut Ui, state: &mut TableEditorState) -> Vec<f32> {
    let fields = state.columns();
    let joined = is_joined(&fields);
    let font = ui.style().fonts.body;
    let abilities = state.abilities();
    let whole = state.whole_fields();
    let width = |field: &&Field| {
        let is_whole = whole.contains(&field.key);
        let widest = state.widest(font, &field.key, |_, row| {
            value_width(ui, field, row, abilities, is_whole)
        });
        let heading = ui.painter().measure_text(&field_label(field), font, None).x;
        let width = (widest + COLUMN_AIR).max(heading + HEADING_AIR);
        match joined && field.key == "name" {
            true => (width + if abilities { TILE_W } else { 0.0 }).max(NAME_LEAST),
            false => width,
        }
    };
    fields.iter().map(width).collect()
}

/// The widths of the columns in a tab of `room`. What is free goes to the names first, up to
/// [`NAME_MOST`], and then evenly to the others, each up to [`GROW`] times its own. What is
/// left after that is free at the right end. Without room for all, none changes: they scroll.
fn spread(widths: &[f32], name: Option<usize>, room: f32) -> Vec<f32> {
    let mut widths = widths.to_vec();
    let mut free = room - widths.iter().sum::<f32>();
    if free <= 0.0 {
        return widths;
    }
    let name = name.filter(|at| *at < widths.len());
    if let Some(name) = name {
        let more = free.min((NAME_MOST - widths[name]).max(0.0));
        widths[name] += more;
        free -= more;
    }
    let others = widths.len() - usize::from(name.is_some());
    let each = free / others.max(1) as f32;
    for (at, width) in widths.iter_mut().enumerate() {
        if Some(at) != name {
            *width += each.min(*width * (GROW - 1.0));
        }
        *width = width.floor();
    }
    widths
}

/// How wide the column of the keys is, by the same rule.
fn key_width(ui: &mut Ui, state: &mut TableEditorState) -> f32 {
    let font = ui.style().fonts.body;
    let widest = state.widest(font, "", |key, _| {
        ui.painter().measure_text(key, font, None).x
    });
    let heading = ui.painter().measure_text("Key", font, None).x;
    (widest + COLUMN_AIR).max(heading + HEADING_AIR)
}

/// How wide the value of `field` in `row` is in its cell, with its unit or the arrow of its
/// list.
fn value_width(ui: &mut Ui, field: &Field, row: &Value, abilities: bool, is_whole: bool) -> f32 {
    let font = ui.style().fonts.body;
    if abilities && !uses_field(row, &field.key) {
        return 0.0;
    }
    let Some(value) = row.field(&field.key) else {
        return ui.painter().measure_text("Missing", font, None).x;
    };
    let text = match value {
        Value::Bool(_) if field.kind == Kind::Bool => return 16.0,
        Value::Raw(text) => text.to_string(),
        Value::None => "Not set".into(),
        value => shown_text(field, value, is_whole),
    };
    let family = family_of(field, value);
    let width = ui
        .painter()
        .measure_text_family(&text, font, None, family)
        .x;
    let unit = column_unit(field);
    match (family, unit.is_empty(), options(field).is_empty()) {
        (FontFamily::Mono, false, _) => {
            width + UNIT_GAP + ui.painter().measure_text(unit, font, None).x
        }
        (_, _, false) => width + LIST_ARROW,
        _ => width,
    }
}

/// The letters of a value in the grid: numbers in those of code, so that their digits stand
/// under each other.
fn family_of(field: &Field, value: &Value) -> FontFamily {
    match value {
        Value::Int(_) | Value::F32(_) => FontFamily::Mono,
        _ if field.key == "name" => FontFamily::Medium,
        _ => FontFamily::Ui,
    }
}

/// The menu of the marked row: at the head of its details and under the right button.
/// `entries` are the two ways back of [`row_entries`]. Returns what was chosen.
fn row_menu(ui: &mut Ui, entries: &[Own], name: &str) -> Option<Act> {
    let mut chosen = None;
    ui.name_next("Duplicate");
    if ui.menu_item_shortcut(format!("Duplicate {name}"), "Ctrl+D", true) {
        chosen = Some(Act::Duplicate);
    }
    for (own, name) in entries.iter().zip(["Reset", "Revert"]) {
        ui.name_next(name);
        if ui.menu_item_blocked(own.label, None, own.why_not) {
            chosen = Some(match name {
                "Reset" => Act::Reset,
                _ => Act::Revert,
            });
        }
    }
    ui.separator();
    ui.name_next("Delete");
    if ui.menu_item_danger(format!("Delete {name}"), Some("Ctrl+Del"), None) {
        chosen = Some(Act::Delete);
    }
    chosen
}

/// What the row with this key is called in its menu: its name, or else its key. The menu
/// can lie over the row, so it says itself which one it is about.
fn name_of(state: &TableEditorState, key: &str) -> String {
    let name = match state.row(key).and_then(|row| row.field("name")) {
        Some(Value::Text(name)) if !name.trim().is_empty() => name.trim(),
        _ => key,
    };
    match name.chars().count() > MENU_NAME {
        true => name
            .chars()
            .take(MENU_NAME - 1)
            .chain(['\u{2026}'])
            .collect(),
        false => name.to_string(),
    }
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
    // It comes when the button is up again: the rows must not move away under a press that
    // began on one of them.
    let id = ui.alloc_id("wrong text");
    let input = &ui.ctx().input;
    let is_up = !input.pointer_down && !input.pointer_released;
    let was_there = ui
        .ctx()
        .memory
        .data_get::<bool>(id)
        .copied()
        .unwrap_or(false);
    let wrong = state.open_cell().and_then(|cell| cell.wrong.as_deref());
    let wrong = wrong.filter(|_| was_there || is_up);
    ui.ctx_mut().memory.data_insert(id, wrong.is_some());
    if let Some(wrong) = wrong {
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
    /// The keys go to the marked cell, and it was reached with them.
    has_keys: bool,
    keyboard: bool,
    list: std::cell::Cell<Option<Id>>,
    /// The columns whose numbers are whole.
    whole: &'a [Name],
    /// What is typed in the details, of the row and the field that it is for.
    typed: Option<&'a Typed>,
}

/// What of the keyboard is the grid's in this frame: whether it has it, and by how many
/// fields Tab goes on.
struct Keys {
    has_keys: bool,
    step: Option<isize>,
}

impl<'a> Cells<'a> {
    fn new(
        marked: Option<&'a CellId>,
        all: &'a [Mistake],
        opens_list: bool,
        whole: &'a [Name],
    ) -> Self {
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
            has_keys: false,
            keyboard: false,
            list: Default::default(),
            whole,
            typed: None,
        }
    }
}

fn grid(
    ui: &mut Ui,
    state: &mut TableEditorState,
    Keys { has_keys, step }: Keys,
    icons: &HashMap<String, TextureId>,
    row_entries: &[Own],
    in_details: Option<&Typed>,
) -> Vec<Act> {
    let fields = state.columns();
    let joined = is_joined(&fields);
    let abilities = state.abilities();
    // Each column is as wide as its values. Without room for all they scroll sideways, and
    // the first, which names the row, stays.
    let widths = column_widths(ui, state);
    let has_key = !joined || state.shows_key();
    let mut columns: Vec<_> = fields.iter().copied().map(Some).zip(widths).collect();
    if has_key {
        // After the names, or in their place.
        columns.insert(usize::from(joined), (None, key_width(ui, state)));
    }
    let (columns, widths): (Vec<Option<&Field>>, Vec<f32>) = columns.into_iter().unzip();
    let room = ui.available_size().x - ScrollArea::GUTTER;
    let widths = spread(&widths, joined.then_some(0), room);
    let place_of = |name: &Name| {
        columns
            .iter()
            .position(|it| it.is_some_and(|f| f.key == *name))
    };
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
    let whole = state.whole_fields();
    let mut cells = Cells::new(marked.as_ref(), &mistakes, opens_list, &whole);
    cells.typed = in_details;
    let focus = ui.alloc_id("keyboard navigation");
    if ui.ctx().input.pointer_pressed {
        ui.ctx_mut().memory.data_insert(focus, false);
    } else if step.is_some()
        || has_keys && is_ours(ui, state) && !ui.ctx().input.key_presses.is_empty()
    {
        ui.ctx_mut().memory.data_insert(focus, true);
    }
    cells.has_keys = has_keys && is_ours(ui, state);
    cells.keyboard = cells.has_keys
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
    let Vec2 {
        x: width,
        y: height,
    } = ui.available_size();
    let size_id = ui.alloc_id("grid size");
    let last = ui.ctx().memory.data_get::<Vec2>(size_id).copied();
    let shrank = last.is_some_and(|last| height < last.y);
    let narrowed = last.is_some_and(|last| width < last.x);
    ui.ctx_mut()
        .memory
        .data_insert(size_id, Vec2::new(width, height));
    let mut reveal_row = reveal.as_deref().and_then(place);
    if shrank && reveal_row.is_none() {
        reveal_row = open.as_ref().and_then(|cell| place(&cell.cell.0));
    }
    // A narrower tab keeps the cell in work in sight, too.
    let goes_there = reveal.is_some() && !is_row_only;
    let column = marked.as_ref().filter(|_| goes_there || narrowed);
    let column = column.and_then(|(_, name)| place_of(name));

    let sort = state.view.sort.as_ref().and_then(|(by, is_down)| {
        let column = match by {
            SortBy::Key => columns.iter().position(Option::is_none)?,
            SortBy::Field(name) => place_of(name)?,
        };
        let down = SortDir::Descending;
        Some((column, if *is_down { down } else { SortDir::Ascending }))
    });
    // The rows can be in the order of a column that was taken out: it stays until another
    // heading is clicked.
    let has_hidden_sort = sort.is_none() && state.view.sort.is_some();
    let room = ui.available();
    // The row that adds one comes after the rows, where there are any.
    let has_add = !shown.is_empty() && !state.is_one_row();
    let mut table = Table::new("rows")
        .striped(false)
        .whole_columns()
        .row_height(ROW_H)
        .max_height(room.height() - HEADER_H)
        .max_width(room.width())
        .sort(sort)
        .reveal_row(reveal_row)
        .reveal_column(column)
        .foot_rows(usize::from(has_add));
    for (field, width) in columns.iter().zip(&widths) {
        let column = match field {
            None => sortable("Key", *width).help("The name of the row in the game's code"),
            Some(field) => sortable(field_label(field), *width)
                .help(column_help(field, abilities))
                .numeric(is_number(field))
                // Over the names, and not over their pictures.
                .indent(match abilities && joined && field.key == "name" {
                    true => TILE_W,
                    false => 0.0,
                }),
        };
        table = table.column(column);
    }
    let mut adds = false;

    let mut acts = Vec::new();
    let mut menu = None;
    let mut typed_key = None;
    let output = ui.named("rows", |ui| {
        table.show(ui, |body| {
            body.rows_named(
                shown.len() + usize::from(has_add),
                // No key has a space.
                |at| {
                    shown
                        .get(at)
                        .map_or("add row".into(), |at| rows[*at].0.clone())
                },
                |at, row| {
                    let Some((key, value)) = shown.get(at).map(|at| &rows[*at]) else {
                        row.background(|ui, rect| adds = add_row(ui, rect));
                        return;
                    };
                    // Only the marked row has its cells as the fields that they are: under
                    // the pointer a row is filled, so that no edges flash as it moves.
                    let is_marked = marked.as_ref().is_some_and(|(marked, _)| marked == key);
                    row.background(|ui, rect| {
                        if let Some(at) = context_menu_opens(ui, rect) {
                            // Under its row: the cells that it is about stay to be read.
                            menu = Some((key.clone(), Pos2::new(at.x, rect.max.y)));
                        }
                        // No lines between the rows: the fields of the cells say where
                        // one ends.
                        let style = ui.style();
                        if is_marked {
                            ui.painter().selected_row(rect, 0.0, &style);
                        } else if ui.contains_pointer(rect) {
                            ui.painter().hovered_row(rect, 0.0, &style);
                        }
                    });
                    for field in &columns {
                        let Some(field) = field else {
                            row.cell(|ui| {
                                let first = fields.first().copied();
                                let wrong = |new: &str| state.wrong_key(new);
                                let typed =
                                    key_cell(ui, &cells, key, first, is_marked, &wrong, &mut acts);
                                typed_key =
                                    typed.map(|text| (key.clone(), text)).or(typed_key.take());
                            });
                            continue;
                        };
                        row.cell(|ui| {
                            if abilities && !uses_field(value, &field.key) {
                                return unused_cell(ui, value, &field.key);
                            }
                            let mut area = ui.available();
                            if joined && field.key == "name" && abilities {
                                kind_tile(ui, icons, area, value);
                                area.min.x += TILE_W;
                            }
                            let height = ui.style().metrics.control_height;
                            let area = Rect::from_center_size(
                                area.center(),
                                Vec2::new(area.width(), height),
                            );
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
                                            let value = value.field(&field.key);
                                            cell(ui, &cells, at, value, is_marked, &mut acts);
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
    // It is about the row that was pressed, which is marked from the next frame on.
    let of = menu.as_ref().map(|(key, _)| key.as_str());
    let menu_name = of.or(state.selected()).map(|key| name_of(state, key));
    let menu_name = menu_name.unwrap_or_default();
    if let Some((key, _)) = menu {
        let field = marked.as_ref().map(|(_, field)| field.clone());
        if let Some(field) = field.or_else(|| fields.first().map(|it| it.key.clone())) {
            acts.push(Act::Mark((key, field)));
        }
    }
    if !state.is_one_row() {
        context_menu_at(ui, "row menu", open_at, |ui| {
            acts.extend(row_menu(ui, row_entries, &menu_name));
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
    let sorted = output.sort.and_then(|(column, dir)| {
        let by = match columns.get(column)? {
            None => SortBy::Key,
            Some(field) => SortBy::Field(field.key.clone()),
        };
        Some((by, dir == SortDir::Descending))
    });
    if sorted.is_some() || !has_hidden_sort {
        state.view.sort = sorted;
    }
    state.list = cells.list.get();
    // What is typed here, for the details, which are drawn after the grid.
    let in_cell = open.as_ref().filter(|open| is_drawn && open.has_keys);
    let in_cell = in_cell.map(|open| Typed {
        row: open.cell.0.clone(),
        field: Some(open.cell.1.clone()),
        text: open.text.clone(),
        in_grid: true,
    });
    let in_key = typed_key.map(|(row, text)| Typed {
        row,
        field: None,
        text,
        in_grid: true,
    });
    let typed = in_cell.or(in_key);
    // A key that is typed here is no part of the table yet: it is unsaved from now on.
    if let Some(key) = typed.as_ref().filter(|typed| typed.field.is_none()) {
        state.types(key);
    }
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
    // After the open cell is the table's again: a text in it that is no value goes with a
    // word.
    if adds {
        state.leave_cell();
        state.dialog = Some(TableDialog::new_row(state, None));
    }
    state.typed = typed;
    acts
}

/// Its values are numbers that one compares: at the right edge, the unit after them.
fn is_number(field: &Field) -> bool {
    let kind = inner_kind(&field.kind);
    matches!(kind, Kind::Int(_) | Kind::F32 | Kind::Angle(_))
}

/// The row after the last one: the button that adds one. Returns whether it was clicked.
fn add_row(ui: &mut Ui, row: Rect) -> bool {
    let add = Button::add(ui, "Add Row").tooltip("Add Row (Insert)");
    let size = add.desired_size(ui);
    let at = Pos2::new(row.min.x + CELL_PAD, row.center().y - size.y * 0.5);
    ui.name_next("Add Row");
    add.at(Rect::from_min_size(at, size)).show(ui).clicked
}

/// The picture of the kind of an ability, before its name.
fn kind_tile(ui: &mut Ui, icons: &HashMap<String, TextureId>, area: Rect, row: &Value) {
    let (icon, color) = kind_icon(row);
    let center = Pos2::new(area.min.x + TILE * 0.5, area.center().y);
    let rect = Rect::from_center_size(center, Vec2::splat(TILE));
    // That of the head of the details, smaller: one picture for one row.
    let icon = icons.get(icon).copied();
    Tile { icon, color }.paint(ui, rect, 16.0);
}

/// The cell of a field that the kind of this ability goes without.
fn unused_cell(ui: &mut Ui, row: &Value, field: &str) {
    let room = ui.available();
    let dim = ui.style().palette.text_secondary;
    let kind = ability_kind(row).map(sentence).unwrap_or_default();
    let why = format!("Not used by {kind}");
    let id = ui.alloc_id("unused");
    ui.name_next(field);
    ui.record(id, WidgetKind::Label, &why, room);
    line_text(ui, room.max.x - 12.0, room, 12.0, "\u{2013}", dim);
    if ui.contains_pointer(room) {
        show_tooltip_for(ui, room, &why);
    }
}

fn sortable(header: impl Into<String>, width: f32) -> Column {
    Column::new(header, width)
        .min_width(48.0)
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
    let ramp = super::theme::ramp();
    match name {
        "Strike" => ("node-event", ramp[0].bright),
        "Projectile" => ("particles", ramp[1].bright),
        "NovaAoe" | "Nova AoE" | "Nova aoe" | "Nova Aoe" => ("point-light", ramp[2].bright),
        // No plus: the row under the last one adds a row with it. The figure is of one pink:
        // on the tile of a deep tone it has 4.5:1, which it has on none of the bright ones.
        "Heal" => ("character", ramp[6].deep),
        _ => ("list-view", ramp[6].bright),
    }
}

fn key_cell(
    ui: &mut Ui,
    cells: &Cells,
    key: &str,
    first: Option<&Field>,
    is_marked: bool,
    wrong_key: &dyn Fn(&str) -> Option<String>,
    acts: &mut Vec<Act>,
) -> Option<String> {
    let wrong = cells.mistakes.get(&(key, None)).copied();
    let style = ui.style();
    let room = ui.available();
    let height = style.metrics.control_height;
    let field = Rect::from_center_size(room.center(), Vec2::new(room.width(), height));
    let typed = cells.typed.filter(|it| it.row == key && it.field.is_none());
    if let Some(typed) = typed {
        ui.name_next("row key");
        typed_cell(ui, field, &typed.text, None);
        return None;
    }
    if is_marked {
        // The row that is edited has it as the field that it is in the details.
        let inside = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        // What is typed belongs to this row: the next one that is marked begins with its own.
        let id = Id::new(("row key field", key));
        let (typed, _) = ui.run_at(field, Direction::TopDown, id, inside, |ui| {
            key_field(ui, id, key, wrong, wrong_key, acts)
        });
        return typed;
    }
    // A key can be changed as a name can: it is as bright.
    let color = match wrong {
        Some(_) => cells.error,
        None => style.palette.text,
    };
    let id = ui.alloc_id("cell");
    let response = ui.interact(id, room.expand(3.0));
    // A field can be called `key`.
    ui.name_next("row key");
    if let Some(node) = ui.record(id, WidgetKind::Region, key, room) {
        node.value = Some(key.into());
        // What is wrong with it, for a script.
        node.enabled = wrong.is_none();
    }
    let ground = style.palette.input.with_alpha(REST_GROUND);
    ui.painter()
        .rect_filled(field, style.rounding.widget, ground);
    // In the letters of every field, as the details have it.
    let font = style.fonts.body;
    let cut = crusty_gui::text::Elide::End;
    let width = (room.width() - 2.0 * CELL_PAD).max(0.0);
    let shown = ui.painter().elide(key, font, width, cut);
    let size = ui.painter().measure_text(&shown, font, None);
    let at = Pos2::new(room.min.x + CELL_PAD, room.center().y - size.y * 0.5);
    ui.painter().text(at, &shown, font, color, None);
    if response.hovered {
        show_tooltip_for(ui, room, wrong.unwrap_or(key));
    }
    if response.clicked {
        ui.ctx_mut().clear_focus();
        let column = cells.marked.map(|(_, column)| column.clone());
        let column = column.or(first.map(|field| field.key.clone()));
        acts.extend(column.map(|column| Act::Mark((key.into(), column))));
    }
    None
}

/// The key of the marked row as a field in the grid. What is typed is taken when the field
/// is left, as in the details. `wrong`: what the table has against the key as it is.
/// Returns what it holds while somebody types in it.
fn key_field(
    ui: &mut Ui,
    id: Id,
    key: &str,
    wrong: Option<&str>,
    wrong_key: &dyn Fn(&str) -> Option<String>,
    acts: &mut Vec<Act>,
) -> Option<String> {
    let room = ui.available();
    let held = ui.ctx().memory.data_get::<String>(id).cloned();
    let mut text = held.unwrap_or_else(|| key.to_string());
    ui.name_next("row key");
    let edit = TextEdit::new(&mut text)
        .width(room.width())
        .height(room.height())
        .show_full(ui);
    if edit.focused {
        leave_field_hints(ui, TYPING_HINTS);
    }
    let typed = edit.focused.then(|| text.clone());
    let typed_wrong = (text != key).then(|| wrong_key(&text)).flatten();
    if let Some(wrong) = typed_wrong.as_deref().or(wrong) {
        crusty_gui::widgets::warning_sign(ui, room);
        if edit.focused || ui.contains_pointer(room) {
            show_tooltip_for(ui, room, wrong);
        }
    }
    if edit.cancelled {
        text = key.to_string();
    } else if (edit.submitted || !edit.focused) && text != key {
        acts.push(Act::Rename(
            key.into(),
            std::mem::replace(&mut text, key.into()),
        ));
    }
    ui.ctx_mut().memory.data_insert(id, text);
    typed
}

/// What somebody types for this cell in the details, before it is taken. It follows that
/// field and keeps the look of the field that it is: nothing flickers between two looks.
/// `unit`: it is a number, with this after it.
fn typed_cell(ui: &mut Ui, room: Rect, text: &str, unit: Option<&str>) {
    let style = ui.style();
    // First: it has the name of the cell, and the ground under it has none.
    let id = ui.alloc_id("typed");
    if let Some(node) = ui.record(id, WidgetKind::Label, text, room) {
        node.value = Some(text.into());
    }
    // As the other cells of the marked row, which the details are about.
    let round = style.rounding.widget;
    ui.painter().rect_filled(room, round, style.palette.input);
    ui.painter()
        .rect_stroke(room, round, style.metrics.border, style.palette.stroke);
    let family = match unit {
        Some(_) => FontFamily::Mono,
        None => FontFamily::Ui,
    };
    paint_value(ui, room, text, family, unit.unwrap_or_default());
}

/// The text of a cell: a number ends at the right edge, with its unit after it, and what
/// is no number begins at the left one.
fn paint_value(ui: &mut Ui, room: Rect, text: &str, family: FontFamily, unit: &str) {
    let color = ui.style().palette.text;
    paint_value_in(ui, room, text, family, unit, color);
}

fn paint_value_in(
    ui: &mut Ui,
    room: Rect,
    text: &str,
    family: FontFamily,
    unit: &str,
    color: Color,
) {
    let style = ui.style();
    let font = style.fonts.body;
    if family != FontFamily::Mono {
        let width = (room.width() - 2.0 * CELL_PAD).max(0.0);
        let cut = crusty_gui::text::Elide::Middle;
        let shown = ui.painter().elide_family(text, font, width, cut, family);
        let size = ui.painter().measure_text_family(&shown, font, None, family);
        let at = Pos2::new(room.min.x + CELL_PAD, room.center().y - size.y * 0.5);
        ui.painter()
            .text_family(at, &shown, font, color, None, family);
        return;
    }
    let unit_size = ui.painter().measure_text(unit, font, None);
    let x = room.max.x - unit_size.x - CELL_PAD;
    if !unit.is_empty() {
        let at = Pos2::new(x, room.center().y - unit_size.y * 0.5);
        ui.painter()
            .text(at, unit, font, style.palette.text_secondary, None);
    }
    let size = ui.painter().measure_text_family(text, font, None, family);
    let left = x - size.x - if unit.is_empty() { 0.0 } else { UNIT_GAP };
    let at = Pos2::new(left, room.center().y - size.y * 0.5);
    ui.painter()
        .text_family(at, text, font, color, None, family);
}

/// A cell in which nobody types.
fn cell(
    ui: &mut Ui,
    cells: &Cells,
    (row, field): (&str, &Field),
    value: Option<&Value>,
    is_in_marked_row: bool,
    acts: &mut Vec<Act>,
) {
    let id = || (row.to_string(), field.key.clone());
    let is_marked = cells
        .marked
        .is_some_and(|(r, f)| r == row && *f == field.key);
    let wrong = cells.mistakes.get(&(row, Some(&*field.key))).copied();
    let room = ui.available();
    let style = ui.style();
    let typed = cells
        .typed
        .filter(|it| it.row == row && it.field.as_ref() == Some(&field.key));
    if let Some(typed) = typed {
        ui.name_next(&field.key);
        let unit = is_number(field).then(|| column_unit(field));
        return typed_cell(ui, room, &typed.text, unit);
    }
    // Every cell that can be edited has half of the ground of a field at rest, and no edge.
    // The marked row shows its cells as the fields that they are. A box has its own look.
    // One edge in the tab is orange, that of what the keys go to: the marked cell, until
    // somebody types in another field.
    let is_box = matches!((&field.kind, value), (Kind::Bool, Some(Value::Bool(_))));
    if !is_box {
        let round = style.rounding.widget;
        let (ground, edge) = match (is_in_marked_row, is_marked && cells.has_keys) {
            (_, true) => (style.palette.input, Some(style.palette.focus_ring)),
            (true, _) => (style.palette.input, Some(style.palette.stroke)),
            (false, _) => (style.palette.input.with_alpha(REST_GROUND), None),
        };
        ui.painter().rect_filled(room, round, ground);
        if let Some(edge) = edge {
            ui.painter()
                .rect_stroke(room, round, style.metrics.border, edge);
        }
    }
    if is_marked && wrong.is_none() && cells.keyboard {
        ui.painter().focus_ring(room, style.rounding.widget, &style);
    }
    if let Some(wrong) = wrong {
        // Also where there is no text that could be red.
        crusty_gui::widgets::warning_sign(ui, around(room));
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
        Some(value) => shown_text(field, value, cells.whole.contains(&field.key)),
        None => "Missing".into(),
    };
    let color = match value {
        Some(Value::None) => style.palette.text_secondary,
        _ => style.palette.text,
    };
    let held = value.and_then(|value| text_of(&field.kind, value));
    let held = held.unwrap_or_else(|| text.clone());
    let draw = |ui: &mut Ui| {
        let family = value.map_or(FontFamily::Ui, |value| family_of(field, value));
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
        paint_value_in(ui, room, &text, family, column_unit(field), color);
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
    // The arrow of a list is there in every row, so that a list is told from a text before
    // a click; quieter where the row is not the marked one.
    if !options(field).is_empty() {
        let color = style.palette.text_secondary;
        let color = match is_in_marked_row {
            true => color,
            false => color.with_alpha(color.a * REST_ARROW),
        };
        crusty_gui::widgets::paint_field_chevron_in(ui, room, false, color);
    }
    if response.clicked {
        ui.ctx_mut().clear_focus();
        acts.push(Act::Mark(id()));
        if (is_marked || response.double_clicked(ui)) && options(field).is_empty() {
            acts.push(Act::OpenMarked);
        }
    }
}

/// A value as people read it, in one line. `is_whole`: no number of its column has a
/// fraction.
fn shown_text(field: &Field, value: &Value, is_whole: bool) -> String {
    match value {
        Value::Choice(case, _) => sentence(case),
        // The digits that the number has, and one at least, as the field in the details:
        // `8.0 s` and `1.5 s`, and not the three of a moment on a ruler. Without a unit
        // none in a column of whole numbers.
        Value::F32(n) => match decimals_of(column_unit(field)) {
            Some((_, most)) => format_number(*n, LEAST_DIGITS, most.max(LEAST_DIGITS)),
            None if is_whole => format_number(*n, 0, 0),
            None => text_of(&field.kind, value).unwrap_or_default(),
        },
        Value::Text(text) => text.replace(['\n', '\r'], " "),
        value => text_of(&field.kind, value).unwrap_or_default(),
    }
}

/// A line of text that fills its cell.
fn text_cell(ui: &mut Ui, text: &str) -> (crusty_gui::response::Response, Rect) {
    let room = ui.available();
    let id = ui.alloc_id("cell");
    let response = ui.interact(id, room.expand(3.0));
    if let Some(node) = ui.record(id, WidgetKind::Region, text, room) {
        node.value = Some(text.into());
    }
    let color = ui.style().palette.text;
    line_text(ui, room.min.x, room, room.width(), text, color);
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
    let response = ComboBox::new("case")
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
    let mut edit = TextEdit::new(&mut open.text)
        .id(id)
        .width(room.width())
        .height(room.height())
        .request_focus(is_new);
    // A number stays where it was: at the right edge, before its unit.
    let unit = column_unit(field);
    if is_number(field) {
        let font = ui.style().fonts.body;
        let unit_w = match unit.is_empty() {
            true => 0.0,
            false => ui.painter().measure_text(unit, font, None).x + UNIT_GAP,
        };
        edit = edit.mono().at_end().inert_end(unit_w);
    }
    let edit = edit.show_full(ui);
    if is_number(field) {
        paint_value(ui, room, "", FontFamily::Mono, unit);
    }
    open.has_keys = edit.focused || is_new;
    if open.has_keys {
        leave_field_hints(ui, TYPING_HINTS);
    }
    if let Some(wrong) = &open.wrong {
        crusty_gui::widgets::warning_sign(ui, room);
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
        let label = field_label(&field);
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
    let whole = state.whole_fields();
    let mut rows = Rows::new(id, icons, assets, colors, &NoObjects);
    rows.in_file = true;
    rows.whole = &whole;
    rows.least_digits = Some(LEAST_DIGITS);
    rows.most_number = Some(NUMBER_W);
    // What is typed in the grid for this row stands here to read, until it is taken. What
    // is typed here is for the grid of the next frame.
    let in_grid = state.typed.take().filter(|typed| typed.row == row);
    let mut typed = None;
    for (index, (title, group)) in groups.iter().enumerate() {
        let body = |ui: &mut Ui| {
            if index == 0 {
                row_mistakes(ui, &mistakes, ty, &row);
            }
            let width = ui.available().width().min(DETAILS_W);
            let place = Rect::from_min_size(ui.cursor(), Vec2::new(width, ui.available().height()));
            let rows_id = id.with(("rows", index));
            let (_, used) = ui.run_at(place, Direction::TopDown, rows_id, options, |ui| {
                // The key comes after the name, as in the grid. Rows without names begin
                // with it.
                let has_key = index == 0 && !is_one_row;
                let has_name = group.first().is_some_and(|it| it.field.key == "name");
                let after_name = has_key && has_name && !is_plain;
                let key_row = |ui: &mut Ui, state: &mut TableEditorState| match in_grid
                    .as_ref()
                    .filter(|typed| typed.field.is_none())
                {
                    Some(in_grid) => {
                        read_row(ui, "Key", Some("Row key"), &in_grid.text, None);
                        None
                    }
                    None => key_row(ui, id, state, &row),
                };
                if has_key && !after_name {
                    typed = key_row(ui, state).or(typed.take());
                }
                if is_plain && known {
                    return rows.value(ui, ty, &value);
                }
                for (at, shown) in group.iter().enumerate() {
                    let top = ui.cursor();
                    let now = value.field(&shown.field.key);
                    let key = &shown.field.key;
                    let of_field = |typed: &&Typed| typed.field.as_ref() == Some(key);
                    if let Some(in_grid) = in_grid.as_ref().filter(of_field) {
                        let unit = is_number(&shown.field).then(|| column_unit(&shown.field));
                        read_row(ui, &shown.label, None, &in_grid.text, unit);
                    } else {
                        ui.ctx_mut().memory.typed_now = None;
                        rows.field(ui, &shown.label, &shown.field, now);
                        let text = ui.ctx_mut().memory.typed_now.take();
                        typed = text
                            .map(|text| Typed {
                                row: row.clone(),
                                field: Some(key.clone()),
                                text,
                                in_grid: false,
                            })
                            .or(typed.take());
                    }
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
                        crusty_gui::widgets::warning_sign(ui, rect);
                    }
                    if at == 0 && after_name {
                        typed = key_row(ui, state).or(typed.take());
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
    // A key or a number that is typed here is unsaved from its first letter on.
    if let Some(typed) = &typed {
        state.types(typed);
    }
    state.typed = typed;
}

/// A row of the details for what is typed in the grid, until the grid takes it: it follows
/// the cell, and keeps the look and the width of the field that it is.
/// It has the name of the field that it stands for: `name`, or else that of the row.
/// `unit`: it is a number, with this after it.
fn read_row(ui: &mut Ui, label: &str, name: Option<&str>, text: &str, unit: Option<&str>) {
    let slot = match unit {
        Some(unit) => ReadSlot::number(text, unit),
        None => ReadSlot::new(text),
    };
    let slot = slot.as_field();
    FormRow::new(label)
        .label_width(super::row_layout::label_width(ui.available_size().x))
        .show(ui, |ui| {
            if let Some(name) = name {
                ui.name_next(name);
            }
            let width = ui.available_size().x;
            let rect = match unit {
                Some(_) => slot.width(width.min(NUMBER_W)),
                None => slot,
            };
            let rect = rect
                .why("Typed in the grid: Enter applies it, Esc cancels")
                .show(ui);
            // With no name of its own it is the field of the row, and has the row's name:
            // that goes to a widget with no label.
            let id = ui.alloc_id("typed");
            if let Some(node) = name
                .is_none()
                .then(|| ui.record(id, WidgetKind::Label, "", rect))
                .flatten()
            {
                node.text = text.into();
            }
        });
}

/// A field of the marked row as the details show it.
struct Shown {
    label: String,
    field: Field,
    wrong: bool,
}

/// The key of the row, which is typed and taken when the field is left. Returns what
/// somebody types in it.
fn key_row(ui: &mut Ui, id: Id, state: &mut TableEditorState, row: &str) -> Option<Typed> {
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
    let typed = edit.inner.focused.then(|| Typed {
        row: row.to_string(),
        field: None,
        text: key.clone(),
        in_grid: false,
    });
    if edit.inner.cancelled {
        key = row.to_string();
    } else if (edit.inner.submitted || !edit.inner.focused) && key != row {
        let result = state.rename_row(row, &key);
        tell(state, result);
        key = row.to_string();
    }
    ui.ctx_mut().memory.data_insert(key_id, key);
    typed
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

/// Keep the same two actions as the row menu in reach while the fields scroll.
fn row_footer(ui: &mut Ui, sheet: &mut Rect, entries: &[Own]) -> Option<Act> {
    let [reset, revert] = entries else {
        return None;
    };
    let mut bar = *sheet;
    bar.min.y = bar.max.y - ui.style().metrics.control_height - 10.0;
    sheet.max.y = bar.min.y;
    let ground = ui.style().palette.elevated;
    ui.painter().rect_filled(bar, 0.0, ground);
    bar.min.y += 4.0;
    bar.max.x = bar.max.x.min(bar.min.x + DETAILS_W) - super::row_layout::END_W;
    let buttons = ButtonBar::new()
        .right(Button::new("Reset to Defaults").blocked(reset.why_not))
        .right(Button::new("Revert to Saved").blocked(revert.why_not));
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let id = ui.alloc_id("row actions");
    let (picked, _) = ui.run_at(bar, Direction::TopDown, id, options, |ui| buttons.show(ui));
    picked.map(|at| if at == 0 { Act::Reset } else { Act::Revert })
}

/// Back to the defaults, and back to what is saved, for the menu of the details: in that
/// order.
fn row_entries(state: &TableEditorState) -> Vec<Own> {
    let Some(row) = state.selected() else {
        return Vec::new();
    };
    let now = state.row(row);
    let changed = state.saved(row).is_some_and(|saved| Some(saved) != now);
    let defaults = now.is_some_and(|value| value == &state.table().new_row());
    let labels = match state.is_one_row() {
        true => ["Reset to Defaults", "Revert to Saved"],
        false => ["Reset Row to Defaults", "Revert Row to Saved"],
    };
    let why_not = [
        defaults.then_some("All fields already have their default values"),
        (!changed).then_some("No changes since the last save"),
    ];
    let entries = labels.into_iter().zip(why_not);
    entries
        .map(|(label, why_not)| Own { label, why_not })
        .collect()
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
                    let base = path.file_stem().unwrap_or_default().to_string_lossy();
                    let next =
                        crate::engine::assets::asset_source::free_file_name(&base, "csv", |file| {
                            path.with_file_name(file).exists()
                        });
                    NameState::Taken(path.with_file_name(next).display().to_string())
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
                    let (response, room) = text_cell(ui, line);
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
    use super::{kind_icon_for, spread, Fit, Room, Tile, NAME_MOST};

    #[test]
    fn free_room_goes_to_the_names_first_and_then_evenly_to_the_others() {
        let widths = [160.0, 80.0, 100.0];
        // No room to give: nothing changes, and the table scrolls.
        assert_eq!(spread(&widths, Some(0), 300.0), widths);
        // A little: all of it to the names.
        assert_eq!(spread(&widths, Some(0), 400.0), [220.0, 80.0, 100.0]);
        // More than the names take: they stop, and the others share the rest evenly.
        assert_eq!(spread(&widths, Some(0), 540.0), [NAME_MOST, 100.0, 120.0]);
        // A number does not stand far from the next one: the rest stays free at the end.
        assert_eq!(spread(&widths, Some(0), 2000.0), [NAME_MOST, 120.0, 150.0]);
        // Without a column of names all grow.
        assert_eq!(spread(&[80.0, 100.0], None, 200.0), [90.0, 110.0]);
    }
    use crate::engine::editor::theme::tokens::contrast_ratio;
    use crusty_gui::math::Color;

    #[test]
    fn the_figure_of_a_heal_is_read_on_its_tile() {
        // The one colour of the picture `character`.
        let figure = Color::from_srgb_u8(0xF4, 0x86, 0xBC, 255);
        let (icon, color) = kind_icon_for("Heal");
        assert_eq!(icon, "character");
        let panel = crusty_gui::style::Style::default().palette.panel;
        let contrast = contrast_ratio(figure, Tile::ground(panel, color));
        assert!(contrast >= 4.5, "{contrast}");
    }

    #[test]
    fn a_narrow_bar_puts_its_end_into_the_menu_and_cuts_nothing() {
        let room = |width: f32| Room {
            width,
            only: 0.0,
            columns: 180.0,
            publish: Some(130.0),
            published: 0.0,
            count: 60.0,
            end: 40.0,
        };
        // All of it, with the search at its most.
        let wide = room(830.0).fit();
        assert_eq!(
            wide,
            Fit {
                has_columns: true,
                has_publish: true,
                has_published: false,
                has_count: true,
                search: 180.0
            }
        );
        // What the server has is said where it is known, and gives way after the number of
        // rows.
        let known = |width: f32| Room {
            published: 140.0,
            ..room(width)
        };
        let all = known(770.0).fit();
        assert!(all.has_published && all.has_count && all.search == 180.0);
        let some = known(715.0).fit();
        assert!(some.has_published && !some.has_count);
        let none = known(600.0).fit();
        assert!(none.has_publish && !none.has_published);
        // The number of rows goes first, then the key for the server.
        let less = room(530.0).fit();
        assert!(less.has_columns && less.has_publish && !less.has_count);
        let narrow = room(410.0).fit();
        assert!(narrow.has_columns && !narrow.has_publish);
        assert!(narrow.search >= super::SEARCH_WHOLE);
        // Then the keys of the grid, and the search is shorter but whole.
        let least = room(230.0).fit();
        assert!(!least.has_columns && !least.has_publish && !least.has_count);
        assert!(least.search <= 230.0 - 40.0);
        assert!(room(30.0).fit().search >= 56.0);
    }
}
