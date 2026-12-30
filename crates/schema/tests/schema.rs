//! From text to value to Rust and back.

use std::any::TypeId;
use std::collections::BTreeMap;

use schema::sample::Dice;
use schema::{
    Angle, Data, Field, Int, IntType, Is, Kept, Kind, Name, New, Node, Put, Schema, Shape, Step,
    Type, Value, Writer,
};

/// Opens.
///
/// And closes
/// again.
#[derive(Debug, Clone, PartialEq, Schema)]
#[schema(gone("hinge"), upgrade = older_door)]
struct Door {
    /// How fast.
    #[schema(unit = "m/s", range(0.0..=9.5), group = "Moving", was("velocity"))]
    speed: f32,
    #[schema(missing = 0.0, label = "Mass", at_most = "angle")]
    weight: f32,
    #[schema(degrees)]
    angle: f32,
    #[schema(color)]
    tint: glam::Vec3,
    #[schema(asset = "mesh")]
    meshes: Vec<String>,
    #[schema(entity = "Key")]
    opened_by: Option<uuid::Uuid>,
    size: u64,
    small: i8,
    locked: [bool; 3],
    lock: Lock,
    #[schema(omit)]
    notes: BTreeMap<String, Note>,
    #[schema(transient)]
    is_open: bool,
    #[schema(skip)]
    #[allow(dead_code)]
    body: Option<Handle>,
}

#[derive(Debug, Clone, PartialEq)]
struct Handle;

#[derive(Debug, Clone, PartialEq, Schema)]
#[schema(braces, tag = "kind")]
enum Lock {
    /// Nobody can open it.
    Closed,
    Code {
        #[schema(default = 4)]
        digits: u8,
        code: String,
    },
    #[schema(key = "Strength")]
    Force(#[schema(default = 2.5)] f32),
}

#[derive(Debug, Clone, PartialEq, Schema)]
enum Note {
    Text {
        value: String,
    },
    Link {
        #[schema(entity)]
        id: String,
    },
    Many {
        items: Vec<Lock>,
    },
}

impl Default for Door {
    fn default() -> Self {
        Self {
            speed: 1.5,
            weight: 80.0,
            angle: 90.0,
            tint: glam::Vec3::ONE,
            meshes: vec!["door.mesh".into()],
            opened_by: None,
            size: 1,
            small: -1,
            locked: [true, false, false],
            lock: Lock::Closed,
            notes: BTreeMap::new(),
            is_open: false,
            body: None,
        }
    }
}

/// Very old files have the speed under the name of the unit.
fn older_door(node: &mut Node) {
    if let Is::Fields { fields, .. } = &mut node.is {
        for (key, _) in fields {
            if key == "mps" {
                *key = "speed".into();
            }
        }
    }
}

fn read(ty: &Type, text: &str) -> Value {
    ty.read(
        &Node::parse(text).unwrap_or_else(|e| panic!("{e}: {text}")),
        "",
    )
}

fn write(ty: &Type, value: &Value) -> String {
    let mut writer = Writer::new();
    writer.value(&Kind::Type(ty.clone().into()), value);
    writer.finish()
}

fn door(text: &str) -> (Door, Kept) {
    let mut kept = Kept::default();
    let door = Door::from_value(&read(Door::describe(), text), &mut kept).expect("a struct");
    (door, kept)
}

/// What a file has after the door was loaded, changed and saved.
fn saved(text: &str, change: impl FnOnce(&mut Door)) -> String {
    let (mut door, kept) = door(text);
    change(&mut door);
    let mut value = door.to_value();
    kept.put_back(&mut value);
    write(Door::describe(), &value)
}

#[test]
fn a_type_describes_itself() {
    let ty = Door::describe();
    assert_eq!((&*ty.key, &*ty.rust), ("Door", "schema::Door"));
    assert_eq!(ty.help, "Opens.\nAnd closes again.");
    let field = |key: &str| ty.fields().iter().find(|f| f.key == key).expect("a field");
    let speed = field("speed");
    assert_eq!(
        (&*speed.help, &*speed.unit, &*speed.group),
        ("How fast.", "m/s", "Moving")
    );
    assert_eq!((speed.range.min, speed.range.max), (Some(0.0), Some(9.5)));
    assert_eq!(
        (&speed.default, speed.when_missing()),
        (&Value::F32(1.5), &Value::F32(1.5))
    );
    assert_eq!(field("weight").default, Value::F32(80.0));
    assert_eq!(*field("weight").when_missing(), Value::F32(0.0));
    let weight = field("weight");
    assert_eq!(
        (&*weight.label, weight.at_most.as_deref()),
        ("Mass", Some("angle"))
    );
    assert_eq!((&*speed.label, speed.at_most.as_deref()), ("", None));
    assert_eq!(field("angle").kind, Kind::Angle(Angle::Degrees));
    assert_eq!(field("tint").kind, Kind::Color(3));
    assert_eq!(
        field("meshes").kind,
        Kind::List(Kind::Asset("mesh".into()).into())
    );
    let key = Kind::Entity {
        with: Some("Key".into()),
    };
    assert_eq!(field("opened_by").kind, Kind::Optional(key.into()));
    assert_eq!(field("locked").kind, Kind::Array(Kind::Bool.into(), 3));
    assert!(field("is_open").transient && field("notes").omit);
    assert!(ty.fields().iter().all(|field| field.key != "body"));
    assert_eq!(ty.default_value(), Door::default().to_value());

    let Shape::Choice(lock) = &Lock::describe().shape else {
        panic!("a choice");
    };
    assert_eq!(
        (&*lock.tag, lock.braces, lock.cases.len()),
        ("kind", true, 3)
    );
    let force = &lock.cases[2];
    assert_eq!(
        (&*force.key, &*force.rust, &*force.fields[0].key),
        ("Strength", "Force", "value")
    );
    assert_eq!(force.fields[0].default, Value::F32(2.5));
}

#[test]
fn any_value_is_the_same_after_a_file_and_after_rust() {
    let ty = Door::describe();
    for seed in 0..2000 {
        let value = Dice::new(seed).value(&Kind::Type(ty.clone()));
        let text = write(ty, &value);
        assert_eq!(read(ty, &text), value, "{text}");
        let mut kept = Kept::default();
        let door = Door::from_value(&value, &mut kept).expect("a struct");
        assert!(kept.is_empty(), "{kept:?}");
        assert_eq!(door.to_value(), value, "{text}");
    }
}

#[test]
fn a_file_has_the_form_that_ours_have() {
    let mut door = Door {
        speed: 2.0,
        meshes: vec![],
        opened_by: Some(uuid::Uuid::from_u128(7)),
        lock: Lock::Force(-0.0),
        ..Door::default()
    };
    let text = r#"(
    speed: 2.0,
    weight: 80.0,
    angle: 90.0,
    tint: (1.0, 1.0, 1.0),
    meshes: [],
    opened_by: Some("00000000-0000-0000-0000-000000000007"),
    size: 1,
    small: -1,
    locked: (true, false, false),
    lock: {
        "kind": "Strength",
        "value": -0.0,
    },
)"#;
    assert_eq!(write(Door::describe(), &door.to_value()), text);
    door.notes
        .insert("a \"b\"".into(), Note::Text { value: "\n".into() });
    let notes = r#"    notes: {
        "a \"b\"": (
            type: "Text",
            value: "\n",
        ),
    },
)"#;
    let text = write(Door::describe(), &door.to_value());
    assert!(text.ends_with(notes), "{text}");
}

#[test]
fn what_a_file_leaves_out_and_what_it_calls_otherwise() {
    let (empty, kept) = door("()");
    assert_eq!(
        empty,
        Door {
            weight: 0.0,
            ..Door::default()
        }
    );
    assert!(kept.is_empty());
    for old in [
        "(velocity: 7.0, hinge: Left)",
        "(mps: 7.0)",
        "Door(speed: Some(7),)",
    ] {
        let (door, kept) = door(old);
        assert_eq!(door.speed, 7.0, "{old}");
        assert!(kept.is_empty(), "{old}: {kept:?}");
    }
    // One under the former key beside the current one is kept, not read.
    let both = "(speed: 7.0, velocity: 3.0)";
    let (with_both, kept) = door(both);
    assert_eq!(with_both.speed, 7.0);
    assert!(!kept.is_empty(), "{kept:?}");
    assert!(saved(both, |_| {}).contains("velocity: 3.0"));
    let locks = [
        (r#""Closed""#, Lock::Closed),
        ("Closed", Lock::Closed),
        ("Closed()", Lock::Closed),
        (
            "Code(code: \"1\")",
            Lock::Code {
                digits: 4,
                code: "1".into(),
            },
        ),
        (
            r#"{"kind": "Code"}"#,
            Lock::Code {
                digits: 4,
                code: "".into(),
            },
        ),
        (r#"(kind: "Strength")"#, Lock::Force(2.5)),
    ];
    for (text, lock) in locks {
        let (door, kept) = door(&format!("(lock: {text})"));
        assert_eq!(door.lock, lock, "{text}");
        assert!(kept.is_empty(), "{text}: {kept:?}");
    }
}

const STRANGE: &str = r#"(
    speed: Fast( /* very */ 3),
    size: 300000000000000000000,
    small: 200,
    tint: Red,
    meshes: ["a", 5, "b"],
    locked: (true, 7, false),
    opened_by: Some("nobody"),
    lock: {"kind": "Code", "digits": 5, "code": "1", "tries": [1, 2]},
    notes: {
        "bad": (type: "Sound", file: "a\u{e9}.ogg"),
        "good": (type: "Many", items: ["Closed", "Glued", Code(digits: -1)]),
    },
    future: (a: 1, /* why */ b: Linear, c: 'x', d: {1: 2}),
)"#;

const STRANGE_PARTS: &[&str] = &[
    "speed: Fast( /* very */ 3),",
    "size: 300000000000000000000,",
    "small: 200,",
    "tint: Red,",
    "locked: (true, 7, false),",
    r#"opened_by: Some("nobody"),"#,
    r#""tries": [1, 2],"#,
    r#""bad": (type: "Sound", file: "a\u{e9}.ogg"),"#,
    r#""Glued","#,
    r#""digits": -1,"#,
    "future: (a: 1, /* why */ b: Linear, c: 'x', d: {1: 2}),",
];

#[test]
fn what_nobody_knows_is_kept() {
    let (door, _) = door(STRANGE);
    let expected = Door {
        weight: 0.0,
        // `5` keeps its place, `"Glued"` has none.
        meshes: vec!["a".into(), "".into(), "b".into()],
        lock: Lock::Code {
            digits: 5,
            code: "1".into(),
        },
        notes: [(
            "good".to_string(),
            Note::Many {
                items: vec![
                    Lock::Closed,
                    Lock::Code {
                        digits: 4,
                        code: "".into(),
                    },
                ],
            },
        )]
        .into(),
        ..Door::default()
    };
    assert_eq!(door, expected, "the rest is as if the file said nothing");

    let once = saved(STRANGE, |_| {});
    for part in STRANGE_PARTS {
        assert!(once.contains(part), "{part} is not in {once}");
    }
    assert!(
        once.contains("\"a\",\n        5,\n        \"b\","),
        "{once}"
    );
    assert_eq!(saved(&once, |_| {}), once);

    let edited = saved(STRANGE, |door| {
        door.angle = 1.0;
        door.meshes.push("c".into());
        door.lock = Lock::Code {
            digits: 6,
            code: "1".into(),
        };
    });
    for part in STRANGE_PARTS {
        assert!(edited.contains(part), "{part} is not in {edited}");
    }
    assert!(
        edited.contains("5,\n        \"b\",\n        \"c\","),
        "{edited}"
    );
}

#[test]
fn a_change_wins_over_what_was_kept() {
    let edited = saved(STRANGE, |door| {
        door.speed = 9.0;
        door.lock = Lock::Force(1.0);
        door.notes.clear();
    });
    assert!(edited.contains("speed: 9.0,"), "{edited}");
    assert!(
        !edited.contains("tries"),
        "not the lock's any more: {edited}"
    );
    assert!(!edited.contains("Glued"), "{edited}");
    assert!(edited.contains("Sound"), "nobody saw that one: {edited}");
}

#[test]
fn a_key_that_is_no_name_comes_back() {
    let ty = Type::new("Empty", vec![]);
    let text = "{\n    \"two words\": 1,\n    \"a-b\": 2,\n}";
    assert_eq!(write(&ty, &read(&ty, text)), text);
    let text = "(\n    r#a-b: 2,\n    r#1st: 3,\n)";
    assert_eq!(write(&ty, &read(&ty, text)), text);
}

#[test]
fn references_are_found_by_their_kind() {
    let text = r#"(opened_by: Some("A"), notes: {
        "a": (type: "Link", id: "B"), "b": (type: "Text", value: "C"), "c": (type: "Later", id: "D"),
    }, meshes: ["E"])"#;
    let mut value = read(Door::describe(), text);
    let mut found = Vec::new();
    Door::describe().entities(&mut value, &mut |id| {
        found.push(id.clone());
        id.push('2');
    });
    assert_eq!(found, ["A", "B"]);
    let text = write(Door::describe(), &value);
    assert!(
        text.contains(r#"Some("A2")"#) && text.contains(r#"id: "B2""#),
        "{text}"
    );
}

/// What the game keeps in a component beside its value can be read, but only apart from it.
#[test]
fn what_is_live_is_in_no_value() {
    let door = Door {
        is_open: true,
        ..Door::default()
    };
    assert_eq!(door.live(), [("is_open".into(), Value::Bool(true))]);
    assert_eq!(door.to_value().field("is_open"), None);
}

/// What Rust code reads that is written from a description: by its type and place.
#[test]
fn every_field_is_where_the_offsets_say() {
    let door = Door {
        size: 77,
        small: -3,
        angle: 12.5,
        is_open: true,
        ..Door::default()
    };
    let start = (&raw const door).cast::<u8>();
    let ty = Door::describe();
    assert_eq!(Door::offsets().len(), ty.fields().len());
    let mut read = Vec::new();
    for (field, &offset) in ty.fields().iter().zip(Door::offsets()) {
        // SAFETY: `offset` is that of a field of `door` with the type of `type_id`.
        let value = unsafe {
            let at = start.add(offset);
            let id = field.type_id.expect("a Rust type");
            if id == TypeId::of::<f32>() {
                (*at.cast::<f32>()).to_value()
            } else if id == TypeId::of::<u64>() {
                (*at.cast::<u64>()).to_value()
            } else if id == TypeId::of::<i8>() {
                (*at.cast::<i8>()).to_value()
            } else if id == TypeId::of::<bool>() {
                (*at.cast::<bool>()).to_value()
            } else {
                continue;
            }
        };
        if field.transient {
            assert_eq!(value, Value::Bool(true));
        } else {
            assert_eq!(Some(&value), door.to_value().field(&field.key));
        }
        read.push(&*field.key);
    }
    assert_eq!(
        read,
        ["speed", "weight", "angle", "size", "small", "is_open"]
    );
}

fn script(fields: Vec<Field>) -> Type {
    let omit = |mut field: Field| {
        field.omit = true;
        field
    };
    Type::new("Lift.claw", fields.into_iter().map(omit).collect())
}

/// Else a second load would read what is there under the former key.
#[test]
fn a_field_beside_its_former_key_is_not_left_out() {
    #[derive(Default, Schema)]
    struct Lift {
        #[schema(omit, was("old"))]
        speed: i32,
    }
    let save = |text: &str| {
        let value = Lift::describe().read(&Node::parse(text).expect("a text"), "");
        let mut writer = Writer::new();
        writer.value(&Lift::kind(), &value);
        writer.finish()
    };
    let once = save("(speed: 0, old: 5)");
    assert!(
        once.contains("speed: 0") && once.contains("old: 5"),
        "{once}"
    );
    assert_eq!(save(&once), once);
    assert_eq!(save("(speed: 0)"), "()");
}

/// Also below another field, and what nobody knows stays.
#[test]
fn a_path_gets_the_names_of_today() {
    #[derive(Default, Schema)]
    struct Door {
        #[schema(was("speed"))]
        pace: i32,
    }
    #[derive(Default, Schema)]
    struct Lift {
        #[schema(was("gate"))]
        door: Door,
    }
    fn field(key: &str) -> Step {
        Step::Field(key.to_string().into())
    }
    let mut path = [field("gate"), field("speed")];
    Lift::describe().update(&mut path);
    assert_eq!(path, [field("door"), field("pace")]);
    let mut path = [field("roof"), field("speed")];
    Lift::describe().update(&mut path);
    assert_eq!(path, [field("roof"), field("speed")]);
}

/// What an `upgrade` gives and the type cannot read is kept as that text.
#[test]
fn a_text_that_an_upgrade_gives_is_not_that_of_the_file() {
    #[derive(Default, Schema)]
    #[schema(upgrade = upgrade)]
    struct Lift {
        speed: i32,
        floors: i32,
    }
    fn upgrade(node: &mut Node) {
        node.set_text("speed", "a \"b\"");
        node.set_text("floors", "many");
    }
    let node = Node::parse("(speed: 3)").expect("a text");
    let value = Lift::describe().read(&node, "");
    let raw = |text: &str| Some(Value::Raw(text.into()));
    assert_eq!(value.field("speed").cloned(), raw(r#""a \"b\"""#));
    assert_eq!(value.field("floors").cloned(), raw(r#""many""#));
}

/// Shaped like a script that is changed while the game runs: its fields are in no
/// Rust type.
#[test]
fn a_description_can_change_while_the_program_runs() {
    let entity = || Kind::Entity {
        with: Some("Door".into()),
    };
    let int = |value| {
        Value::Int(Int {
            value,
            ty: IntType::I32,
        })
    };
    let old = script(vec![
        Field::new("speed", Kind::F32, Value::F32(2.0)),
        Field::new("door", Kind::Optional(entity().into()), Value::None),
        Field::new("floors", Kind::Int(IntType::I32), int(3)),
        Field::new("name", Kind::Text, Value::Text("lift".into())),
    ]);
    let mut value = old.default_value();
    assert_eq!(write(&old, &value), "()", "only what differs is saved");
    let set = |value: &mut Value, key: &str, new: Value| {
        *value.field_mut(key).expect("a field") = new;
    };
    set(&mut value, "door", Value::Text("A".into()));
    set(&mut value, "floors", int(9));
    set(&mut value, "name", Value::Text("big".into()));
    let text = write(&old, &value);
    assert_eq!(
        text,
        "(\n    door: Some(\"A\"),\n    floors: 9,\n    name: \"big\",\n)"
    );
    assert_eq!(read(&old, &text), value);

    // `floors` is gone, `name` has another type, `doors` is new.
    let new = script(vec![
        Field::new("speed", Kind::F32, Value::F32(4.0)),
        Field::new("door", Kind::Optional(entity().into()), Value::None),
        Field::new("name", Kind::Bool, Value::Bool(true)),
        Field::new("doors", Kind::List(entity().into()), Value::List(vec![])),
    ]);
    let mut changed = read(&new, &text);
    assert_eq!(
        changed.field("speed"),
        Some(&Value::F32(4.0)),
        "it was never set"
    );
    assert_eq!(changed.field("door"), value.field("door"));
    assert_eq!(changed.field("doors"), Some(&Value::List(vec![])));
    assert_eq!(changed.field("name"), Some(&Value::Raw("\"big\"".into())));
    assert_eq!(changed.field("floors"), Some(&Value::Raw("9".into())));
    new.entities(&mut changed, &mut |id| *id = "copy".into());

    // And back.
    set(&mut value, "door", Value::Text("copy".into()));
    let back = read(&old, &write(&new, &changed));
    for field in old.fields() {
        assert_eq!(back.field(&field.key), value.field(&field.key));
    }
    let gone = Name::from("doors");
    assert!(back.field(&gone).is_none(), "nobody set it");
}

#[test]
fn a_part_below_a_place_that_is_gone_stays_out() {
    let mut kept = Kept::default();
    kept.below(Step::Field("lock".into()), |kept| {
        kept.below(Step::Case("Code".into()), |kept| {
            kept.keep(Step::Field("tries".into()), &Value::Raw("1".into()), None);
        });
    });
    let mut other = Door {
        lock: Lock::Closed,
        ..Door::default()
    }
    .to_value();
    let before = other.clone();
    kept.put_back(&mut other);
    assert_eq!(other, before);
}

/// `ron` writes these too: what it can read is what we write.
#[test]
fn what_may_be_missing_is_written_as_ron_does() {
    fn check<T: Data + std::fmt::Debug + PartialEq>(value: Option<T>, ron: String) {
        let ty = Type::new(
            "Any",
            vec![Field::new("a", Option::<T>::kind(), Value::None)],
        );
        let text = write(&ty, &Value::Struct(vec![("a".into(), value.to_value())]));
        assert_eq!(text, format!("(\n    a: {ron},\n)"));
        let read = read(&ty, &text);
        let read = read.field("a").expect("a field");
        assert_eq!(
            Option::<T>::from_value(read, &mut Kept::default()),
            Some(value)
        );
    }
    let ron = |value: &dyn std::fmt::Debug| format!("{value:?}");
    check(Some(3.0f32), ron(&Some(3.0f32)));
    check(Some(7i32), ron(&Some(7)));
    check(Some(true), ron(&Some(true)));
    check(Some("a".to_string()), ron(&Some("a")));
    check(None::<f32>, ron(&None::<f32>));
    check(Some(glam::Vec2::ONE), "Some((1.0, 1.0))".into());
}

/// `Some(None)` is no `None`: it is kept as it is.
#[test]
fn what_may_be_missing_and_is_wrong_is_kept() {
    let ty = Type::new(
        "Any",
        vec![Field::new("a", Option::<f32>::kind(), Value::None)],
    );
    let a = |text: &str| read(&ty, &format!("(a: {text})")).field("a").cloned();
    assert_eq!(a("None"), Some(Value::None));
    assert_eq!(a("Some(2.0)"), Some(Value::F32(2.0)));
    assert_eq!(a("2.0"), Some(Value::F32(2.0)));
    for wrong in ["Some(None)", "Some(Some(2.0))", "Some(\"a\")", "Some()"] {
        assert_eq!(a(wrong), Some(Value::Raw(wrong.into())));
    }
}

#[test]
fn a_tag_that_is_no_name_is_written_in_quotes() {
    #[derive(Debug, Schema)]
    #[schema(tag = "case name")]
    enum Mode {
        Moving { speed: f32 },
    }
    let ty = Type::new("Any", vec![Field::new("a", Mode::kind(), Value::None)]);
    let value = Value::Struct(vec![("a".into(), Mode::Moving { speed: 1.0 }.to_value())]);
    assert_eq!(read(&ty, &write(&ty, &value)), value);
}

#[test]
#[should_panic(expected = "an Option in an Option")]
fn an_option_in_an_option_is_refused() {
    Option::<Option<f32>>::kind();
}

#[test]
fn a_choice_starts_with_the_case_that_rust_starts_with() {
    #[derive(Debug, Default, Schema)]
    enum Mode {
        Idle,
        #[default]
        Walking,
    }
    let new = Mode::default().to_value();
    assert_eq!(Mode::describe().default_value(), new);
    assert_ne!(Mode::Idle.to_value(), new);

    /// Its `Default` is written by hand, which the macro cannot see.
    #[derive(Debug, Schema)]
    #[allow(dead_code)]
    enum Other {
        Idle,
        #[schema(default)]
        Running {
            #[schema(default = 2.0)]
            speed: f32,
        },
    }
    let new = Other::Running { speed: 2.0 }.to_value();
    assert_eq!(Other::describe().default_value(), new);
}

/// One that is no number is not given to the program, and not lost.
#[derive(Debug, Clone, PartialEq, Schema)]
#[schema(fits = is_number)]
enum Setting {
    Number { value: f32 },
    Name { value: String },
}

fn is_number(setting: &Setting) -> bool {
    !matches!(setting, Setting::Number { value } if value.is_nan())
}

#[test]
fn a_value_that_the_type_refuses_is_kept_whole() {
    #[derive(Debug, Default, Schema)]
    struct Settings {
        all: BTreeMap<String, Setting>,
    }
    let text = "(\n    all: {\n        \"a\": (\n            type: \"Number\",\n            value: NaN,\n            note: Old,\n        ),\n    },\n)";
    let ty = Settings::describe();
    let mut kept = Kept::default();
    let settings = Settings::from_value(&read(ty, text), &mut kept).expect("a struct");
    assert!(settings.all.is_empty());
    let mut value = settings.to_value();
    kept.put_back(&mut value);
    assert_eq!(write(ty, &value), text);
}

#[test]
fn a_part_of_a_value_is_found_and_changed_by_its_path() {
    let field = |key: &'static str| Step::Field(key.into());
    let one = || Value::F32(1.0);
    let choice = Value::Choice("Ball".into(), vec![("radius".into(), one())]);
    let map = [("a".to_string(), Value::List(vec![one(), one()]))].into();
    let start = Value::Struct(vec![
        ("shape".into(), choice),
        ("map".into(), Value::Map(map)),
    ]);

    let radius = [field("shape"), Step::Case("Ball".into()), field("radius")];
    let second = [field("map"), Step::Key("a".into()), Step::Index(1)];
    for path in [&radius, &second] {
        let mut value = start.clone();
        assert_eq!(value.at(path), Some(&one()));
        assert!(value.put(path, Some(Value::F32(2.0))));
        assert_eq!(value.at(path), Some(&Value::F32(2.0)));
        assert!(value.put(path, Some(one())));
        assert_eq!(value, start);
    }

    // A field and an entry can go and come back.
    for path in [&radius[..], &second[..2]] {
        let mut value = start.clone();
        let before = value.at(path).cloned();
        assert!(value.put(path, None));
        assert_eq!(value.at(path), None);
        assert!(value.put(path, before));
        assert_eq!(value, start);
    }

    let nowhere = [
        vec![field("shape"), Step::Case("Box".into()), field("radius")],
        vec![field("shape"), Step::Case("Ball".into())],
        vec![field("none"), field("radius")],
        vec![field("map"), Step::Key("a".into()), Step::Index(2)],
        vec![field("map"), Step::Index(0)],
        vec![field("map"), Step::Key("b".into()), Step::Index(0)],
    ];
    for path in nowhere {
        let mut value = start.clone();
        assert!(!value.put(&path, Some(one())), "{path:?}");
        assert_eq!(value, start);
    }
    let mut value = start.clone();
    assert!(!value.put(&second, None), "an item stays");
    assert_eq!(value, start);
}

#[test]
fn the_changes_to_another_value_lead_there() {
    let mut dice = schema::sample::Dice::new(3);
    let ty = Door::describe();
    for _ in 0..300 {
        let (old, new) = (dice.of_type(ty, 0), dice.of_type(ty, 0));
        let mut now = old.clone();
        for Put { path, new } in old.changes_to(&new) {
            assert!(now.change(&path, new), "{path:?}");
        }
        assert_eq!(now, new);
        assert!(new.changes_to(&now).is_empty());
    }

    // As little as there is to say.
    let read = |text| read(ty, text);
    let old = read(r#"(lock: Code(digits: 4, code: "a"), notes: {"a": (text: "x")}, later: 1)"#);
    let paths = |text| {
        let changes = old.changes_to(&read(text)).into_iter();
        changes
            .map(|put| (put.path, put.new != New::Nothing))
            .collect::<Vec<_>>()
    };
    let field = |key: &'static str| Step::Field(key.into());
    let code = vec![field("lock"), Step::Case("Code".into()), field("code")];
    let new = r#"(lock: Code(digits: 4, code: "b"), notes: {"a": (text: "x")}, later: 1)"#;
    assert_eq!(paths(new), [(code, true)]);
    let gone = vec![field("notes"), Step::Key("a".into())];
    let new = r#"(lock: Closed, notes: {}, later: 1)"#;
    assert_eq!(paths(new), [(vec![field("lock")], true), (gone, false)]);
    let new = r#"(lock: Code(digits: 4, code: "a"), notes: {"a": (text: "x")})"#;
    assert_eq!(paths(new), [(vec![field("later")], false)]);
}
