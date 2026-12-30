//! The reader against `ron`, which reads the same files.

use std::path::{Path, PathBuf};

use schema::{Is, Node};

/// What `ron` makes of a text, for a comparison.
fn as_ron(node: &Node) -> ron::Value {
    use ron::Value as Ron;
    match &node.is {
        Is::Number => ron::from_str(node.text).expect("a number"),
        Is::Text(text) => Ron::String(text.to_string()),
        Is::Name("true") => Ron::Bool(true),
        Is::Name("false") => Ron::Bool(false),
        Is::Name("None") => Ron::Option(None),
        Is::Name("inf" | "NaN") => ron::from_str(node.text).expect("a number"),
        Is::Name(_) => Ron::Unit,
        Is::Fields { fields, .. } => Ron::Map(
            fields
                .iter()
                .map(|(key, value)| (Ron::String(key.to_string()), as_ron(value)))
                .collect(),
        ),
        Is::Items {
            name: Some("Some"),
            items,
        } => Ron::Option(Some(as_ron(&items[0]).into())),
        Is::Items { items, .. } if items.is_empty() && node.text.ends_with(')') => Ron::Unit,
        Is::Items { items, .. } => Ron::Seq(items.iter().map(as_ron).collect()),
        Is::Other => ron::from_str(node.text).expect("a value"),
    }
}

fn files(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).expect("a folder") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            files(&path, found);
        } else {
            found.push(path);
        }
    }
}

#[test]
fn every_file_of_the_project_reads_as_with_ron() {
    let mut found = Vec::new();
    files(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"),
        &mut found,
    );
    let mut read = 0;
    for path in found {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(ron) = ron::from_str::<ron::Value>(&text) else {
            continue;
        };
        let node = Node::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        // `ron` has no NaN that is equal to itself.
        assert_eq!(
            format!("{:?}", as_ron(&node)),
            format!("{ron:?}"),
            "{}",
            path.display()
        );
        read += 1;
    }
    assert!(read > 40, "{read} files");
}

#[test]
fn odd_texts_read_as_with_ron() {
    let texts = [
        "1",
        "-1",
        "+1",
        "0x1F",
        "0b101",
        "0o17",
        "1_000",
        "-0",
        "18446744073709551615",
        "1.",
        ".5",
        "1e3",
        "1.5E-3",
        "-1e+3",
        "inf",
        "-inf",
        "NaN",
        "-NaN",
        "true",
        "None",
        "Some(1)",
        "Some(None)",
        "()",
        "(1,)",
        "[1, 2, 3,]",
        "[]",
        "{}",
        "{\"a\": 1, \"b\": {1: 2}}",
        "Name",
        "Name (1, 2)",
        "Name(a: 1)",
        "(a: 1, b: (c: [(), ()]))",
        "(r#type: 1, r#a-b: 2)",
        "'a'",
        r"'\''",
        r"'\n'",
        "'é'",
        r#""a\"b\\c\n\r\t\0\x41\u{1F980}é""#,
        "\"line\nbreak\"",
        r##"r"a\b""##,
        r###"r#"a"b"#"###,
        r#""""#,
        "/* a /* b */ c */ 1 // end",
        "// only\n1",
        "\t\r\n 1 ",
        "#![enable(implicit_some)] 1",
        "#![enable(implicit_some, unwrap_newtypes)]\n(a: 1)",
        "(a: /* x */ 1 /* y */, /* z */)",
        "(true, false)",
        "rest",
    ];
    for text in texts {
        let ron: ron::Value = ron::from_str(text).unwrap_or_else(|e| panic!("ron: {e}: {text}"));
        let node = Node::parse(text).unwrap_or_else(|e| panic!("{e}: {text}"));
        assert_eq!(format!("{:?}", as_ron(&node)), format!("{ron:?}"), "{text}");
    }
    let wrong = [
        "",
        " ",
        "(",
        "(1",
        "(a: 1",
        "(a: )",
        "(a 1)",
        "(a: 1 b: 2)",
        "[1 2]",
        "{1}",
        "{1: }",
        "\"a",
        "\"\\q\"",
        "\"\\u{110000}\"",
        "'ab'",
        "'a",
        "/* a",
        "r#\"a\"",
        "1 2",
        "1a",
        "0x",
        "0xG",
        "1__.5",
        "-",
        "+-1",
        "--1",
        "@",
        "(a: 1,, b: 2)",
        "#![enable(magic)] 1",
        "#![enable] 1",
        "1.2.3",
        "Some(",
        "é",
        "\"\\x4",
        "\"\\x+1\"",
        "\"\\u{+1}\"",
        "\"\\u{0000041}\"",
    ];
    for text in wrong {
        assert!(
            ron::from_str::<ron::Value>(text).is_err(),
            "ron reads {text}"
        );
        assert!(Node::parse(text).is_err(), "{text}");
    }
}

/// `as_ron` lets `ron` read the numbers. Here we do.
#[test]
fn numbers_are_those_of_ron() {
    let texts = [
        "1",
        "-1",
        "+1",
        "1_0",
        "-1_000",
        "0x1F",
        "-0x1F",
        "0b1_01",
        "0o17",
        "-0",
        "0",
        "-0.0",
        "1.",
        ".5",
        "+.5",
        "1e3",
        "1.5E-3",
        "-1e+3",
        "16777217",
        "4294967295",
        "0.1",
        "1e-46",
        "3.4028235e38",
        "inf",
        "-inf",
    ];
    for text in texts {
        let ron = match ron::from_str(text) {
            Ok(ron::Value::Number(number)) => number.into_f64() as f32,
            other => panic!("{text}: {other:?}"),
        };
        let node = Node::parse(text).expect("a number");
        let read = node.as_f32().unwrap_or_else(|| panic!("{text}"));
        assert_eq!(read.to_bits(), ron.to_bits(), "{text}: {read}, {ron}");
    }
    // `ron` makes it `inf`, and a file that is saved would have that.
    for text in ["1e39", "-1e39", &"9".repeat(60)] {
        assert_eq!(Node::parse(text).expect("a number").as_f32(), None);
    }
    // `ron` goes through an `f64`, and loses this one when it reads what it wrote.
    let number = 7.038531e-26f32;
    let text = format!("{number}");
    assert_ne!(text.parse::<f64>().expect("a number") as f32, number);
    assert_eq!(Node::parse(&text).expect("a number").as_f32(), Some(number));
}

/// Long ones are checked in another way than short ones.
#[test]
fn a_key_is_there_once_in_a_map_of_any_length() {
    for count in [1, 2, 31, 32, 33, 34, 5000] {
        let all: String = (0..count).map(|i| format!("\"k{i}\": 1, ")).collect();
        assert!(Node::parse(&format!("{{{all}}}")).is_ok(), "{count}");
        for twice in [0, count / 2, count - 1] {
            let text = format!("{{{all}\"k{twice}\": 1}}");
            let error = Node::parse(&text).expect_err("twice").to_string();
            assert!(
                error.contains(&format!("'k{twice}' is there twice")),
                "{error}"
            );
        }
    }
}

#[test]
fn an_error_says_where() {
    let at = |text: &str| Node::parse(text).expect_err("an error").to_string();
    assert_eq!(
        at("(\n  a: 1,\n  é: 2)"),
        "line 3, column 3: expected a name"
    );
    assert_eq!(
        at("(a: 1,\n b: [1, 2, @])"),
        "line 2, column 12: expected a value"
    );
    assert_eq!(at("(a: 1, a: 2)"), "line 1, column 8: 'a' is there twice");
    assert_eq!(
        at("{\"é\": 1, \"é\": 2}"),
        "line 1, column 10: 'é' is there twice"
    );
    assert_eq!(
        at("(a: 1 b: 2)"),
        "line 1, column 7: expected ',', found 'b'"
    );
    let deep = "[".repeat(100_000);
    assert!(
        at(&deep).contains("too many"),
        "and no overflow of the stack"
    );
}

/// Whatever is in it, there is an answer and no panic.
#[test]
fn a_broken_file_is_an_error() {
    let text =
        r#"(a: "x\u{e9}\n", b: [1.5, -0x1F, 'c'], /* d */ c: {"k": Some(r"é")}, d: Name(z: ()))"#;
    assert!(Node::parse(text).is_ok());
    let odd = [
        "", "\"", "\\", "(", ")", "é", "'", "/*", "#", "r", "u{", "0x", "-", "\0",
    ];
    for at in (0..text.len()).filter(|&at| text.is_char_boundary(at)) {
        for odd in odd {
            let (before, after) = text.split_at(at);
            let _ = Node::parse(&format!("{before}{odd}"));
            let _ = Node::parse(&format!("{before}{odd}{after}"));
        }
    }
}
