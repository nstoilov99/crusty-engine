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
use super::table_csv::text_of;
use super::table_editor::TableEditorState;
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
        })
    }

    fn frame(&mut self, modifiers: Modifiers, events: Vec<Event>) -> bool {
        self.time += 1.0 / 60.0;
        let screen_rect = Rect::from_min_size(Pos2::ZERO, SIZE);
        self.ctx.begin_frame(RawInput {
            screen_rect,
            pixels_per_point: 1.0,
            time: self.time,
            predicted_dt: 1.0 / 60.0,
            modifiers,
            events,
        });
        let mut wants_save = false;
        let ctx = TableEditorPanelCtx {
            state: &mut self.state,
            icons: &Default::default(),
            assets: &mut self.assets,
            focused: true,
            handle_shortcuts: true,
        };
        self.ctx.run_root(&mut self.text, screen_rect, |ui| {
            wants_save = table_editor_panel(ui, screen_rect, ctx);
        });
        self.ctx.end_frame();
        wants_save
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
    s.click("rows/crab/key");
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
fn rows_come_and_go_with_the_buttons() {
    let mut s = screen!("ui_rows", &three());
    s.click("Copy");
    assert!(s.has("Copy wolf"));
    s.click("Copy wolf/Add");
    assert_eq!(s.state.selected(), Some("wolf_2"));
    assert_eq!(s.value("wolf_2", "legs"), "4");
    s.click("Delete");
    assert!(s.state.row("wolf_2").is_none());
    assert_eq!(s.state.selected(), Some("eel"));
}

#[test]
fn a_data_asset_has_no_grid_until_it_needs_one() {
    let one = |rows: &str| {
        let text = format!("(table: \"Climate\", version: 1, rows: {{{rows}}})");
        let types = [TableType::of::<Climate>()];
        Table::parse(&text, &types).unwrap().0
    };
    let mut s = screen!(
        "ui_asset",
        &one("\"climate\": (heat: 3.0, is_wet: false, clouds: 0.0)")
    );
    s.wait();
    assert!(!s.has("rows/climate/heat") && !s.has("Add"));
    s.click("details/Heat");
    s.write("5");
    s.tap(Key::Enter);
    assert_eq!(s.value("climate", "heat"), "5.0");
    s.click("Export");
    assert!(s.has("Export CSV"));

    // Two rows cannot both be the one: the grid is there to take one away.
    let two = one("\"climate\": (heat: 3.0, is_wet: false, clouds: 0.0), \"other\": (heat: 4.0, is_wet: false, clouds: 0.0)");
    let mut s = screen!("ui_asset_two", &two);
    s.wait();
    assert!(s.has("rows/other/heat") && s.has("mistakes"));
}

#[test]
fn ten_thousand_rows_are_no_work_to_draw() {
    let table = table_samples::beasts(10_000);
    let mut s = screen!("ui_many", &table);
    s.wait();
    let mut time = |what: &str, work: &mut dyn FnMut(&mut Screen)| {
        let start = std::time::Instant::now();
        work(&mut s);
        println!("{what}: {:.2} ms", start.elapsed().as_secs_f64() * 1000.0);
    };
    let frame = |s: &mut Screen| _ = s.frame(Modifiers::empty(), vec![]);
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
    assert_eq!(s.state.shown().len(), 100);
    assert!(s.has("rows/beast_9900/weight") && !s.has("rows/beast_0099/weight"));
}
