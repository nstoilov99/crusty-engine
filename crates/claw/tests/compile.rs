//! What a script author sees: programs that work, and the message and line
//! for every kind that does not. Generated Rust goes through the real `rustc`.

use claw::{compile, Ty};

const DOOR: &str = include_str!("../../../content/scripts/Door.claw");

/// Build `source` with rustc, or fail with what it said.
fn rustc(name: &str, source: &str, extra: &[&str]) {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (rs, out) = (dir.join(format!("{name}.rs")), dir.join(name));
    std::fs::write(&rs, source).unwrap();
    let r = std::process::Command::new("rustc")
        .args(["--edition=2021", "--crate-type=cdylib"])
        .args(extra)
        .arg("-o")
        .args([&out, &rs])
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&r.stderr)
    );
}

fn in_update(body: &str) -> String {
    format!("component T {{\nfloat a = 1.0;\nint n;\nEntity? e;\nvoid Update(float dt) {{\n{body}\n}}\nvoid Go(int k) {{}}\nint Next() {{ return n; }}\n}}\n[Shared] float Twice(float x) {{ return x * 2; }}\n[Server] float Secret() {{ return 1; }}\n")
}

/// The one error in `body`, as (line within it, message).
fn error_in(body: &str) -> (u32, String) {
    let errors = compile(&in_update(body)).expect_err(body);
    assert_eq!(errors.len(), 1, "{body}: {errors:?}");
    (errors[0].line - 5, errors[0].message.clone())
}

#[test]
fn the_door_compiles_for_the_game_and_the_server() {
    let s = compile(DOOR).unwrap();
    assert_eq!(s.component.as_deref(), Some("Door"));
    assert_eq!(s.nodes[0].name, "Lock");
    assert_eq!(s.nodes[0].params, [("shut".to_string(), Ty::Bool)]);
    assert_eq!(s.edits.len(), 2);
    assert!(s.server.contains("pub fn DoorHeight") && !s.server.contains("State"));
    rustc("door_client", &s.client, &[]);
    rustc(
        "door_server",
        &s.server,
        &["--target=wasm32-unknown-unknown"],
    );
}

#[test]
fn everything_the_language_has_reaches_rustc_intact() {
    let s = compile(include_str!("everything.claw")).unwrap_or_else(|e| panic!("{e:?}"));
    rustc("everything", &s.client, &["-Dwarnings"]);
    rustc(
        "everything_server",
        &s.server,
        &["-Dwarnings", "--target=wasm32-unknown-unknown"],
    );
}

#[test]
fn mistakes_name_their_line_and_the_way_out() {
    for (body, line, says) in [
        ("Speeed = 1;", 1, "there is no `Speeed` here"),
        ("\na = Twise(1);", 2, "did you mean `Twice`?"),
        ("n = 1.5;", 1, "(int)"),
        ("n = 1\na = 2;", 1, "expected `;`"),
        ("Position.W = 1;", 1, "`X`, `Y` and `Z`"),
        ("float d = Distance(e);", 1, "may be empty"),
        ("if (a) {}", 1, "true or false"),
        ("e = null;", 1, "no `null`"),
        ("Go();", 1, "takes 1 value, this gives it 0"),
        ("Secret();", 1, "only runs on the server"),
        ("bool b = e is Entity x;", 1, "directly in the condition"),
        ("a + 1;", 1, "does nothing"),
        ("int dt = 1;", 1, "already exists"),
        ("Self = none;", 1, "cannot be changed"),
        ("break;", 1, "inside a loop"),
        ("Print(\"x);", 1, "never closed"),
        ("n = 99999999999;", 1, "too large"),
        ("a = #;", 1, "means nothing"),
        ("a = Next;", 1, "call it with"),
    ] {
        let (l, m) = error_in(body);
        assert!(m.contains(says), "{body}: {m}");
        assert_eq!(l, line, "{body}: {m}");
    }
    // Several mistakes are reported together, not one per save.
    let all = compile(&in_update("n = 1.5;\nzzzz = 2;\nint q = zzzz;\nq = 2;")).unwrap_err();
    assert_eq!(
        all.iter().map(|e| e.line - 5).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    let missing = compile("[Shared] int F(bool b) {\nif (b) return 1;\n}").unwrap_err();
    assert!(missing[0].line == 3 && missing[0].message.contains("without returning"));
}

/// No input may crash the compiler: it runs inside the editor.
#[test]
fn damaged_source_is_an_error_and_never_a_panic() {
    let deep = format!("[Shared] int F() {{ return {}1; }}", "(".repeat(50_000));
    assert!(compile(&deep).is_err());
    for link in ["1+", "- "] {
        let long = format!("[Shared] int F() {{ return {}1; }}", link.repeat(50_000));
        assert!(compile(&long).is_err());
    }
    let calls = format!("[Shared] int F() {{ return F{}; }}", "()".repeat(50_000));
    assert!(compile(&calls).is_err());
    let elses = format!(
        "[Shared] void F() {{ {} }}",
        "if (true) {} else ".repeat(50_000)
    );
    assert!(compile(&elses).is_err());
    let chars: Vec<char> = DOOR.chars().collect();
    for cut in 0..chars.len() {
        let _ = compile(&chars[..cut].iter().collect::<String>());
        let mut holed = chars.clone();
        holed.remove(cut);
        let _ = compile(&holed.iter().collect::<String>());
    }
}
