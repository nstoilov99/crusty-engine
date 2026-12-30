//! Tables as files: what is refused, what a save keeps, and that the hash is the same
//! wherever it is made.

use std::collections::BTreeMap;

use game_shared::combat::{ability_of_key, Abilities, Ability, ABILITIES};
use game_shared::table::{types, CheckedTable, Mistake, Table, TableRow, TableType};
use schema::{Data, Node, Schema, Value};

const ABILITY_FILE: &str = include_str!("../../content/data/abilities.table");

#[derive(Debug, Clone, Copy, PartialEq, Default, Schema)]
enum Mood {
    #[default]
    Calm,
    Angry,
}

/// Has a field of each kind that a table can have.
#[derive(Debug, Clone, PartialEq, Default, Schema)]
#[schema(gone("weight"))]
struct Beast {
    name: String,
    mood: Mood,
    #[schema(range(1..=20))]
    legs: u8,
    #[schema(at_most = "most")]
    least: i64,
    most: i64,
    #[schema(range(0.0..=0.1), was("pace"))]
    speed: f32,
    #[schema(degrees)]
    turn: f32,
    #[schema(missing = true)]
    can_swim: bool,
    #[schema(range(0.0..))]
    loot: Option<f32>,
}

impl TableRow for Beast {
    const PATH: &'static str = "data/beasts.table";
    const VERSION: u32 = 3;

    fn check(rows: &BTreeMap<String, Self>) -> Vec<Mistake> {
        let odd = rows.iter().filter(|(_, row)| row.legs % 2 == 1);
        odd.map(|(key, _)| Mistake::new(key, Some("legs"), "it limps"))
            .collect()
    }
}

fn beasts() -> Vec<TableType> {
    vec![TableType::of::<Beast>()]
}

const WOLF: &str = r#"(
    table: "Beast",
    version: 3,
    rows: {
        "wolf": (
            name: "Wolf",
            mood: "Angry",
            legs: 4,
            least: -2,
            most: 7,
            speed: 0.1,
            turn: 90.0,
            can_swim: true,
            loot: Some(2.5),
        ),
        "eel": (
            name: "Eel",
            mood: "Calm",
            legs: 2,
            least: 0,
            most: 0,
            speed: 0.0,
            turn: 0.0,
            can_swim: true,
            loot: None,
        ),
    },
)
"#;

fn checked(text: &str) -> CheckedTable {
    CheckedTable::parse(text, &beasts()).unwrap_or_else(|mistakes| panic!("{mistakes:?}\n{text}"))
}

/// `WOLF` with one of its parts in another form.
fn wolf_with(old: &str, new: &str) -> String {
    assert!(WOLF.contains(old), "{old}");
    WOLF.replacen(old, new, 1)
}

fn mistakes(text: &str) -> Vec<String> {
    let found = match Table::parse(text, &beasts()) {
        Ok((_, found)) => found,
        Err(mistake) => vec![mistake],
    };
    found.iter().map(Mistake::to_string).collect()
}

#[test]
fn a_table_is_read_and_written_as_it_is() {
    let table = checked(WOLF);
    assert_eq!(table.table().write(), WOLF);
    let rows = table.rows::<Beast>().unwrap();
    let wolf = Beast {
        name: "Wolf".into(),
        mood: Mood::Angry,
        legs: 4,
        least: -2,
        most: 7,
        speed: 0.1,
        turn: 90.0,
        can_swim: true,
        loot: Some(2.5),
    };
    assert_eq!(rows["wolf"], wolf);
    assert_eq!(rows["eel"].loot, None);
    assert!(table.rows::<Ability>().is_none());
}

#[test]
fn every_mistake_says_where_it_is() {
    let cases = [
        // The file.
        ("version: 3", "version: 4", "line 3, column 14: it has version 4, and this program knows version 3: it needs a newer program"),
        ("version: 3", "version: 0", "line 3, column 14: the version is a number from 1"),
        ("version: 3", "version: 3, author: 1", "line 3, column 25: a table has no 'author'"),
        ("version: 3,", "", "line 1, column 1: this is no table: it has no 'version'"),
        ("\"Beast\"", "\"Bird\"", "line 2, column 12: no table is called 'Bird': there is \"Beast\""),
        ("\"wolf\": (", "wolf: (", "line 4, column 11: the rows stand in curly brackets, each with its key in quotes"),
        ("\"eel\"", "\"wolf\"", "line 16, column 9: 'wolf' is there twice"),
        ("\"Beast\"", "Beast", "line 2, column 12: no table is called 'Beast': there is \"Beast\""),
        // The rows and their fields.
        ("\"wolf\"", "\"Wolf\"", "line 5, column 17: Wolf: a key has only a to z, 0 to 9 and _"),
        ("legs: 4,", "", "line 5, column 17: wolf, legs: it is missing"),
        ("legs: 4", "legs: 4, legs: 6", "line 8, column 22: 'legs' is there twice"),
        ("speed: 0.1", "speed: 0.1, pace: 0.2", "line 11, column 31: wolf, pace: it is called 'speed' now, and is there too"),
        // The values.
        ("\"Wolf\"", "Wolf", "line 6, column 19: wolf, name: it is Wolf, and has to be a text in quotes"),
        ("\"Wolf\"", "Some(\"Wolf\")", "line 6, column 19: wolf, name: it is Some(\"Wolf\"), and has to be a text in quotes"),
        ("\"Angry\"", "\"Sad\"", "line 7, column 19: wolf, mood: it is \"Sad\", and has to be one of \"Calm\", \"Angry\""),
        ("\"Angry\"", "Angry()", "line 7, column 19: wolf, mood: it is Angry(), and has to be one of \"Calm\", \"Angry\""),
        ("legs: 4", "legs: 256", "line 8, column 19: wolf, legs: it is 256, and has to be a whole number from 0 to 255"),
        ("legs: 4", "legs: 4.0", "line 8, column 19: wolf, legs: it is 4.0, and has to be a whole number from 0 to 255"),
        ("legs: 4", "legs: 22", "line 8, column 19: wolf, legs: it has to be from 1 to 20"),
        ("legs: 4", "legs: 3", "line 8, column 19: wolf, legs: it limps"),
        ("least: -2", "least: 8", "line 9, column 20: wolf, least: it is above 'most'"),
        ("speed: 0.1", "speed: 0.11", "line 11, column 20: wolf, speed: it has to be from 0 to 0.1"),
        ("speed: 0.1", "speed: NaN", "line 11, column 20: wolf, speed: it has to be a finite number"),
        ("turn: 90.0", "turn: -inf", "line 12, column 19: wolf, turn: it has to be a finite number"),
        ("turn: 90.0", "turn: 1e99", "line 12, column 19: wolf, turn: it is 1e99, and has to be a number"),
        ("can_swim: true", "can_swim: 1", "line 13, column 23: wolf, can_swim: it is 1, and has to be true or false"),
        ("Some(2.5)", "Some(-2.5)", "line 14, column 19: wolf, loot: it has to be at least 0"),
        ("Some(2.5)", "Some(Some(2.5))", "line 14, column 19: wolf, loot: it is Some(Some(2.5)), and has to be None or a number"),
    ];
    for (old, new, wanted) in cases {
        assert_eq!(mistakes(&wolf_with(old, new)), [wanted], "{old} -> {new}");
    }
    assert_eq!(
        mistakes(&wolf_with("rows: {", "rows: { \"snail\": 1,")),
        ["line 4, column 22: snail: a row has its fields in round brackets"]
    );
}

#[test]
fn all_mistakes_come_together_in_the_order_of_the_file() {
    let text = WOLF
        .replace("legs: 2", "legs: 0")
        .replace("\"Angry\"", "\"Sad\"")
        .replace("name: \"Wolf\",", "");
    let found = mistakes(&text);
    let starts = ["line 5, ", "line 7, ", "line 19, "];
    assert_eq!(found.len(), starts.len(), "{found:?}");
    for (found, start) in found.iter().zip(starts) {
        assert!(found.starts_with(start), "{found}");
    }
}

#[test]
fn no_broken_text_is_a_table_and_none_stops_the_program() {
    let whole = WOLF.trim_end();
    for end in 0..whole.len() {
        assert!(Table::parse(&whole[..end], &beasts()).is_err(), "{end}");
    }
    // Every byte in turn is another one, or gone.
    for (at, _) in WOLF.char_indices() {
        for new in ["", "\"", "(", ")", "}", ",", ":", "9", "-", "\u{fc}"] {
            let text = format!("{}{new}{}", &WOLF[..at], &WOLF[at + 1..]);
            if let Ok((table, found)) = Table::parse(&text, &beasts()) {
                let again = Table::parse(&table.write(), &beasts());
                let (again, still) = again.unwrap_or_else(|e| panic!("{e}\n{}", table.write()));
                assert_eq!(again.write(), table.write());
                assert_eq!(still.len(), found.len(), "{found:?} {still:?}");
                let _ = table.checked().map(|table| table.hash());
            }
        }
    }
}

#[test]
fn a_save_keeps_what_the_program_does_not_know() {
    let text = wolf_with("legs: 4,", "legs: 4, tail: [\"long\", 3],");
    let (mut table, found) = Table::parse(&text, &beasts()).unwrap();
    assert_eq!(found, []);
    assert_eq!(
        table.unknown_fields().collect::<Vec<_>>(),
        [("wolf", "tail")]
    );
    let old = table.set("wolf", "name", Value::Text("Old Wolf".into()));
    assert_eq!(old, Ok(Some(Value::Text("Wolf".into()))));

    let (table, _) = Table::parse(&table.write(), &beasts()).unwrap();
    let text = table.write();
    assert!(text.contains("tail: [\"long\", 3],"), "{text}");
    assert!(text.contains("name: \"Old Wolf\","), "{text}");

    let table = table.checked().unwrap();
    let known = WOLF.replace("\"Wolf\"", "\"Old Wolf\"");
    assert_eq!(table.write_known(), known);
    assert_eq!(table.hash(), checked(&known).hash());
}

/// So the editor can show it, and a person can put it right.
#[test]
fn a_save_keeps_a_wrong_value() {
    let text = wolf_with("legs: 4", "legs: many");
    let (mut table, found) = Table::parse(&text, &beasts()).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(table.write(), text);
    let four = checked(WOLF).table().rows()[0].1.field("legs").cloned();
    table.set("wolf", "legs", four.unwrap()).unwrap();
    assert_eq!(table.write(), WOLF);
    assert!(table.checked().is_ok());
}

#[test]
fn an_edit_is_checked_as_a_file_is() {
    let (mut table, _) = Table::parse(WOLF, &beasts()).unwrap();
    let mut refused = |row, field, value| table.set(row, field, value).unwrap_err().to_string();
    let text = || Value::Text("x".into());
    assert_eq!(
        refused("wolf", "turn", text()),
        "wolf, turn: it has to be a number"
    );
    assert_eq!(
        refused("wolf", "turn", Value::Raw("1".into())),
        "wolf, turn: it has to be a number"
    );
    assert_eq!(
        refused("wolf", "tail", text()),
        "wolf, tail: there is no such field"
    );
    assert_eq!(
        refused("bear", "name", text()),
        "bear: there is no such row"
    );

    table.set("wolf", "speed", Value::F32(f32::NAN)).unwrap();
    let found = table.checked().err().unwrap();
    let wanted = Mistake::new("wolf", Some("speed"), "it has to be a finite number");
    assert_eq!(found, [wanted]);
}

#[test]
fn a_field_that_was_missing_comes_to_its_place() {
    let (mut table, _) = Table::parse(&wolf_with("legs: 4,", ""), &beasts()).unwrap();
    let four = checked(WOLF).table().rows()[0].1.field("legs").cloned();
    assert_eq!(table.set("wolf", "legs", four.unwrap()), Ok(None));
    assert_eq!(table.write(), WOLF);
}

#[test]
fn the_hash_is_of_what_a_table_means() {
    let hash = checked(WOLF).hash();
    let same = [
        ("speed: 0.1", "pace: 0.1"),
        ("turn: 90.0", "turn: 90"),
        ("legs: 4", "legs: 0x4"),
        ("can_swim: true,", ""),
        ("Some(2.5)", "2.5"),
        ("version: 3", "version: 1"),
        ("legs: 4", "weight: 9, legs: 4"),
        ("legs: 4", "/* so many */ legs: 4"),
        ("legs: 4,\n            least: -2", "least: -2, legs: 4"),
    ];
    for (old, new) in same {
        assert_eq!(checked(&wolf_with(old, new)).hash(), hash, "{old} -> {new}");
    }
    let mut seen = vec![hash];
    let others = [
        ("\"wolf\"", "\"wolves\""),
        ("\"Wolf\"", "\"wolf\""),
        ("\"Angry\"", "\"Calm\""),
        ("legs: 4", "legs: 6"),
        ("least: -2", "least: -3"),
        ("speed: 0.1", "speed: 0.099999994"),
        ("turn: 90.0", "turn: -90.0"),
        ("can_swim: true", "can_swim: false"),
        ("Some(2.5)", "None"),
        ("Some(2.5)", "Some(0.0)"),
    ];
    for (old, new) in others {
        let hash = checked(&wolf_with(old, new)).hash();
        assert!(!seen.contains(&hash), "{old} -> {new}");
        seen.push(hash);
    }
}

#[test]
fn the_hash_is_the_same_for_rows_from_anywhere() {
    let table = checked(WOLF);
    let rows = table.rows::<Beast>().unwrap();
    let typed = Table::of(&rows);
    // The other order: by key.
    assert_ne!(typed.write(), WOLF);
    assert_eq!(typed.checked().unwrap().hash(), table.hash());

    let node = Node::parse(WOLF).unwrap();
    let read = CheckedTable::from_node(&node, &beasts()).unwrap();
    assert_eq!(read.hash(), table.hash());

    let mut wrong = rows;
    wrong.get_mut("eel").unwrap().speed = 3.0;
    let found = Table::of(&wrong).checked().err().unwrap();
    let wanted = "eel, speed: it has to be from 0 to 0.1";
    assert_eq!(found[0].to_string(), wanted);
}

/// Another number here means that a client and a server of two builds refuse each other
/// over the same rows.
#[test]
fn the_hash_never_changes() {
    assert_eq!(checked(WOLF).hash(), 0xcfdf_cf83_fabf_1231);
    let abilities = CheckedTable::parse(ABILITY_FILE, types()).unwrap();
    assert_eq!(abilities.hash(), 0x6ca7_259b_3721_f845);
    // Rows that are equal have one hash: whoever has it asks for no others.
    let minus = ABILITY_FILE.replacen("cast_secs: 0.0", "cast_secs: -0.0", 1);
    assert_ne!(minus, ABILITY_FILE);
    let minus = CheckedTable::parse(&minus, types()).unwrap();
    assert_eq!(minus.hash(), abilities.hash());
}

/// The first form of these files had `asleep: true` in place of a mood.
#[test]
fn an_older_file_is_brought_to_the_new_form() {
    #[derive(Debug, PartialEq, Default, Schema)]
    #[schema(upgrade = with_mood)]
    struct Cat {
        mood: String,
    }
    impl TableRow for Cat {
        const PATH: &'static str = "data/cats.table";
        const VERSION: u32 = 2;
    }
    fn with_mood(node: &mut Node) {
        let Some(asleep) = node.field("asleep").map(Node::as_bool) else {
            return;
        };
        let mood = if asleep == Some(true) {
            "sleepy"
        } else {
            "awake"
        };
        if let schema::Is::Fields { fields, .. } = &mut node.is {
            fields.retain(|(key, _)| key != "asleep");
        }
        node.set_text("mood", mood);
    }

    let types = [TableType::of::<Cat>()];
    let read = |text: &str| CheckedTable::parse(text, &types).expect("right");
    let rows = r#"{"tom": (asleep: true), "kit": (mood: "wild")}"#;
    let old = read(&format!(r#"(table: "Cat", version: 1, rows: {rows})"#));
    let written = old.table().write();
    assert!(written.contains("version: 2,"), "{written}");
    assert!(written.contains("mood: \"sleepy\","), "{written}");
    assert!(written.contains("mood: \"wild\","), "{written}");
    assert!(!written.contains("asleep"), "{written}");
    assert_eq!(read(&written).hash(), old.hash());
}

#[test]
#[should_panic(expected = "no table can have Herd.members")]
fn no_table_has_a_list() {
    #[derive(Default, Schema)]
    struct Herd {
        members: Vec<String>,
    }
    impl TableRow for Herd {
        const PATH: &'static str = "";
    }
    TableType::of::<Herd>();
}

#[test]
#[should_panic(expected = "no table can have Shelf.width")]
fn no_table_has_a_number_of_another_size_on_the_server() {
    #[derive(Default, Schema)]
    struct Shelf {
        width: usize,
    }
    impl TableRow for Shelf {
        const PATH: &'static str = "";
    }
    TableType::of::<Shelf>();
}

#[test]
#[should_panic(expected = "no table can have Box.content")]
fn no_table_has_a_choice_with_fields() {
    #[derive(Default, Schema)]
    enum Content {
        #[default]
        Nothing,
        Coins {
            count: u32,
        },
    }
    #[derive(Default, Schema)]
    struct Box {
        content: Content,
    }
    impl TableRow for Box {
        const PATH: &'static str = "";
    }
    TableType::of::<Box>();
}

#[test]
#[should_panic(expected = "no table can have Sign.full text")]
fn no_table_has_a_field_that_needs_quotes() {
    #[derive(Default, Schema)]
    struct Sign {
        #[schema(key = "full text")]
        text: String,
    }
    impl TableRow for Sign {
        const PATH: &'static str = "";
    }
    TableType::of::<Sign>();
}

/// The game would have the default in its place, and the hash the value of the file.
#[test]
fn a_value_that_its_type_refuses_is_a_mistake() {
    #[derive(Debug, Clone, PartialEq, Default, Schema)]
    #[schema(fits = is_open)]
    enum Door {
        #[default]
        Open,
        Shut,
    }
    fn is_open(door: &Door) -> bool {
        *door == Door::Open
    }
    #[derive(Debug, PartialEq, Default, Schema)]
    struct Room {
        door: Door,
        hatch: Door,
    }
    impl TableRow for Room {
        const PATH: &'static str = "";
    }
    let text =
        r#"(table: "Room", version: 1, rows: {"a": (door: "Shut", window: 1, hatch: "Shut")})"#;
    let found = CheckedTable::parse(text, &[TableType::of::<Room>()]).err();
    let found = found.expect("a mistake");
    let found: Vec<_> = found.iter().map(Mistake::to_string).collect();
    let wanted = [
        "line 1, column 48: a, door: the game cannot take this value",
        "line 1, column 74: a, hatch: the game cannot take this value",
    ];
    assert_eq!(found, wanted);
}

#[test]
fn every_table_has_its_own_name_and_file() {
    for (place, ty) in types().iter().enumerate() {
        for other in &types()[..place] {
            assert_ne!(ty.path, other.path);
            assert_ne!(ty.row.key, other.row.key);
        }
    }
}

/// Until the game reads the table (M18.7), the numbers are in two places.
#[test]
fn the_abilities_are_those_of_the_code() {
    let table = CheckedTable::parse(ABILITY_FILE, types()).unwrap();
    assert_eq!(table.table().write(), ABILITY_FILE);
    let rows = table.rows::<Ability>().unwrap();
    assert_eq!(rows.len(), ABILITIES.len());
    for (key, row) in rows {
        let (id, kind) = ability_of_key(&key).unwrap();
        let place = ABILITIES.iter().position(|def| def.id == id).unwrap();
        let def = &ABILITIES[place];
        let wanted = Ability {
            name: def.name.into(),
            kind: def.kind,
            slot: place as u8 + 1,
            cast_secs: def.cast_secs,
            cooldown_secs: def.cooldown_secs,
            mana_cost: def.mana_cost,
            range_m: def.range_m,
            amount: def.amount,
            projectile_speed_mps: def.projectile_speed_mps,
        };
        assert_eq!((kind, row), (def.kind, wanted));
    }
}

/// The server stops at some of these.
#[test]
fn no_ability_has_numbers_that_its_kind_cannot_have() {
    let cases = [
        (
            "kind: \"Strike\"",
            "kind: \"NovaAoe\"",
            "strike, kind: it is a Strike in the game",
        ),
        ("slot: 4", "slot: 1", "strike, slot: heal is there already"),
        ("slot: 4", "slot: 5", "heal, slot: it has to be from 1 to 4"),
        (
            "cast_secs: 2.0",
            "cast_secs: 0.0",
            "heal, cast_secs: it has to be at least 0.1 for a Heal",
        ),
        (
            "cast_secs: 1.5",
            "cast_secs: 0.0",
            "firebolt, cast_secs: it has to be at least 0.1 for a Projectile",
        ),
        (
            "cast_secs: 0.0",
            "cast_secs: 1.0",
            "strike, cast_secs: it has to be 0 for a Strike",
        ),
        (
            "mps: 30.0",
            "mps: 0.0",
            "firebolt, projectile_speed_mps: it has to be at least 30 for a Projectile",
        ),
        (
            "range_m: 25.0",
            "range_m: 50.0",
            "firebolt, projectile_speed_mps: it has to be at least 49 for a Projectile",
        ),
        (
            "mps: 30.0",
            "mps: 1e9",
            "firebolt, projectile_speed_mps: it has to be from 0 to 200",
        ),
        (
            "range_m: 8.0",
            "range_m: 1000000.0",
            "nova, range_m: it has to be from 0 to 100",
        ),
        (
            "cooldown_secs: 5.0",
            "cooldown_secs: 1e20",
            "heal, cooldown_secs: it has to be from 0 to 86400",
        ),
        (
            "range_m: 0.0",
            "range_m: 1.0",
            "heal, range_m: it has to be 0 for a Heal",
        ),
        (
            "mana_cost: 40.0",
            "mana_cost: -1.0",
            "nova, mana_cost: it has to be at least 0",
        ),
        (
            "mps: 0.0",
            "mps: 9.0",
            "strike, projectile_speed_mps: it has to be 0 for a Strike",
        ),
        (
            "range_m: 8.0",
            "range_m: 0.0",
            "nova, range_m: it has to be at least 0.5 for a NovaAoe",
        ),
    ];
    for (old, new, wanted) in cases {
        assert!(ABILITY_FILE.contains(old), "{old}");
        let text = ABILITY_FILE.replacen(old, new, 1);
        let found = CheckedTable::parse(&text, types()).err().unwrap();
        let found: Vec<_> = found.iter().map(Mistake::to_string).collect();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].ends_with(&format!(": {wanted}")), "{found:?}");
    }
}

#[test]
fn an_ability_may_lack_a_row_and_no_other_may_have_one() {
    let text = ABILITY_FILE.replacen("\"nova\"", "\"meteor\"", 1);
    let found = CheckedTable::parse(&text, types()).err().unwrap();
    let found: Vec<_> = found.iter().map(|it| &*it.message).collect();
    assert_eq!(found, ["the game has no such ability"]);

    let mut table = CheckedTable::parse(ABILITY_FILE, types())
        .unwrap()
        .table()
        .clone();
    let nova = table.rows().iter().position(|row| row.0 == "nova");
    table.put_row(nova.unwrap(), "nova", None);
    let short = Abilities::read(&table.write()).ok().unwrap();
    assert_eq!(short.taken_away().collect::<Vec<_>>(), ["nova"]);
}

/// What is published is a whole table that this program knows all of, with the hash of the
/// file.
#[test]
fn abilities_to_publish_are_known_and_some() {
    let all = Abilities::read(ABILITY_FILE).ok().unwrap();
    assert_eq!(all.hash, 0x6ca7_259b_3721_f845);
    assert_eq!(all.rows.len(), ABILITIES.len());
    assert_eq!(all.taken_away().count(), 0);

    let messages = |text: &str| -> Vec<String> {
        let mistakes = Abilities::read(text).expect_err("refused");
        mistakes.iter().map(|it| it.to_string()).collect()
    };
    let mut table = CheckedTable::parse(ABILITY_FILE, types())
        .unwrap()
        .table()
        .clone();
    while let Some(row) = table.rows().first().map(|it| it.0.clone()) {
        table.put_row(0, &row, None);
    }
    assert!(messages(&table.write())[0].contains("a game without an ability"));
    let typo = messages(&ABILITY_FILE.replacen("mana_cost", "mana_cots", 1));
    assert_eq!(typo.len(), 2, "{typo:?}");
    assert!(typo.iter().any(|it| it.contains("mana_cots")), "{typo:?}");
    let odd = ABILITY_FILE.replacen("mana_cost", "spirit: 3, mana_cost", 1);
    let odd = messages(&odd);
    assert_eq!(odd.len(), 1);
    assert!(
        odd[0].contains("spirit") && odd[0].contains("does not know"),
        "{odd:?}"
    );
}

#[test]
fn a_row_comes_goes_and_comes_back_to_its_place() {
    let (mut table, _) = Table::parse(ABILITY_FILE, types()).unwrap();
    let before = table.write();
    let new = table.new_row();
    assert_eq!(new, Ability::default().to_value());
    assert_eq!(table.put_row(1, "slam", Some(new)), None);
    let keys = |table: &Table| -> Vec<String> {
        table.rows().iter().map(|(key, _)| key.clone()).collect()
    };
    assert_eq!(keys(&table), ["strike", "slam", "firebolt", "nova", "heal"]);
    assert!(table.put_row(1, "slam", None).is_some());
    let nova = table.put_row(0, "nova", None);
    assert_eq!(keys(&table), ["strike", "firebolt", "heal"]);
    assert_eq!(table.put_row(2, "nova", nova.clone()), None);
    // One that is there keeps its place.
    assert_eq!(table.put_row(0, "nova", nova.clone()), nova);
    assert_eq!(table.write(), before);
}

#[test]
fn no_two_rows_have_one_key() {
    let row = |key: &str| (key.to_string(), Ability::default().to_value());
    let ty = TableType::of::<Ability>();
    let twice = Table::of_rows(ty.clone(), vec![row("a"), row("b"), row("a")]);
    let mistake = twice.err().expect("two with one key");
    assert_eq!(mistake.row.as_deref(), Some("a"));
    assert!(Table::of_rows(ty, vec![row("a"), row("b")]).is_ok());
}

/// A data asset.
#[derive(Debug, Clone, PartialEq, Default, Schema)]
struct Climate {
    rain: f32,
}

impl TableRow for Climate {
    const PATH: &'static str = "data/climate.table";
    const IS_ASSET: bool = true;
}

#[test]
fn a_data_asset_has_one_row() {
    let of = |keys: &[&str]| {
        let rows = keys.iter().map(|key| (key.to_string(), Climate::default()));
        Table::of(&rows.collect()).mistakes()
    };
    assert_eq!(of(&["world"]), []);
    assert_eq!(of(&[])[0].message, "it has 0 rows, and has to have one");
    assert_eq!(of(&["a", "b"]).len(), 1);
}
