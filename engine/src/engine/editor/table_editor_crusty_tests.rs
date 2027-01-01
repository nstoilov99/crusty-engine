//! The tab of a table under a pointer and a keyboard. The rows are those of
//! `table_editor_tests`.

use std::path::PathBuf;

use crusty_gui::context::Context;
use crusty_gui::input::{Event, Key, Modifiers, MouseButton, RawInput};
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::text::TextRenderer;
use game_shared::table::{Table, TableType};
use schema::Data;

use super::asset_browser::AssetBrowserPanel;
use super::keymap::{taken_keys, Action, Chord, Context as Keys, Keymap, KEYS_OF_DOCUMENTS};
use super::table_csv::text_of;
use super::table_editor::{SortBy, TableDialog, TableEditorState};
use super::table_editor_crusty::{table_editor_panel, TableEditorPanelCtx};
use super::table_editor_tests::beasts;
use super::table_samples::{self, Beast, Climate};
use crate::engine::rendering::GpuContext;

const SIZE: Vec2 = Vec2::new(1400.0, 700.0);

struct Screen {
    ctx: Context,
    text: TextRenderer,
    time: f64,
    assets: AssetBrowserPanel,
    state: TableEditorState,
    file: PathBuf,
    size: Vec2,
    /// Where the tab is.
    panel: Rect,
    keymap: Keymap,
    saves: usize,
}

impl Screen {
    fn new(name: &str, table: &Table) -> Option<Self> {
        let gpu = GpuContext::for_tests()?;
        let file = std::env::temp_dir().join(name);
        std::fs::write(&file, table.write()).unwrap();
        let types = [TableType::of::<Beast>(), TableType::of::<Climate>()];
        let state = TableEditorState::open(&file, table.ty().path, &types).unwrap();
        let mut ctx = Context::new();
        ctx.record_ui_tree(true);
        Some(Self {
            ctx,
            text: TextRenderer::new(gpu.device.clone(), [1024, 1024]),
            time: 0.0,
            assets: AssetBrowserPanel::new("no such folder".into(), None),
            state,
            file,
            size: SIZE,
            panel: Rect::from_min_size(Pos2::ZERO, SIZE),
            keymap: Keymap::default(),
            saves: 0,
        })
    }

    fn frame(&mut self, modifiers: Modifiers, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let screen_rect = Rect::from_min_size(Pos2::ZERO, self.size);
        let panel = self.panel;
        self.ctx.begin_frame(RawInput {
            screen_rect,
            pixels_per_point: 1.0,
            time: self.time,
            predicted_dt: 1.0 / 60.0,
            modifiers,
            events,
        });
        let ctx = TableEditorPanelCtx {
            state: &mut self.state,
            icons: &Default::default(),
            assets: &mut self.assets,
            focused: true,
        };
        // As the host does it: these keys before the tab is drawn, and what they mean after.
        self.keymap
            .take_keys(&mut self.ctx, Keys::Global, &KEYS_OF_DOCUMENTS);
        self.ctx.run_root(&mut self.text, screen_rect, |ui| {
            table_editor_panel(ui, panel, ctx);
        });
        for (_, action) in taken_keys(&mut self.ctx) {
            match action {
                Action::SAVE => self.saves += 1,
                Action::UNDO => drop(self.state.undo()),
                Action::REDO => drop(self.state.redo()),
                _ => self.state.clear_marked(),
            }
        }
        self.ctx.end_frame();
    }

    fn wait(&mut self) {
        // Of what opens, the place is known one frame later.
        for _ in 0..2 {
            self.frame(Modifiers::empty(), vec![]);
        }
        let tree = self.ctx.ui_tree().unwrap();
        assert_eq!(tree.problems, [""; 0]);
        assert_eq!(tree.duplicates(), [""; 0]);
    }

    fn click(&mut self, widget: &str) {
        self.wait();
        let pos = self.ctx.widget_point(widget);
        let pos = pos.unwrap_or_else(|e| panic!("{widget}: {e:?}"));
        self.frame(Modifiers::empty(), vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let press = Event::PointerButton {
                pos,
                button: MouseButton::Primary,
                pressed,
                modifiers: Modifiers::empty(),
            };
            self.frame(Modifiers::empty(), vec![press]);
        }
        // So that the next one is no double click.
        self.time += 1.0;
        self.wait();
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        let press = |pressed| Event::Key {
            key,
            pressed,
            repeat: false,
            modifiers,
        };
        self.frame(modifiers, vec![press(true), press(false)]);
        self.wait();
    }

    fn tap(&mut self, key: Key) {
        self.key(key, Modifiers::empty());
    }

    fn write(&mut self, text: &str) {
        self.frame(Modifiers::empty(), vec![Event::Text(text.into())]);
        self.wait();
    }

    fn has(&self, widget: &str) -> bool {
        self.ctx.widget_point(widget).is_ok()
    }

    /// The value of a cell, as the grid shows it.
    fn value(&self, row: &str, name: &str) -> String {
        let fields = self.state.table().ty().row.fields();
        let field = fields.iter().find(|field| field.key == name).unwrap();
        let value = self.state.row(row).unwrap().field(name).unwrap();
        text_of(&field.kind, value).unwrap()
    }

    /// The rows as the grid has them.
    fn rows(&mut self) -> Vec<String> {
        let shown = self.state.shown();
        let rows = self.state.table().rows();
        shown.iter().map(|&at| rows[at].0.clone()).collect()
    }

    fn marked(&self) -> (&str, &str) {
        let (row, field) = self.state.marked.as_ref().unwrap();
        (row, field)
    }

    fn undo(&mut self) -> Option<String> {
        self.state.undo()
    }
}

macro_rules! screen {
    ($name:expr, $table:expr) => {
        match Screen::new($name, $table) {
            Some(screen) => screen,
            None => return,
        }
    };
}

fn three() -> Table {
    let beast = |name: &str, legs| Beast {
        name: name.into(),
        legs,
        ..Default::default()
    };
    let rows = [("wolf", beast("Wolf", 4)), ("eel", beast("Eel", 0))];
    beasts(&[rows[0].clone(), rows[1].clone(), ("crab", beast("Crab", 8))])
}

#[test]
fn a_cell_is_edited_with_the_keyboard_alone() {
    let mut s = screen!("ui_keys", &three());
    s.wait();
    assert_eq!(s.marked(), ("wolf", "name"));
    s.tap(Key::ArrowDown);
    assert_eq!(s.marked(), ("eel", "name"));

    // Enter opens it with its text, and Enter goes on below.
    s.tap(Key::Enter);
    assert_eq!(s.state.open_cell().unwrap().text, "Eel");
    s.write("Moray");
    s.tap(Key::Enter);
    assert!(s.state.open_cell().is_none());
    assert_eq!(s.value("eel", "name"), "Moray");
    assert_eq!(s.marked(), ("crab", "name"));

    // What is typed replaces the value, and Escape leaves it.
    s.write("Ki");
    s.write("ng");
    assert_eq!(s.state.open_cell().unwrap().text, "King");
    s.tap(Key::Escape);
    assert_eq!(s.value("crab", "name"), "Crab");

    // Tab closes and goes to the next field; a list and a checkbox have no text to open.
    s.write("King");
    s.tap(Key::Tab);
    assert_eq!(s.value("crab", "name"), "King");
    assert_eq!(s.marked(), ("crab", "mood"));
    assert!(s.state.open_cell().is_none());
    s.key(Key::Tab, Modifiers::SHIFT);
    assert_eq!(s.marked(), ("crab", "name"));

    // Each cell was one step.
    assert_eq!(s.undo().as_deref(), Some("Set name of crab"));
    assert_eq!(s.undo().as_deref(), Some("Set name of eel"));
    assert_eq!(s.undo(), None);
}

#[test]
fn text_that_is_no_value_stays_until_it_is_right_or_dropped() {
    let mut s = screen!("ui_wrong", &three());
    s.click("rows/eel/legs");
    assert_eq!(s.marked(), ("eel", "legs"));
    s.write("many");
    s.tap(Key::Enter);
    assert!(s.state.open_cell().unwrap().wrong.is_some());
    assert_eq!(s.value("eel", "legs"), "0");

    // Another cell gets a click: this one stays as it is, and red.
    s.click("rows/wolf/name");
    assert_eq!(s.state.open_cell().unwrap().text, "many");
    assert_eq!(s.marked(), ("wolf", "name"));
    assert!(s.state.save(&s.file.clone()).is_err());
    // It goes with a word when another one opens.
    assert!(s.state.messages.is_empty());
    s.tap(Key::Enter);
    assert_eq!(s.state.open_cell().unwrap().text, "Wolf");
    assert_eq!(s.state.messages.len(), 1);
}

#[test]
fn a_click_marks_and_a_second_one_opens() {
    let mut s = screen!("ui_click", &three());
    s.click("rows/eel/weight");
    assert!(s.state.open_cell().is_none());
    assert_eq!(s.state.selected(), Some("eel"));
    s.click("rows/eel/weight");
    assert_eq!(s.state.open_cell().unwrap().text, "0.0");
    s.write("2.5");
    // A click elsewhere takes the text.
    s.click("rows/crab/row key");
    assert_eq!(s.value("eel", "weight"), "2.5");
    assert_eq!(s.marked(), ("crab", "weight"));

    s.click("rows/crab/can_swim");
    assert_eq!(s.value("crab", "can_swim"), "true");
    assert_eq!(s.marked(), ("crab", "can_swim"));

    // A list is there in the marked cell.
    s.click("rows/crab/mood");
    s.click("rows/crab/mood");
    s.click("rows/crab/mood/Angry");
    assert_eq!(s.value("crab", "mood"), "Angry");
}

#[test]
fn the_row_footer_resets_and_reverts_as_two_undoable_edits() {
    let mut s = screen!("ui_row_footer", &three());
    s.click("rows/wolf/name");
    s.click("Reset to Defaults");
    assert_eq!(s.value("wolf", "name"), "");
    s.click("Revert to Saved");
    assert_eq!(s.value("wolf", "name"), "Wolf");
    assert_eq!(s.undo().as_deref(), Some("Revert wolf"));
    assert_eq!(s.undo().as_deref(), Some("Reset wolf"));
    assert_eq!(s.value("wolf", "name"), "Wolf");
}

#[test]
fn a_number_typed_in_the_details_belongs_to_the_row_that_they_showed() {
    let mut s = screen!("ui_details", &three());
    s.click("rows/wolf/name");
    s.click("details/Weight");
    s.write("7");
    s.click("rows/eel/name");
    assert_eq!(s.value("wolf", "weight"), "7.0");
    assert_eq!(s.value("eel", "weight"), "0.0");
    assert_eq!(s.state.selected(), Some("eel"));
    assert_eq!(s.undo().as_deref(), Some("Set weight of wolf"));
}

#[test]
fn what_is_typed_in_the_grid_or_in_the_details_is_in_the_other_at_once() {
    let mut s = screen!("ui_typed", &three());
    let text_of =
        |s: &Screen, widget: &str| s.ctx.ui_tree().unwrap().find(widget).unwrap().text.clone();
    s.click("rows/eel/weight");
    s.click("rows/eel/weight");
    s.write("2.5");
    // The details, drawn after the grid, have it to read in the same frame, and not the
    // number that the row still has.
    assert_eq!(text_of(&s, "details/Weight"), "2.5");
    assert_eq!(s.value("eel", "weight"), "0.0");
    // Dropped, it is gone from both.
    s.tap(Key::Escape);
    assert_eq!(s.state.typed, None);
    assert_eq!(s.value("eel", "weight"), "0.0");

    // The other way round: the cell shows what is typed in the details.
    s.click("details/Weight");
    s.write("7");
    let typed = s.state.typed.clone().expect("typed in the details");
    assert_eq!((typed.row.as_str(), typed.text.as_str()), ("eel", "7"));
    assert!(!typed.in_grid);
    assert_eq!(text_of(&s, "rows/eel/weight"), "7");
    s.tap(Key::Enter);
    assert_eq!(s.state.typed, None);
    assert_eq!(s.value("eel", "weight"), "7.0");
}

/// It has what the field gives the row when it is left.
#[test]
fn a_copy_for_a_crash_has_the_number_that_the_field_takes() {
    let mut s = screen!("ui_copy", &three());
    let weight = schema::Value::F32(1.23456);
    s.state.set("wolf", &"weight".into(), weight).unwrap();
    s.click("rows/wolf/name");
    let before = s.state.table().write();
    s.click("details/Weight");
    s.wait();
    assert!(!s.state.is_editing());
    assert_eq!(s.state.text(), before, "nobody typed");
    for (typed, taken) in [("2.50", "weight: 2.5,"), ("1,000", "weight: 1000.0")] {
        s.key(Key::Char('a'), Modifiers::CTRL);
        s.write(typed);
        assert!(s.state.text().contains(taken), "{}", s.state.text());
    }
    // No number, and one that was given up in this frame.
    s.key(Key::Char('a'), Modifiers::CTRL);
    s.write("NaN");
    assert_eq!(s.state.text(), before);
    s.write("7");
    s.tap(Key::Escape);
    assert_eq!(s.state.text(), before);
}

/// The arrows are for the grid while it has the keyboard, and not for a button beside it.
#[test]
fn an_arrow_at_a_button_moves_no_mark() {
    let mut s = screen!("ui_arrow", &three());
    s.click("rows/wolf/name");
    s.click("filter");
    s.tap(Key::Tab);
    let at = s.ctx.memory.focused_widget;
    assert!(at.is_some() && !s.ctx.text_focused());
    s.tap(Key::ArrowDown);
    assert_eq!(s.marked(), ("wolf", "name"));
    assert_eq!(s.ctx.memory.focused_widget, at);
}

#[test]
fn numbers_of_the_grid_have_the_digits_that_they_have() {
    let mut s = screen!("ui_digits", &three());
    s.click("rows/eel/weight");
    s.click("rows/eel/weight");
    s.write("2.5");
    s.tap(Key::Enter);
    s.click("rows/wolf/name");
    let text_of =
        |s: &Screen, widget: &str| s.ctx.ui_tree().unwrap().find(widget).unwrap().text.clone();
    // At least one digit, and no zeros behind the last one that says something.
    assert_eq!(text_of(&s, "rows/eel/weight"), "2.5");
    assert_eq!(text_of(&s, "rows/crab/weight"), "0.0");
}

#[test]
fn delete_empties_a_cell_and_never_takes_the_row() {
    let mut s = screen!("ui_delete", &three());
    s.click("rows/wolf/loot");
    s.write("5");
    s.tap(Key::Enter);
    assert_eq!(s.value("wolf", "loot"), "5.0");
    s.tap(Key::ArrowUp);
    s.tap(Key::Delete);
    assert_eq!(s.value("wolf", "loot"), "");
    s.click("rows/wolf/name");
    s.tap(Key::Delete);
    assert_eq!(s.value("wolf", "name"), "Wolf");
    assert_eq!(s.state.table().rows().len(), 3);
}

#[test]
fn rows_come_and_go_with_the_menu() {
    let mut s = screen!("ui_rows", &three());
    s.click("Row");
    s.click("Duplicate");
    assert!(s.has("Duplicate wolf"));
    s.click("Duplicate wolf/Add");
    assert_eq!(s.state.selected(), Some("wolf_2"));
    assert_eq!(s.value("wolf_2", "legs"), "4");
    s.click("Row");
    s.click("Delete");
    assert!(s.state.row("wolf_2").is_none());
    assert_eq!(s.state.selected(), Some("eel"));
    // The first one, and then the last one.
    s.click("rows/wolf/name");
    s.click("Row");
    s.click("Delete");
    assert_eq!(s.state.selected(), Some("eel"));
    s.click("rows/crab/name");
    s.click("Row");
    s.click("Delete");
    assert_eq!(s.state.selected(), Some("eel"));
}

#[test]
fn the_menu_of_a_row_says_which_row_it_is_about() {
    let mut s = screen!("ui_menu_name", &three());
    s.click("rows/eel/name");
    s.click("Row");
    let text_of = |widget: &str| s.ctx.ui_tree().unwrap().find(widget).unwrap().text.clone();
    assert!(
        text_of("Duplicate").starts_with("Duplicate Eel"),
        "{}",
        text_of("Duplicate")
    );
    assert!(
        text_of("Delete").starts_with("Delete Eel"),
        "{}",
        text_of("Delete")
    );
}

#[test]
fn a_data_asset_has_no_grid_until_it_needs_one() {
    let mut s = screen!(
        "ui_asset",
        &one("\"climate\": (heat: 3.0, is_wet: false, clouds: 0.0)")
    );
    s.wait();
    assert!(!s.has("rows/climate/heat") && !s.has("Add Row") && !s.has("Row"));
    s.click("details/Heat");
    s.write("5");
    s.tap(Key::Enter);
    assert_eq!(s.value("climate", "heat"), "5.0");
    s.click("more");
    s.click("Export");
    assert!(s.has("Export CSV"));

    // Two rows cannot both be the one: the grid is there to take one away.
    let two = one("\"climate\": (heat: 3.0, is_wet: false, clouds: 0.0), \"other\": (heat: 4.0, is_wet: false, clouds: 0.0)");
    let mut s = screen!("ui_asset_two", &two);
    s.wait();
    assert!(s.has("rows/other/heat") && s.has("mistakes"));
}

fn one(rows: &str) -> Table {
    let text = format!("(table: \"Climate\", version: 1, rows: {{{rows}}})");
    let types = [TableType::of::<Climate>()];
    Table::parse(&text, &types).unwrap().0
}

#[test]
fn a_click_ends_on_the_row_on_which_it_began() {
    let mut s = screen!("ui_sorted", &three());
    s.click("rows/Legs");
    assert_eq!(s.rows(), ["eel", "wolf", "crab"]);
    s.click("rows/eel/legs");
    s.write("9");
    // The press ends the edit, by which the eel becomes the last one.
    s.click("rows/wolf/name");
    assert_eq!(s.marked(), ("wolf", "name"));
    assert_eq!(s.rows(), ["wolf", "crab", "eel"]);

    // Enter goes to the row that was below.
    s.click("rows/wolf/legs");
    s.write("20");
    s.tap(Key::Enter);
    assert_eq!(s.marked(), ("crab", "legs"));
    assert_eq!(s.rows(), ["crab", "eel", "wolf"]);
}

#[test]
fn a_checkbox_works_with_the_keys_of_the_marked_cell() {
    let mut s = screen!("ui_box", &three());
    s.click("rows/wolf/can_swim");
    assert_eq!(s.value("wolf", "can_swim"), "true");
    s.tap(Key::ArrowDown);
    assert_eq!(s.marked(), ("eel", "can_swim"));
    let before = s.value("eel", "can_swim");
    s.tap(Key::Space);
    assert_eq!(s.value("wolf", "can_swim"), "true");
    assert_ne!(s.value("eel", "can_swim"), before);
    s.tap(Key::Enter);
    assert_eq!(s.value("eel", "can_swim"), before);
}

#[test]
fn a_list_opens_with_a_key() {
    let mut s = screen!("ui_list", &three());
    s.click("rows/wolf/mood");
    s.tap(Key::Enter);
    assert!(s.has("rows/wolf/mood/Angry"));
    s.tap(Key::ArrowDown);
    s.tap(Key::ArrowDown);
    s.tap(Key::Enter);
    assert!(!s.has("rows/wolf/mood/Angry"));
    assert_eq!(s.value("wolf", "mood"), "Angry");
    // The next arrow is for the grid again, and so is the next Enter.
    s.tap(Key::ArrowDown);
    assert_eq!(s.marked(), ("eel", "mood"));
    s.tap(Key::F(2));
    assert!(s.has("rows/eel/mood/Angry"));
    s.tap(Key::Escape);
    s.tap(Key::ArrowLeft);
    s.tap(Key::Enter);
    assert_eq!(s.state.open_cell().unwrap().text, "Eel");
}

#[test]
fn tab_goes_on_in_the_next_row() {
    let mut s = screen!("ui_tab", &three());
    s.click("rows/wolf/other");
    s.tap(Key::Tab);
    assert_eq!(s.marked(), ("eel", "name"));
    s.key(Key::Tab, Modifiers::SHIFT);
    assert_eq!(s.marked(), ("wolf", "other"));
    // There is nothing after the last cell.
    s.click("rows/crab/other");
    s.tap(Key::Tab);
    assert_eq!(s.marked(), ("crab", "other"));
}

#[test]
fn the_selected_row_stays_in_sight_when_the_filter_goes() {
    let mut s = screen!("ui_filter", &table_samples::beasts(500));
    s.click("filter");
    s.write("beast_0400");
    s.click("rows/beast_0400/name");
    s.click("clear filter");
    assert!(s.has("rows/beast_0400/name"));
    s.click("rows/Name");
    s.click("rows/Name");
    assert!(s.has("rows/beast_0400/name"));
}

#[test]
fn the_row_after_the_last_one_adds_a_row() {
    let mut s = screen!("ui_add_last", &three());
    s.click("rows/add row/Add Row");
    assert!(s.state.dialog.is_some());
    s.write("owl");
    s.tap(Key::Enter);
    assert_eq!(s.state.selected(), Some("owl"));
}

#[test]
fn a_dialog_does_not_wait_for_a_text_that_is_no_value() {
    let mut s = screen!("ui_add_wrong", &three());
    s.click("rows/wolf/legs");
    s.write("many");
    s.click("rows/add row/Add Row");
    assert_eq!(s.state.messages.len(), 1);
    s.write("owl");
    s.tap(Key::Enter);
    assert_eq!(s.state.selected(), Some("owl"));
}

#[test]
fn keys_pressed_fast_reach_the_next_cell() {
    let mut s = screen!("ui_fast", &three());
    s.click("rows/wolf/legs");
    let enter = || Event::Key {
        key: Key::Enter,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::empty(),
    };
    for text in ["5", "6", "7"] {
        s.frame(Modifiers::empty(), vec![Event::Text(text.into())]);
        s.frame(Modifiers::empty(), vec![enter()]);
    }
    s.wait();
    let legs = ["wolf", "eel", "crab"].map(|row| s.value(row, "legs"));
    assert_eq!(legs, ["5", "6", "7"]);

    // The same if a slow frame gets all of it at once.
    s.click("rows/wolf/legs");
    let keys = ["15", "16", "17"].map(|text| [Event::Text(text.into()), enter()]);
    s.frame(Modifiers::empty(), keys.into_iter().flatten().collect());
    for _ in 0..6 {
        s.wait();
    }
    let legs = ["wolf", "eel", "crab"].map(|row| s.value(row, "legs"));
    assert_eq!(legs, ["15", "16", "17"]);

    // Tab goes to a cell that is closed, and two letters are one text.
    s.click("rows/wolf/can_swim");
    s.tap(Key::Tab);
    for text in ["1", "2"] {
        s.frame(Modifiers::empty(), vec![Event::Text(text.into())]);
    }
    s.wait();
    assert_eq!(s.state.open_cell().unwrap().text, "12");
}

#[test]
fn a_typed_key_is_taken_when_its_row_is_scrolled_away() {
    let mut s = screen!("ui_key_scrolled", &table_samples::beasts(500));
    let key = s.rows()[0].clone();
    let field = format!("rows/{key}/row key");
    s.click(&field);
    s.click(&field);
    s.key(Key::Char('a'), Modifiers::CTRL);
    s.write("zebra");
    assert!(s.state.is_editing() && !s.state.is_dirty());
    let pos = s.ctx.widget_point(&field).unwrap();
    s.frame(Modifiers::empty(), vec![Event::PointerMoved(pos)]);
    for _ in 0..4 {
        let wheel = Event::Scroll(Vec2::new(0.0, -500.0));
        s.frame(Modifiers::empty(), vec![wheel]);
    }
    s.wait();
    assert!(
        !s.has(&field) && !s.has("rows/zebra/row key"),
        "out of view"
    );
    assert!(s.state.row("zebra").is_some() && s.state.row(&key).is_none());
    assert!(s.state.is_dirty() && !s.state.is_editing());
    // Its field does not give it once more when undo brings the row back.
    assert!(s.undo().is_some());
    for _ in 0..4 {
        s.wait();
    }
    assert!(s.state.row(&key).is_some() && !s.state.is_dirty());
}

#[test]
fn nothing_is_typed_in_the_grid_behind_a_dialog() {
    let mut s = screen!("ui_behind", &three());
    s.click("rows/wolf/name");
    let file = s.file.with_extension("csv");
    std::fs::write(&file, "key,name\nwolf,Wolf\n").unwrap();
    s.click("more");
    s.click("Import");
    s.key(Key::Char('a'), Modifiers::CTRL);
    s.write(&file.display().to_string());
    s.tap(Key::Enter);
    let dialog = format!("Import {}", file.display()).replace(['/', '\\'], "|");
    assert!(s.has(&format!("{dialog}/Close")) || s.has(&format!("{dialog}/Cancel")));
    s.write("x");
    s.tap(Key::ArrowDown);
    s.tap(Key::Tab);
    assert!(s.state.open_cell().is_none());
    assert_eq!(s.marked(), ("wolf", "name"));
    s.tap(Key::Escape);
    s.tap(Key::ArrowDown);
    assert_eq!(s.marked(), ("eel", "name"));
}

#[test]
fn an_import_names_every_row_that_goes() {
    let mut s = screen!("ui_gone", &table_samples::beasts(500));
    let file = s.file.with_extension("csv");
    let csv = super::table_csv::write(s.state.table()).unwrap();
    let kept: Vec<_> = csv.lines().take(3).collect();
    std::fs::write(&file, kept.join("\n")).unwrap();
    s.click("more");
    s.click("Import");
    s.key(Key::Char('a'), Modifiers::CTRL);
    s.write(&file.display().to_string());
    s.tap(Key::Enter);
    let dialog = format!("Import {}", file.display()).replace(['/', '\\'], "|");
    let line = |at| format!("{dialog}/lines/row{at}/line");
    assert!(s.has(&line(0)) && !s.has(&line(497)));
    let pos = s.ctx.widget_point(&line(3)).unwrap();
    s.frame(Modifiers::empty(), vec![Event::PointerMoved(pos)]);
    for _ in 0..200 {
        let wheel = Event::Scroll(Vec2::new(0.0, -500.0));
        s.frame(Modifiers::empty(), vec![wheel]);
    }
    s.wait();
    assert!(s.has(&line(497)));
}

#[test]
fn the_file_waits_until_nobody_types() {
    let mut s = screen!("ui_reload", &three());
    s.click("rows/wolf/name");
    s.click("details/Weight");
    let text = s.state.table().write().replace("\"Eel\"", "\"Moray\"");
    std::fs::write(&s.file, text).unwrap();
    assert_eq!(s.state.look_at(&s.file.clone()), Ok(false));
    assert_eq!(s.value("eel", "name"), "Eel");
    // Nothing was typed, so nothing is lost by it.
    s.click("rows/crab/name");
    assert_eq!(s.value("eel", "name"), "Moray");
    assert!(s.state.disk().is_none() && !s.state.is_dirty());

    // Something was: the user says.
    s.click("details/Weight");
    let text = s.state.table().write().replace("\"Moray\"", "\"Conger\"");
    std::fs::write(&s.file, text).unwrap();
    assert_eq!(s.state.look_at(&s.file.clone()), Ok(false));
    s.write("3");
    s.click("rows/wolf/name");
    assert_eq!(s.value("crab", "weight"), "3.0");
    assert_eq!(s.value("eel", "name"), "Moray");
    assert!(s.has("Reload"));
}

#[test]
fn the_only_row_of_a_data_asset_is_always_marked() {
    let two = "\"other\": (heat: 4.0, is_wet: false, clouds: 0.0), \"climate\": (heat: 3.0, is_wet: false, clouds: 0.0)";
    let mut s = screen!("ui_asset_first", &one(two));
    s.click("rows/other/heat");
    s.click("Row");
    s.click("Delete");
    assert_eq!(s.state.selected(), Some("climate"));
    assert!(s.has("details/Heat"));
    // Also after a step that takes the marked one away.
    s.undo();
    s.wait();
    s.click("rows/other/heat");
    s.state.redo();
    s.wait();
    assert_eq!(s.state.selected(), Some("climate"));
    assert!(s.has("details/Heat"));
}

#[test]
fn a_change_on_disk_leaves_an_open_cell_and_the_scroll_alone() {
    let mut s = screen!("ui_strip", &table_samples::beasts(500));
    s.click("rows/beast_0000/legs");
    s.tap(Key::End);
    s.tap(Key::Enter);
    let text = s
        .state
        .table()
        .write()
        .replace("Beast 7\"", "Beast Seven\"");
    std::fs::write(&s.file, text).unwrap();
    assert_eq!(s.state.look_at(&s.file.clone()), Ok(false));
    s.wait();
    assert!(s.has("Reload") && s.has("rows/beast_0499/legs"));
    s.write("12");
    assert_eq!(s.state.open_cell().unwrap().text, "12");
    s.tap(Key::Enter);
    assert_eq!(s.value("beast_0499", "legs"), "12");
    assert_eq!(s.value("beast_0007", "name"), "Beast 7");
}

#[test]
fn a_change_on_disk_waits_for_an_open_list() {
    let mut s = screen!("ui_strip_list", &three());
    s.click("rows/wolf/mood");
    s.tap(Key::Enter);
    let text = s.state.table().write().replace("\"Eel\"", "\"Moray\"");
    std::fs::write(&s.file, text).unwrap();
    assert_eq!(s.state.look_at(&s.file.clone()), Ok(false));
    s.wait();
    assert!(s.has("rows/wolf/mood/Angry"));
    s.tap(Key::Escape);
    assert_eq!(s.value("eel", "name"), "Moray");
}

#[test]
fn a_tab_that_a_click_hides_is_not_busy() {
    let mut s = screen!("ui_hidden", &three());
    s.panel.min.y = 40.0;
    s.wait();
    let press = Event::PointerButton {
        pos: Pos2::new(20.0, 10.0),
        button: MouseButton::Primary,
        pressed: true,
        modifiers: Modifiers::empty(),
    };
    s.frame(Modifiers::empty(), vec![press]);
    let text = s.state.table().write().replace("\"Eel\"", "\"Moray\"");
    std::fs::write(&s.file, text).unwrap();
    assert_eq!(s.state.look_at(&s.file.clone()), Ok(true));
}

#[test]
fn a_text_that_is_put_right_later_marks_its_cell() {
    let mut s = screen!("ui_back", &three());
    s.click("rows/wolf/legs");
    s.write("many");
    s.tap(Key::Enter);
    s.click("rows/eel/weight");
    assert_eq!(s.marked(), ("eel", "weight"));
    s.click("rows/wolf/legs");
    assert_eq!(s.marked(), ("wolf", "legs"));
    s.key(Key::Char('a'), Modifiers::CTRL);
    s.write("6");
    s.tap(Key::Enter);
    assert_eq!(s.value("wolf", "legs"), "6");
    assert_eq!(s.marked(), ("eel", "legs"));
}

#[test]
fn a_box_in_the_details_keeps_its_keys() {
    let mut s = screen!("ui_details_box", &three());
    s.click("rows/wolf/name");
    s.click("details/Can swim");
    assert_eq!(s.value("wolf", "can_swim"), "true");
    s.write(" ");
    assert!(s.state.open_cell().is_none());
    s.tap(Key::Tab);
    assert_eq!(s.marked(), ("wolf", "name"));
    // A list in the grid is another matter.
    s.click("rows/wolf/mood");
    s.click("rows/wolf/mood");
    s.click("rows/wolf/mood/Angry");
    s.tap(Key::Tab);
    assert_eq!(s.marked(), ("wolf", "can_swim"));
}

#[test]
fn a_low_window_has_room_for_the_buttons_of_an_import() {
    let mut s = screen!("ui_low", &table_samples::beasts(500));
    s.size = Vec2::new(700.0, 320.0);
    s.panel = Rect::from_min_size(Pos2::ZERO, s.size);
    let file = s.file.with_extension("csv");
    let csv = super::table_csv::write(s.state.table()).unwrap();
    let kept: Vec<_> = csv.lines().take(3).collect();
    std::fs::write(&file, kept.join("\n")).unwrap();
    s.click("more");
    s.click("Import");
    s.key(Key::Char('a'), Modifiers::CTRL);
    s.write(&file.display().to_string());
    s.tap(Key::Enter);
    let import = format!("Import {}", file.display()).replace(['/', '\\'], "|") + "/Import";
    s.wait();
    assert!(s.ctx.widget_point(&import).unwrap().y < 310.0);
    s.click(&import);
    assert_eq!(s.state.table().rows().len(), 2);
}

#[test]
fn ten_thousand_rows_are_no_work_to_draw() {
    let table = table_samples::beasts(10_000);
    let mut s = screen!("ui_many", &table);
    s.state.set_published();
    assert_eq!(s.state.unpublished(), Some(0));
    s.wait();
    let mut time = |what: &str, work: &mut dyn FnMut(&mut Screen)| {
        let start = std::time::Instant::now();
        work(&mut s);
        println!("{what}: {:.2} ms", start.elapsed().as_secs_f64() * 1000.0);
    };
    let frame = |s: &mut Screen| s.frame(Modifiers::empty(), vec![]);
    time("frame", &mut |s| frame(s));
    time("frame after an edit", &mut |s| {
        let set = s.state.set("beast_0005", &"legs".into(), 3_i64.to_value());
        set.unwrap();
        frame(s);
    });
    time("frame after a letter of a filter", &mut |s| {
        s.state.view.filter = "beast_99".into();
        frame(s);
    });
    time("save", &mut |s| s.state.save(&s.file.clone()).unwrap());
    assert_eq!(s.state.unpublished(), Some(1));
    assert_eq!(s.state.shown().len(), 100);
    assert!(s.has("rows/beast_9900/weight") && !s.has("rows/beast_0099/weight"));
}

/// By their keys: those that cross the body of the grid, and no other one.
#[test]
fn only_the_rows_in_view_are_laid_out() {
    const ROWS: usize = 10_000;
    const ROW: f32 = 32.0;
    /// What one line of the wheel scrolls.
    const LINE: f32 = 30.0;
    let mut s = screen!("ui_in_view", &table_samples::beasts(ROWS));
    // The rows that there are, with one cell of each.
    let laid_out = |s: &mut Screen| -> Vec<(String, Rect)> {
        s.wait();
        let tree = s.ctx.ui_tree().unwrap();
        let cells = tree.widgets.iter().filter_map(|it| {
            let (row, field) = it.path.strip_prefix("rows/")?.split_once('/')?;
            (field == "legs").then_some((row.to_string(), it.rect))
        });
        cells.collect()
    };
    let scroll = |s: &mut Screen, by: f32| {
        s.frame(
            Modifiers::empty(),
            vec![Event::PointerMoved(Pos2::new(300.0, 300.0))],
        );
        let lines = Event::Scroll(Vec2::new(0.0, -by / LINE));
        s.frame(Modifiers::empty(), vec![lines]);
    };
    // Its two ends say where the body is: the first row begins it, and the last one ends it.
    let first = laid_out(&mut s)[0].1;
    let margin = (ROW - first.height()) / 2.0;
    let top = first.min.y - margin;
    scroll(&mut s, 1e7);
    // Under the last row is the one that adds a row.
    let bottom = laid_out(&mut s).last().unwrap().1.max.y + margin + ROW;
    let height = bottom - top;
    assert!((300.0..SIZE.y).contains(&height), "{height}");
    let last_in_view = ROWS as f32 * ROW - height;
    let end = last_in_view + ROW;

    let check = |s: &mut Screen, offset: f32| {
        let found = laid_out(s);
        let is_seen = |at: &usize| {
            let top = *at as f32 * ROW - offset;
            top < height && top + ROW > 0.0
        };
        let all = s.rows();
        let expected = (0..ROWS).filter(is_seen);
        let expected: Vec<_> = expected
            .map(|at| (&all[at], at as f32 * ROW - offset + top))
            .collect();
        assert_eq!(found.len(), expected.len(), "at {offset}: {found:?}");
        for ((key, cell), (wanted, at)) in found.iter().zip(expected) {
            // Nothing of a cell is above the body.
            let y = (at + margin).max(top);
            let is_there = (cell.min.y - y).abs() < 0.1;
            assert!(
                key == wanted && is_there,
                "at {offset}: {key} {cell:?}, {y}"
            );
        }
        found.len()
    };
    let last = check(&mut s, end);
    scroll(&mut s, -1e7);
    check(&mut s, 0.0);
    // Half a row, and a place in the middle where both ends cut one.
    scroll(&mut s, ROW / 2.0);
    check(&mut s, ROW / 2.0);
    scroll(&mut s, 4_321.0 * ROW);
    let half = check(&mut s, 4_321.5 * ROW);
    // At the end the row that adds one has the place of one.
    assert!(half <= last + 2 && half < 40, "{half} and {last}");
    // By another order, those that are there now: it goes to the marked row, now the last.
    s.state.view.sort = Some((SortBy::Key, true));
    check(&mut s, last_in_view);
    scroll(&mut s, -1e7);
    check(&mut s, 0.0);
    assert_eq!(s.rows()[0], "beast_9999");
}

/// A CSV file cannot have it, so there is none, and none is read.
#[test]
fn a_table_with_an_unknown_field_says_why_it_has_no_csv() {
    let mut s = screen!("ui_no_csv", &three());
    let file = s.file.with_extension("csv");
    let good = super::table_csv::write(s.state.table()).unwrap();
    let text = std::fs::read_to_string(&s.file).unwrap();
    let text = text.replacen("legs: 8", "legs: 8, wings: 2", 1);
    assert!(text.contains("wings"));
    std::fs::write(&s.file, &text).unwrap();
    let types = [TableType::of::<Beast>()];
    s.state = TableEditorState::open(&s.file, s.state.table().ty().path, &types).unwrap();
    let why = "no CSV file can have a field that this version does not know";
    let _ = std::fs::remove_file(&file);
    for writes in [true, false] {
        s.click("more");
        s.click(if writes { "Export" } else { "Import" });
        s.key(Key::Char('a'), Modifiers::CTRL);
        s.write(&file.display().to_string());
        s.tap(Key::Enter);
        let said = match (&s.state.dialog, s.state.messages.last()) {
            (Some(TableDialog::Import { found, .. }), _) => found.as_ref().err().unwrap().join(" "),
            (_, Some(Err(said))) => said.clone(),
            other => panic!("{:?}", other.1),
        };
        assert!(
            said.contains(why) && said.contains("wings") && said.contains("crab"),
            "{said}"
        );
        assert!(writes != file.exists(), "it is not written");
        std::fs::write(&file, &good).unwrap();
    }
    assert!(!s.state.is_dirty());
    s.tap(Key::Escape);
    s.state.save(&s.file.clone()).unwrap();
    assert_eq!(
        std::fs::read_to_string(&s.file).unwrap(),
        s.state.table().write()
    );
    assert!(s.state.table().write().contains("wings: 2"));
}

/// Only what is saved and right goes to a server.
#[test]
fn a_table_is_published_when_it_is_saved() {
    let mut s = screen!("ui_publish", &three());
    s.wait();
    assert!(!s.has("Publish"), "no server has this table");
    s.state.publish = Some(Ok("http://127.0.0.1:3000".into()));
    s.click("Publish");
    assert!(std::mem::take(&mut s.state.wants_publish));

    s.state.publish = Some(Err("It is being published".into()));
    s.click("Publish");
    s.state.publish = Some(Ok("http://127.0.0.1:3000".into()));
    s.click("rows/wolf/legs");
    s.write("6");
    s.tap(Key::Enter);
    s.click("Publish");
    assert!(!s.state.wants_publish, "it is not saved");
    s.state.save(&s.file).unwrap();
    s.click("Publish");
    assert!(s.state.wants_publish);
}

/// Who types on a cell means another value: not with a letter that is the key for something.
#[test]
fn a_letter_that_saves_a_table_opens_no_cell() {
    let mut s = screen!("ui_save_letter", &three());
    s.wait();
    let save = Chord::plain(Key::Char('k'));
    s.keymap.set_chords(Action::SAVE, vec![save]);
    let mut press = |letter: char| {
        let key = Event::Key {
            key: Key::Char(letter),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::empty(),
        };
        let events = vec![key, Event::Text(letter.to_string())];
        s.frame(Modifiers::empty(), events);
        s.wait();
        (s.saves, s.state.open_cell().map(|cell| cell.text.clone()))
    };
    assert_eq!(press('k'), (1, None));
    assert_eq!(press('a'), (1, Some("a".into())));
    // In the field it is a letter again.
    assert_eq!(press('k'), (1, Some("ak".into())));
}
