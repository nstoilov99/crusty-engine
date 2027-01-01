//! Tests of `table_editor` and `table_csv`.

use std::path::PathBuf;

use game_shared::table::{types, Table, TableType};
use schema::{Data, Name, Schema, Value};

use super::table_csv::{read, text_of, value_of, write};
use super::table_editor::{SortBy, TableEditorState, Typed};
use super::table_samples::{Beast, Climate, Mood};

const ABILITIES: &str = include_str!("../../../../content/data/abilities.table");

pub fn beasts(rows: &[(&str, Beast)]) -> Table {
    let rows = rows
        .iter()
        .map(|(key, row)| (key.to_string(), row.to_value()));
    Table::of_rows(TableType::of::<Beast>(), rows.collect()).unwrap()
}

/// A table that can do without any of its rows.
fn pack() -> Table {
    let beast = |weight| Beast {
        weight,
        ..Default::default()
    };
    beasts(&[
        ("wolf", beast(40.0)),
        ("boar", beast(90.0)),
        ("hare", beast(4.0)),
        ("eel", beast(3.0)),
    ])
}

fn abilities() -> Table {
    Table::parse(ABILITIES, types()).unwrap().0
}

// ── CSV ──────────────────────────────────────────────────────────────────

/// What comes back into a table without rows.
fn back(table: &Table) -> Table {
    let text = write(table).unwrap();
    let empty = Table::of_rows(table.ty().clone(), Vec::new()).unwrap();
    let import = read(&text, &empty).unwrap_or_else(|wrong| panic!("{wrong:?} in {text}"));
    assert_eq!((import.new, import.changed), (table.rows().len(), 0));
    Table::of_rows(table.ty().clone(), import.rows).unwrap()
}

#[test]
fn a_table_is_the_same_bytes_after_csv() {
    assert_eq!(back(&abilities()).write(), ABILITIES);

    let texts = [
        "",
        " ",
        "a, b; c\td",
        "\"",
        "\"\"",
        "\"quoted\"",
        "one\ntwo\r\nthree\r",
        "\u{feff}",
        "true",
        "-0.0",
        "None",
        "=1+1",
        "Вълк \u{1f43a}",
        "\\n",
    ];
    let mut rows = Vec::new();
    for (at, text) in texts.iter().enumerate() {
        let row = Beast {
            name: text.to_string(),
            title: Some(text.to_string()),
            ..Default::default()
        };
        rows.push((format!("text_{at}"), row));
    }
    // Any number that a file can have. The same ones each time.
    let mut bits = 0x9e37_79b9u32;
    let mut next = || {
        bits = bits.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        bits
    };
    let special = [
        -0.0,
        f32::MIN_POSITIVE,
        f32::MAX,
        f32::MIN,
        1e-45,
        0.1,
        16_777_217.0,
    ];
    let random = std::iter::repeat_with(|| f32::from_bits(next())).filter(|it| it.is_finite());
    let numbers: Vec<f32> = special.into_iter().chain(random.take(5000)).collect();
    for (at, number) in numbers.into_iter().enumerate() {
        let row = Beast {
            weight: number,
            turn: -number,
            loot: (at % 3 > 0).then_some(number),
            legs: [i64::MIN, i64::MAX, at as i64][at % 3],
            can_swim: at % 2 == 0,
            mood: if at % 5 == 0 { Mood::Angry } else { Mood::Calm },
            other: (at % 7 == 0).then_some(Mood::Angry),
            ..Default::default()
        };
        rows.push((format!("number_{at}"), row));
    }
    let rows: Vec<_> = rows
        .iter()
        .map(|(key, row)| (&**key, row.clone()))
        .collect();
    let table = beasts(&rows);
    assert_eq!(back(&table).write(), table.write());
}

#[test]
fn a_spreadsheet_can_write_it_in_its_own_way() {
    let table = beasts(&[("wolf", Beast::default()), ("eel", Beast::default())]);
    let text = write(&table).unwrap();
    assert!(
        text.starts_with("\u{feff}row key,name,mood,can_swim,"),
        "{text}"
    );
    let same = |text: &str| read(text, &table).unwrap_or_else(|wrong| panic!("{wrong:?}"));
    // Other marks between the cells and at the ends of lines, words in capitals, empty lines
    // at the end, and each cell in quotes.
    let other = text
        .trim_start_matches('\u{feff}')
        .replace("false", "FALSE");
    let semicolons = other.replace(',', ";").replace('\n', "\r\n") + ";;;;;;;;;\r\n\r\n";
    let quoted: Vec<_> = other
        .lines()
        .map(|line| format!("\"{}\"", line.replace(',', "\",\"")))
        .collect();
    for text in [semicolons, other.replace(',', "\t"), quoted.join("\n")] {
        let import = same(&text);
        assert_eq!(import.rows, table.rows(), "{text}");
        assert_eq!((import.new, import.changed, import.gone.len()), (0, 0, 0));
    }
    let comma = same("row key;name;mood;can_swim;legs;weight;turn;title;loot;other\neel;a,b;Calm;true;0;0,5;-1;;2,25;\n");
    let eel = &comma.rows[0].1;
    assert_eq!(eel.field("weight"), Some(&Value::F32(0.5)));
    assert_eq!(eel.field("loot"), Some(&Value::F32(2.25)));
    assert_eq!(eel.field("name"), Some(&Value::Text("a,b".into())));
    // The columns can stand in another order.
    let swapped = "loot,row key,name,mood,can_swim,legs,weight,turn,title,other\n2.5,wolf,Wolf,Angry,true,4,1,2,,\n";
    let import = same(swapped);
    assert_eq!(import.rows[0].1.field("loot"), Some(&Value::F32(2.5)));
    assert_eq!((import.changed, import.gone), (1, vec!["eel".to_string()]));
}

#[test]
fn an_empty_cell_is_no_text() {
    let field = |key: &str| {
        let fields = Beast::describe().fields();
        fields
            .iter()
            .find(|field| field.key == key)
            .unwrap()
            .kind
            .clone()
    };
    let title = field("title");
    assert_eq!(value_of(&title, ""), Ok(Value::None));
    assert_eq!(value_of(&title, "\"\""), Ok(Value::Text(String::new())));
    assert_eq!(
        text_of(&title, &Value::Text(String::new())).unwrap(),
        "\"\""
    );
    assert_eq!(value_of(&field("name"), ""), Ok(Value::Text(String::new())));
    assert_eq!(value_of(&field("other"), ""), Ok(Value::None));
    assert!(value_of(&field("mood"), "").is_err());
}

/// Each says where it is, and gives no rows.
#[test]
fn no_mistake_in_a_csv_file_gets_through() {
    let table = abilities();
    let good = write(&table).unwrap();
    let good = good.trim_start_matches('\u{feff}');
    let nova = good.lines().find(|line| line.starts_with("nova")).unwrap();
    let with = |from: &str, to: &str| {
        assert_eq!(good.matches(from).count(), 1, "{from}");
        good.replacen(from, to, 1)
    };
    let nova_with = |from: &str, to: &str| with(nova, &nova.replacen(from, to, 1));
    let cases = [
        (String::new(), "it is empty"),
        (
            with("mana_cost", "mana"),
            "line 1, column 7: the table has no field 'mana'",
        ),
        (
            with("mana_cost", "mana"),
            "the column 'mana_cost' is missing",
        ),
        (
            with("mana_cost", "range_m"),
            "the column 'range_m' is there twice",
        ),
        (with("row key", "key"), "the column 'row key' is missing"),
        (nova_with("nova", "heal"), "heal: the key is there twice"),
        (nova_with("nova", ""), "a key has only a to z"),
        (nova_with("nova", "Nova"), "a key has only a to z"),
        (nova_with("nova", "nova2"), "the game has no such ability"),
        (
            nova_with(",40.0", ""),
            "line 4, column 1: it has 9 cells, and the first line has 10",
        ),
        (nova_with(",40.0", ",40.0,"), "it has 11 cells"),
        (
            nova_with("40.0", ""),
            "nova, mana_cost: it is empty, and has to be a number",
        ),
        (
            nova_with("40.0", "lots"),
            "line 4, column 7: nova, mana_cost: it is 'lots'",
        ),
        (
            nova_with("40.0", "\"40,5\""),
            "it needs a point and not a comma",
        ),
        (nova_with("40.0", "-1"), "it has to be at least 0"),
        (nova_with("40.0", "1e99"), "it has to be a finite number"),
        (nova_with("40.0", "NaN"), "it has to be a finite number"),
        (
            nova_with("NovaAoe", "Nove"),
            "it is 'Nove', and has to be one of",
        ),
        (
            nova_with("Nova,", "\"Nova,"),
            "line 4, column 1: a quote is not closed",
        ),
        (
            nova_with("Nova,", "No\"va,"),
            "a quote inside a cell has to be there twice",
        ),
        (
            nova_with("Nova,", "\"No\"va,"),
            "something follows a cell in quotes",
        ),
    ];
    for (text, wrong) in cases {
        assert_ne!(text, good);
        let mistakes = read(&text, &table).err().expect(wrong);
        let mistakes: Vec<_> = mistakes.iter().map(ToString::to_string).collect();
        assert!(
            mistakes.iter().any(|it| it.contains(wrong)),
            "{wrong}: {mistakes:?}"
        );
    }
    // All of them at once.
    let two = good.replacen("40.0", "lots", 1).replacen("30.0", "more", 1);
    assert_eq!(read(&two, &table).err().unwrap().len(), 2);
}

#[test]
fn a_table_with_an_unknown_field_has_no_csv() {
    let text = ABILITIES.replacen(
        "name: \"Nova\",",
        "name: \"Nova\",\n            glow: 2,",
        1,
    );
    let (table, _) = Table::parse(&text, types()).unwrap();
    let good = write(&abilities()).unwrap();
    for mistakes in [write(&table).err(), read(&good, &table).err()] {
        let mistakes = mistakes.expect("refused");
        assert_eq!(mistakes[0].row.as_deref(), Some("nova"));
        assert_eq!(mistakes[0].field.as_deref(), Some("glow"));
    }
}

#[test]
fn a_shorter_file_names_the_rows_that_go() {
    let table = pack();
    let text = write(&table).unwrap();
    let is_kept = |line: &&str| !line.starts_with("wolf") && !line.starts_with("hare");
    let short: Vec<_> = text.lines().filter(is_kept).collect();
    let import = read(&short.join("\n"), &table).unwrap();
    assert_eq!(import.gone, ["wolf", "hare"]);
    assert_eq!((import.new, import.changed), (0, 0));
}

// ── the state ────────────────────────────────────────────────────────────

struct Open {
    file: PathBuf,
    state: TableEditorState,
}

impl Drop for Open {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

fn open(test: &str, text: &str) -> Open {
    let name = format!("table_editor_{test}_{}.table", std::process::id());
    let file = std::env::temp_dir().join(name);
    std::fs::write(&file, text).unwrap();
    let all = [types(), &[TableType::of::<Beast>()]].concat();
    let state = TableEditorState::open(&file, "data/abilities.table", &all).unwrap();
    Open { file, state }
}

fn name(key: &str) -> Name {
    key.to_string().into()
}

impl Open {
    fn number(&self, row: &str, field: &str) -> f32 {
        match self.state.row(row).unwrap().field(field) {
            Some(Value::F32(number)) => *number,
            other => panic!("{other:?}"),
        }
    }

    fn set(&mut self, row: &str, field: &str, number: f32) {
        let value = Value::F32(number);
        self.state.set(row, &name(field), value).unwrap();
    }

    fn type_in(&mut self, row: &str, field: &str, text: &str) {
        self.state.marked = Some((row.into(), name(field)));
        self.state.open_marked();
        self.state.open_cell().unwrap().text = text.into();
    }

    fn shown(&mut self) -> Vec<String> {
        let shown = self.state.shown();
        let rows = self.state.table().rows();
        shown.iter().map(|&at| rows[at].0.clone()).collect()
    }

    fn keys(&self) -> Vec<&str> {
        let rows = self.state.table().rows().iter();
        rows.map(|(key, _)| &**key).collect()
    }

    fn sort(&mut self, field: &str, is_down: bool) {
        self.state.view.sort = Some((SortBy::Field(name(field)), is_down));
    }
}

#[test]
fn an_open_cell_belongs_to_its_row() {
    let mut open = open("open_cell", ABILITIES);
    open.type_in("nova", "cooldown_secs", "3");
    // Another order, then a filter that hides the row, then one more row above it.
    open.sort("cooldown_secs", true);
    assert_eq!(open.shown(), ["nova", "heal", "strike", "firebolt"]);
    open.state.view.filter = "strike".into();
    assert_eq!(open.shown(), ["strike"]);
    assert!(open.state.is_editing() && !open.state.is_dirty());
    assert!(open.state.close_cell());
    assert_eq!(open.number("nova", "cooldown_secs"), 3.0);
    assert_eq!(open.number("strike", "cooldown_secs"), 0.0);
    // The file has its own order.
    open.state.view = Default::default();
    assert_eq!(open.keys(), ["strike", "firebolt", "nova", "heal"]);
    assert_eq!(open.shown(), open.keys());
    assert_eq!(
        open.state.undo().as_deref(),
        Some("Set cooldown_secs of nova")
    );
    assert_eq!(open.state.table().write(), ABILITIES);
    assert!(!open.state.is_dirty());
}

#[test]
fn a_typed_key_or_number_is_unsaved_and_a_save_takes_it() {
    let mut open = open("pending", ABILITIES);
    let typed = |field: Option<&str>, text: &str| Typed {
        row: "nova".into(),
        field: field.map(name),
        text: text.into(),
        in_grid: field.is_none(),
    };
    // What is as the row has it is no edit: a click into a field changes nothing.
    open.state.types(&typed(None, "nova"));
    open.state.types(&typed(Some("cooldown_secs"), "8"));
    assert!(!open.state.is_editing());
    // From the first letter on it is one, before the field is left. A save takes it.
    open.state.types(&typed(Some("cooldown_secs"), "2.5"));
    assert!(open.state.is_editing() && !open.state.is_dirty());
    let file = open.file.clone();
    open.state.save(&file).unwrap();
    assert_eq!(open.number("nova", "cooldown_secs"), 2.5);
    assert!(!open.state.is_editing() && !open.state.is_dirty());
    // A key that another row has stops the save, and says so.
    open.state.types(&typed(None, "heal"));
    assert!(open.state.is_editing());
    let wrong = open.state.save(&file).unwrap_err();
    assert!(wrong.starts_with("nova, key: there is a row"), "{wrong}");
    // One that is free is the key of the row before the table is looked at: what the
    // game says about it is about the new key.
    open.state.types(&typed(None, "novax"));
    let wrong = open.state.save(&file).unwrap_err();
    assert!(open.state.row("nova").is_none() && open.state.row("novax").is_some());
    assert!(wrong.starts_with("novax: "), "{wrong}");
}

#[test]
fn a_copy_for_a_crash_has_what_is_typed_and_leaves_it_typed() {
    let mut open = open("copy", ABILITIES);
    let mut copy_of = |field: Option<&str>, text: &str| {
        open.state.pending = None;
        open.state.types(&Typed {
            row: "nova".into(),
            field: field.map(name),
            text: text.into(),
            in_grid: false,
        });
        let copy = open.state.text();
        assert!(open.state.is_editing() && !open.state.is_dirty());
        assert_eq!(open.state.table().write(), ABILITIES);
        copy
    };
    assert!(copy_of(Some("cooldown_secs"), "2.5").contains("cooldown_secs: 2.5"));
    let renamed = copy_of(None, "novax");
    assert!(renamed.contains("\"novax\"") && !renamed.contains("\"nova\""));
    // No number, and the key of another row.
    assert_eq!(copy_of(Some("cooldown_secs"), "soon"), ABILITIES);
    assert_eq!(copy_of(None, "heal"), ABILITIES);
}

#[test]
fn a_text_that_is_no_value_stays_in_its_cell() {
    let mut open = open("wrong", ABILITIES);
    open.type_in("nova", "cooldown_secs", "soon");
    assert!(!open.state.close_cell());
    assert!(open.state.open_cell().unwrap().wrong.is_some());
    // It is not lost by a save, which so does not take place.
    let file = open.file.clone();
    let wrong = open.state.save(&file).unwrap_err();
    assert!(
        wrong.starts_with("nova, cooldown_secs: it is 'soon'"),
        "{wrong}"
    );
    assert_eq!(open.state.reveal.as_deref(), Some("nova"));
    assert!(open.state.is_editing());
    open.state.drop_cell();
    assert!(!open.state.is_editing() && !open.state.is_dirty());
    // Opened and closed again, a cell changes nothing.
    open.type_in("nova", "cooldown_secs", "8.0");
    assert!(open.state.close_cell() && !open.state.is_dirty());
}

#[test]
fn a_drag_is_one_step() {
    let mut open = open("drag", ABILITIES);
    for step in 1..5 {
        open.set("nova", "amount", step as f32);
        open.state.hold(true, false);
    }
    // Then another field, and the same one again.
    open.set("nova", "range_m", 5.0);
    open.state.hold(true, true);
    // The pointer goes down on another field, and then on this one again.
    open.state.hold(true, true);
    open.set("nova", "range_m", 6.0);
    assert_eq!(open.state.stack().undo_len(), 3);
    open.state.undo();
    assert_eq!(open.number("nova", "range_m"), 5.0);
    open.state.undo();
    open.state.undo();
    assert_eq!(open.state.table().write(), ABILITIES);

    // A save in the middle is where the next step begins: undo leads back to what it has.
    let file = open.file.clone();
    open.set("nova", "amount", 1.0);
    open.state.save(&file).unwrap();
    open.set("nova", "amount", 2.0);
    assert!(open.state.is_dirty());
    open.state.undo();
    assert!(!open.state.is_dirty());
    assert_eq!(open.number("nova", "amount"), 1.0);
}

#[test]
fn a_reset_ends_the_edit_of_a_cell_that_is_still_held() {
    let mut open = open("held", ABILITIES);
    let amount = |number| Value::F32(number);
    open.state
        .set("nova", &name("amount"), amount(16.0))
        .unwrap();
    open.state.reset_row("nova");
    open.state
        .set("nova", &name("amount"), amount(17.0))
        .unwrap();
    assert_eq!(open.state.stack().undo_len(), 3);
    open.state.undo();
    open.state.undo();
    assert_eq!(open.number("nova", "amount"), 16.0);
}

#[test]
fn rows_come_and_go_with_undo() {
    let mut open = open("rows", ABILITIES);
    open.state.marked = Some(("firebolt".into(), name("amount")));
    open.state.add_row("frost", None).unwrap();
    open.state.add_row("nova_copy", Some("nova")).unwrap();
    let all = ["strike", "firebolt", "frost", "nova", "nova_copy", "heal"];
    assert_eq!(open.keys(), all);
    assert_eq!(open.state.selected(), Some("nova_copy"));
    assert_eq!(open.number("nova_copy", "cooldown_secs"), 8.0);
    assert!(open.state.add_row("nova", None).is_err());
    assert!(open.state.add_row("Big Nova", None).is_err());
    let after = open.state.table().write();

    open.state.remove_row("nova_copy");
    assert_eq!(open.state.selected(), Some("heal"));
    open.state.remove_row("heal");
    assert_eq!(open.state.selected(), Some("nova"));
    open.state.undo();
    open.state.undo();
    assert_eq!(open.state.table().write(), after);
    open.state.undo();
    open.state.undo();
    assert_eq!(open.state.table().write(), ABILITIES);
    open.state.redo();
    open.state.redo();
    assert_eq!(open.state.table().write(), after);
}

#[test]
fn a_broken_row_can_be_put_right_and_comes_back() {
    let text = ABILITIES
        .replacen("\"heal\": (", "\"Heal\": (", 1)
        .replacen(
            "name: \"Nova\",",
            "name: \"Nova\",\n            glow: 2,",
            1,
        )
        .replacen("mana_cost: 40.0", "mana_cost: \"lots\"", 1);
    let mut open = open("broken", &text);
    let before = open.state.table().write();
    assert_eq!(open.state.mistakes().len(), 2);
    open.set("strike", "amount", 7.0);
    // With the details put away the grid has all the room. The way to a mistake brings
    // them back: they say what is wrong.
    open.state.details_hidden = true;
    assert!(open.state.save(&open.file).is_err());
    assert!(!open.state.details_hidden);
    assert_eq!(std::fs::read_to_string(&open.file).unwrap(), text);
    open.state.undo();
    open.state.details_hidden = true;
    open.state.show_only_mistakes(true);
    assert!(!open.state.details_hidden);
    assert_eq!(open.shown(), ["nova", "Heal"]);
    open.type_in("nova", "mana_cost", "40");
    assert!(open.state.close_cell());
    assert_eq!(open.shown(), ["Heal"]);
    open.state.remove_unknown("nova", "glow");
    // Only what nobody knows.
    open.state.remove_unknown("nova", "amount");
    assert_eq!(open.state.table().unknown_fields().count(), 0);
    // Its key is none, and still it comes back.
    open.state.remove_row("Heal");
    open.state.reset_row("strike");
    assert_eq!(open.state.stack().undo_len(), 4);
    while open.state.undo().is_some() {}
    assert_eq!(open.state.table().write(), before);
}

#[test]
fn what_has_no_value_is_last_in_both_directions() {
    let loot = |loot| Beast {
        loot,
        ..Default::default()
    };
    let rows = [
        ("none", loot(None)),
        ("ten", loot(Some(10.0))),
        ("minus", loot(Some(-2.0))),
        ("two", loot(Some(2.0))),
    ];
    let mut open = open("sort", &beasts(&rows).write());
    open.sort("loot", false);
    assert_eq!(open.shown(), ["minus", "two", "ten", "none"]);
    open.sort("loot", true);
    assert_eq!(open.shown(), ["ten", "two", "minus", "none"]);
    open.state.view.sort = Some((SortBy::Key, false));
    assert_eq!(open.shown(), ["minus", "none", "ten", "two"]);
    // Rows that are the same in it keep the order of the file.
    open.sort("name", true);
    assert_eq!(open.shown(), open.keys());
}

#[test]
fn a_filter_looks_for_each_word_in_the_row() {
    let mut open = open("filter", ABILITIES);
    open.state.view.filter = "PROJECTILE fire".into();
    assert_eq!(open.shown(), ["firebolt"]);
    open.state.view.filter = "fire heal".into();
    assert_eq!(open.shown(), [""; 0]);
    // A new row is to be seen.
    open.state.add_row("frost", None).unwrap();
    assert_eq!(open.shown().len(), 5);
}

#[test]
fn the_file_is_never_read_over_unsaved_work() {
    let mut open = open("disk", ABILITIES);
    let file = open.file.clone();
    let write = |text: &str| std::fs::write(&file, text).unwrap();
    let other = ABILITIES.replacen("cooldown_secs: 8.0", "cooldown_secs: 5.0", 1);

    // Nothing is lost: it is taken, and undo leads back.
    write(&other);
    assert_eq!(open.state.look_at(&file), Ok(true));
    assert!(!open.state.is_dirty() && open.state.disk().is_none());
    assert_eq!(open.number("nova", "cooldown_secs"), 5.0);
    assert_eq!(open.state.look_at(&file), Ok(false));
    open.state.undo();
    assert!(open.state.is_dirty());
    assert_eq!(open.number("nova", "cooldown_secs"), 8.0);
    open.state.save(&file).unwrap();

    // Not under a cell in which somebody types, and not under a drag.
    open.type_in("nova", "amount", "7");
    write(&other);
    assert_eq!(open.state.look_at(&file), Ok(false));
    assert!(open.state.disk().unwrap().error().is_none());
    assert_eq!(open.number("nova", "cooldown_secs"), 8.0);
    // Nor does a save write over it.
    assert!(open
        .state
        .save(&file)
        .unwrap_err()
        .contains("changed on disk"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), other);

    // The user takes it, and gets the own rows back with undo.
    open.state.take_disk().unwrap();
    assert!(!open.state.is_dirty());
    assert_eq!(open.number("nova", "cooldown_secs"), 5.0);
    open.state.undo();
    assert_eq!(open.number("nova", "cooldown_secs"), 8.0);
    assert_eq!(open.number("nova", "amount"), 7.0);
    open.state.redo();

    // The user keeps the own rows. They are unsaved, also back at what was saved before.
    open.set("nova", "amount", 9.0);
    write(ABILITIES);
    assert_eq!(open.state.look_at(&file), Ok(false));
    open.state.keep_mine();
    open.state.undo();
    assert!(open.state.is_dirty());
    open.state.redo();
    open.state.save(&file).unwrap();
    assert!(!open.state.is_dirty());
    assert_eq!(open.number("nova", "amount"), 9.0);
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        open.state.table().write()
    );

    // One that nobody can read is only told about, until it is right again.
    let good = open.state.table().write();
    write(&good[..good.len() / 2]);
    assert_eq!(open.state.look_at(&file), Ok(false));
    assert!(open.state.disk().unwrap().error().is_some());
    assert!(open.state.take_disk().is_err());
    write(&good);
    assert_eq!(open.state.look_at(&file), Ok(false));
    assert!(open.state.disk().is_none() && !open.state.is_dirty());

    // One that is gone is written again.
    std::fs::remove_file(&file).unwrap();
    assert_eq!(open.state.look_at(&file), Ok(false));
    assert!(open.state.is_dirty());
    open.state.save(&file).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), good);
}

#[test]
fn a_csv_file_is_one_step_and_only_for_the_rows_that_were_shown() {
    let before = pack().write();
    let mut open = open("import", &before);
    let text = write(open.state.table()).unwrap();
    let short: Vec<_> = text.lines().filter(|it| !it.starts_with("hare")).collect();
    let short = short.join("\n").replace("90.0", "91.0");
    let preview = open.state.read_csv(&short).ok().unwrap();
    assert_eq!(
        (preview.import.changed, &*preview.import.gone[0]),
        (1, "hare")
    );
    assert_eq!(open.state.table().write(), before);
    open.state.import(preview).unwrap();
    assert_eq!(open.keys(), ["wolf", "boar", "eel"]);
    assert_eq!(open.number("boar", "weight"), 91.0);
    open.state.undo();
    assert_eq!(open.state.table().write(), before);

    let preview = open.state.read_csv(&short).ok().unwrap();
    open.set("hare", "weight", 1.0);
    let wrong = open.state.import(preview).unwrap_err();
    assert!(wrong.contains("the table changed"), "{wrong}");
    assert_eq!(open.keys().len(), 4);
}

#[test]
fn the_mark_moves_over_what_is_shown() {
    let mut open = open("mark", ABILITIES);
    assert_eq!(open.state.marked, Some(("strike".into(), name("name"))));
    open.sort("cooldown_secs", true);
    open.state.go_to("nova");
    open.state.move_mark(1, 2);
    assert_eq!(open.state.marked, Some(("heal".into(), name("slot"))));
    open.state.move_mark(-9, -9);
    assert_eq!(open.state.marked, Some(("nova".into(), name("name"))));
    open.state.move_mark(99, 99);
    assert_eq!(open.state.selected(), Some("firebolt"));
    // Its row is hidden: it begins at the first that there is.
    open.state.view.filter = "strike".into();
    open.state.move_mark(1, 0);
    assert_eq!(open.state.selected(), Some("strike"));
    open.state.view.filter = "nothing".into();
    open.state.move_mark(1, 0);
    assert_eq!(open.state.selected(), Some("strike"));
}

/// Two fields such as `range` and `range_m` would be one column for the eye and for a script.
#[test]
fn no_two_fields_of_a_table_have_one_label() {
    use super::rows::field_label;
    let samples = [TableType::of::<Beast>(), TableType::of::<Climate>()];
    for ty in game_shared::table::types().iter().chain(&samples) {
        let mut labels: Vec<_> = ty.row.fields().iter().map(field_label).collect();
        labels.sort();
        let count = labels.len();
        labels.dedup();
        assert_eq!(labels.len(), count, "{}: {labels:?}", ty.path);
    }
}

#[test]
fn rename_preserves_row_order_and_undo() {
    let mut tab = open("rename", ABILITIES);
    let before = tab.state.table().write();
    assert!(tab.state.rename_row("strike", "heal").is_err());
    assert!(tab.state.rename_row("strike", "Not a key").is_err());
    tab.state.rename_row("strike", "quick_hit").unwrap();
    assert_eq!(tab.keys()[0], "quick_hit");
    assert_eq!(tab.state.selected(), Some("quick_hit"));
    tab.state.undo();
    assert_eq!(tab.state.table().write(), before);
    tab.state.redo();
    assert_eq!(tab.keys()[0], "quick_hit");
}

#[test]
fn the_key_has_a_column_until_the_user_takes_it_out() {
    let mut tab = open("key_column", ABILITIES);
    assert!(tab.state.shows_key());
    tab.state.show_key(false);
    assert!(!tab.state.shows_key());
    tab.state.show_key(true);
    assert!(tab.state.shows_key());
}

#[test]
fn a_column_follows_its_widest_value_and_skips_the_scrubs_of_others() {
    let mut tab = open("name_width", ABILITIES);
    let name = |_: &str, row: &Value| match row.field("name") {
        Some(Value::Text(name)) => name.len() as f32 * 8.0,
        _ => 0.0,
    };
    let width = tab.state.widest(12.0, "name", name);
    // "Firebolt": the keys have a column of their own, "firebolt" there.
    assert_eq!(width, 8.0 * 8.0);
    assert_eq!(tab.state.widest(12.0, "", |key, _| key.len() as f32), 8.0);
    tab.set("strike", "amount", 7.0);
    let unexpected = |_: &str, _: &Value| panic!("unexpected measurement");
    assert_eq!(tab.state.widest(12.0, "name", unexpected), width);
    assert_eq!(tab.state.widest(12.0, "", unexpected), 8.0);
    tab.type_in("nova", "name", &"Long".repeat(12));
    assert!(tab.state.close_cell());
    assert_eq!(tab.state.widest(12.0, "name", name), 320.0);
    tab.state.undo();
    assert_eq!(tab.state.widest(12.0, "name", name), width);
    // Other letters are measured anew.
    assert_eq!(
        tab.state.widest(14.0, "", |key, _| key.len() as f32 * 2.0),
        16.0
    );
}

#[test]
fn the_server_has_what_was_published_until_a_row_changes() {
    let mut tab = open("published", ABILITIES);
    // Nobody asks the server: before the first time it is not known.
    assert_eq!(tab.state.unpublished(), None);
    tab.state.set_published();
    assert_eq!(tab.state.unpublished(), Some(0));
    tab.set("strike", "amount", 7.0);
    tab.set("nova", "amount", 9.0);
    assert_eq!(tab.state.unpublished(), Some(2));
    tab.state.remove_row("heal");
    assert_eq!(tab.state.unpublished(), Some(3));
    tab.state.undo();
    tab.state.undo();
    tab.state.undo();
    assert_eq!(tab.state.unpublished(), Some(0));
}

#[test]
fn a_column_is_whole_until_one_of_its_numbers_is_not() {
    let mut tab = open("whole", ABILITIES);
    let whole = |tab: &mut Open| {
        let fields = tab.state.whole_fields();
        fields
            .iter()
            .map(|field| field.to_string())
            .collect::<Vec<_>>()
    };
    // Seconds and metres have their own digits, and a slot is no fraction anyway.
    assert_eq!(whole(&mut tab), ["mana_cost", "amount"]);
    tab.set("heal", "mana_cost", 35.5);
    assert_eq!(whole(&mut tab), ["amount"]);
    tab.state.undo();
    assert_eq!(whole(&mut tab), ["mana_cost", "amount"]);
}

#[test]
fn tab_skips_unused_ability_fields_in_both_directions() {
    let mut tab = open("ability_nav", ABILITIES);
    let state = &mut tab.state;
    let all = state.columns();
    // The order of the details: what a row is, its timing and cost, its effect.
    let first = ["name", "kind", "slot", "cast_secs", "cooldown_secs"];
    assert!(all.len() > first.len());
    assert!(all.iter().zip(first).all(|(a, b)| a.key == b));
    state.marked = Some(("strike".into(), name("slot")));
    state.step_mark(1);
    assert_eq!(state.marked, Some(("strike".into(), name("cooldown_secs"))));
    state.marked = Some(("strike".into(), name("amount")));
    state.step_mark(1);
    assert_eq!(state.marked, Some(("firebolt".into(), name("name"))));
    state.step_mark(-1);
    assert_eq!(state.marked, Some(("strike".into(), name("amount"))));
    state.marked = Some(("heal".into(), name("amount")));
    state.step_mark(-1);
    assert_eq!(state.marked, Some(("heal".into(), name("mana_cost"))));
}

#[test]
fn the_grid_has_the_chosen_columns() {
    let mut tab = open("ability_columns", ABILITIES);
    let state = &mut tab.state;
    let all = state.all_columns().len();
    state.hide_column(&name("slot"), true);
    assert_eq!(state.columns().len(), all - 1);
    assert!(state.is_hidden(&name("slot")));
    // The first column names the row, and stays.
    state.hide_column(&name("name"), true);
    assert_eq!(state.columns()[0].key, "name");

    // The mark and the sort are for columns that are there.
    state.marked = Some(("heal".into(), name("mana_cost")));
    state.view.sort = Some((SortBy::Field(name("mana_cost")), true));
    state.hide_column(&name("mana_cost"), true);
    assert_eq!(state.marked, Some(("heal".into(), name("name"))));
    assert_eq!(state.view.sort, None);

    state.hide_column(&name("mana_cost"), false);
    state.hide_column(&name("slot"), false);
    assert_eq!(state.columns().len(), all);
}

#[test]
fn reverting_one_row_leaves_another_edited_and_can_be_undone() {
    let mut tab = open("revert_one", ABILITIES);
    tab.set("strike", "amount", 5.0);
    tab.set("heal", "amount", 1.0);
    tab.state.revert_row("strike");
    assert_eq!(tab.number("strike", "amount"), 15.0);
    assert_eq!(tab.number("heal", "amount"), 1.0);
    tab.state.undo();
    assert_eq!(tab.number("strike", "amount"), 5.0);
}
