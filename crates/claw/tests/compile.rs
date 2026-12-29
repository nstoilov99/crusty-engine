//! What a script author sees: programs that work, and the message and line
//! for every kind that does not. Generated Rust goes through the real `rustc`.

use claw::{compile, Ty};

const DOOR: &str = include_str!("../../../content/scripts/Door.claw");

const LIB: &str = "--crate-type=cdylib";

/// Build `source` with rustc, or fail with what it said.
fn rustc(name: &str, source: &str, extra: &[&str]) -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (rs, out) = (dir.join(format!("{name}.rs")), dir.join(name));
    std::fs::write(&rs, source).unwrap();
    let r = std::process::Command::new("rustc")
        .arg("--edition=2021")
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
    out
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
    assert!(s.server.contains("pub fn DoorHeight(") && !s.server.contains("State"));
    rustc("door_client", &s.client, &[LIB]);
    rustc(
        "door_server",
        &s.server,
        &[LIB, "--target=wasm32-unknown-unknown"],
    );
}

#[test]
fn everything_the_language_has_reaches_rustc_intact() {
    let s = compile(include_str!("everything.claw")).unwrap_or_else(|e| panic!("{e:?}"));
    rustc("everything", &s.client, &[LIB, "-Dwarnings"]);
    rustc(
        "everything_server",
        &s.server,
        &[LIB, "-Dwarnings", "--target=wasm32-unknown-unknown"],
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
        ("n = 2147483648;", 1, "too large"),
        ("int none = 1;", 1, "already taken"),
        ("a = #;", 1, "means nothing"),
        ("a = Next;", 1, "call it with"),
    ] {
        let (l, m) = error_in(body);
        assert!(m.contains(says), "{body}: {m}");
        assert_eq!(l, line, "{body}: {m}");
    }
    for (body, line, says) in [
        ("switch (n) { case 1: break; }", 1, "use `if`"),
        ("foreach (var x in y) {}", 1, "there are no lists yet"),
        ("const float s = 5;", 1, "leave it out"),
        ("\nPosition = new Vec3(1, 2, 3);", 2, "leave it out"),
        ("Position = Vector3(1, 2, 3);", 1, "it is `Vec3` here"),
        ("var i = n++;", 1, "a line of its own"),
        ("++n;", 1, "a line of its own"),
        ("if (n++ == 0) {}", 1, "a line of its own"),
        ("transform.position.y += dt;", 1, "`Position`"),
        ("Debug.Log(\"hi\");", 1, "`Print("),
        ("a = Mathf.Sqrt(2);", 1, "no prefix"),
        ("a = Time.deltaTime;", 1, "`dt`"),
        ("string s = \"hi\";", 1, "in a `var`"),
        ("var s = \"a\"; s += \"b\";", 1, "put text together"),
        ("Print(n);", 1, "$\"{value}\""),
        ("a = Position.Length;", 1, "`Length()`"),
        ("a = Position.Length(2);", 1, "takes 0 values"),
        ("var? q = e;", 1, "`Entity? q"),
        (
            "Position = Vec3(1,\ntrue, 2);",
            2,
            "this needs a float, not a bool",
        ),
        ("throw e;", 1, "`Fail("),
    ] {
        let (l, m) = error_in(body);
        assert!(m.contains(says), "{body}: {m}");
        assert_eq!(l, line, "{body}: {m}");
    }
    for (source, line, says) in [
        ("using UnityEngine;", 1, "nothing has to be imported"),
        ("\npublic class T : MonoBehaviour {}", 2, "component Name"),
        (
            "component T {\nprivate void Start() {}\n}",
            2,
            "leave it out",
        ),
        ("component T {\nstring name;\n}", 2, "text only lives"),
        ("component T {\nvoid Start() {}\n", 1, "never closed"),
        (
            "component T {\nvoid Start() {\nPrint(\"a\");\n",
            2,
            "never closed",
        ),
        ("component T {\n[Edit]\nvoid F() {}\n}", 2, "marks a field"),
        (
            "component T {\n[Nod]\nvoid F() {}\n}",
            2,
            "did you mean `Node`?",
        ),
        (
            "component T {\nvoid F(int a,\ntext b) {}\n}",
            3,
            "no type `text`",
        ),
        ("[Shared] int F() {\nreturn 1.2;\n}", 2, "(int)"),
        ("[Server, Shared] int F() { return 1; }", 1, "choose one of"),
        (
            "[Shared]\n[Server] int F() { return 1; }",
            2,
            "choose one of",
        ),
        (
            "[Client] [Server] int F() { return 1; }",
            1,
            "choose one of",
        ),
    ] {
        let errors = compile(source).expect_err(source);
        assert_eq!(errors.len(), 1, "{source}: {errors:?}");
        assert!(errors[0].message.contains(says), "{source}: {errors:?}");
        assert_eq!(errors[0].line, line, "{source}: {errors:?}");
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

#[test]
fn names_the_language_uses_are_refused() {
    for source in [
        "int while() { return 1; }",
        "[Server] int match() { return 1; }",
        "component T { Vec3 Position; }",
        "component T { int none; }",
    ] {
        let e = compile(source).expect_err(source);
        assert!(e[0].message.contains("already taken"), "{source}: {e:?}");
    }
}

/// Runs what comes out, so that an answer that is wrong but builds shows.
#[test]
fn functions_compute_what_they_say() {
    let mut source = String::new();
    let mut checks = String::new();
    for (i, (ty, code, rust)) in [
        ("int", "return 2 + 3 * 4 - 1;", "13"),
        ("int", "return 7 / -2 * 2;", "-6"),
        ("int", "return -7 % 4;", "-3"),
        ("int", "return -2147483648 - 1;", "i32::MAX"),
        ("int", "return Abs(-2) + Min(3, -5);", "-3"),
        ("int", "int a = 1; a -= 2 - 3; return a;", "2"),
        ("float", "return 7 / 2 + 1 / 2.0;", "3.5"),
        ("float", "return 10 - 4 - 3.0;", "3.0"),
        ("float", "return -Clamp(5, 0, 2.5) * 2;", "-5.0"),
        ("float", "return (float)(int)2.9;", "2.0"),
        ("float", "Vec3 v = Vec3(3, 0, 4); v.X *= 2; v -= Vec3(6, 0, 0); return (v / 2).Length();", "2.0"),
        ("bool", "return !false && 1 < 2 == true || Fail2();", "true"),
        ("int", "int n = 0; for (int i = 0; i < 9; i++) { if (i % 2 == 0) continue; if (i > 6) break; n += i; } return n;", "9"),
        ("int", "int n = 5; while (n > 1) n = n / 2; return n;", "1"),
    ]
    .iter()
    .enumerate()
    {
        source += &format!("[Shared] {ty} T{i}() {{ {code} }}\n");
        checks += &format!("assert_eq!(s::T{i}(), {rust}, \"{{}}\", {code:?});\n");
    }
    source += "[Shared] bool Fail2() { Fail(\"not lazy\"); return true; }\n";
    let script = compile(&source).unwrap_or_else(|e| panic!("{e:?}"));
    let program = format!("mod s {{\n{}}}\nfn main() {{\n{checks}}}", script.server);
    let exe = rustc("compute", &program, &["-Awarnings"]);
    assert!(std::process::Command::new(exe).status().unwrap().success());
}

#[test]
fn files_and_text_look_as_editors_write_them() {
    let s = compile("\u{feff}component T { void Start() { Print($\"{{ {1} }}\"); } }\r\n").unwrap();
    assert!(s.client.contains(r#"format!("{{ {} }}""#), "{}", s.client);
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
    // Long and deep at once: each alone is within its limit.
    let mut both = "1".to_string();
    for _ in 0..90 {
        both = format!("({both}{})", "+1".repeat(190));
    }
    assert!(compile(&format!("[Shared] int F() {{ return {both}; }}")).is_err());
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

/// Within one step of an `f32`, and the same on every machine.
#[test]
fn sines_are_right() {
    use claw::rt_core::{cos, sin, FAR};
    let near = |a: f32, right: f64| {
        let step = f32::from_bits((right as f32).abs().to_bits() + 1) - (right as f32).abs();
        assert!(
            (f64::from(a) - right).abs() <= f64::from(step),
            "{a} {right}"
        );
    };
    let mut print = 0u32;
    for bits in (0..FAR.to_bits()).step_by(997) {
        for a in [f32::from_bits(bits), -f32::from_bits(bits)] {
            let (sine, cosine) = (sin(a), cos(a));
            near(sine, f64::from(a).sin());
            near(cosine, f64::from(a).cos());
            print = print.rotate_left(5) ^ sine.to_bits() ^ cosine.to_bits();
        }
    }
    assert_eq!(print, 830_257_567);
    for far in [FAR, -1e12, 3e38] {
        assert!(sin(far).abs() <= 1.0 && cos(far).abs() <= 1.0);
    }
    assert!(sin(f32::INFINITY).is_nan() && cos(f32::NAN).is_nan());
}

/// Eight entities at a time or one after the other: the same bits, the same
/// messages, the same entities marked as moved. Also between rows of another
/// script, rows that have stopped, and rows that fail.
#[test]
#[cfg(target_arch = "x86_64")]
fn a_block_leaves_what_its_entities_would_on_their_own() {
    for (name, source) in [
        ("mix", include_str!("blocks/mix.claw")),
        ("sines", include_str!("blocks/sines.claw")),
    ] {
        let s = compile(source).unwrap_or_else(|e| panic!("{e:?}"));
        rustc(name, &s.client, &[LIB, "-Dwarnings"]);
        let done = "block.store(b, i, s);";
        assert!(s.client.contains(done));
        let relaxed = "core::sync::atomic::Ordering::Relaxed";
        let count = format!("{done} BLOCKS_DONE.fetch_add(1, {relaxed});");
        let program = s.client.replace(done, &count) + include_str!("blocks/harness.rs");
        // As exported games are built, where nothing can catch a panic.
        let flags = ["-Awarnings", "-Copt-level=3", "-Cpanic=abort"];
        let program = rustc("blocks", &program, &flags);
        let r = std::process::Command::new(program).output().unwrap();
        let said = String::from_utf8_lossy(&r.stderr);
        assert!(r.status.success(), "{name}: {said}");
        let counts = String::from_utf8_lossy(&r.stdout);
        let (failures, blocks) = counts.trim().split_once(' ').unwrap();
        let blocks: usize = blocks.parse().unwrap();
        assert!(blocks > 10_000, "{name}: only {blocks}");
        assert_eq!(failures != "0", name == "mix", "{name}: {failures} failed");
    }
}

#[test]
#[cfg(target_arch = "x86_64")]
fn only_scripts_that_gain_from_it_run_in_blocks() {
    let blocks = |source: &str| compile(source).unwrap().client.contains("mod blocks {");
    let heavy = "for (int i = 0; i < 9; i++) { a = Sqrt(a) / 2; }";
    let with = |more: &str| blocks(&in_update(&format!("{heavy} {more}")));
    assert!(with(""));
    assert!(!blocks(&in_update("a += dt;")), "too little to do");
    assert!(!blocks(DOOR), "looks at another entity");
    assert!(!with("Print(\"always\");"), "never works");
    assert!(with("if (a > 5) Print(\"rarely\");"));
    assert!(!with("if (e is Entity x) a = 1;"));
    assert!(blocks(&in_update("for (int i = 0; i < n; i++) a += dt;")));
    let once = "for (int i = 0; i < 1; i++) a += dt;";
    assert!(!blocks(&in_update(once)), "one turn is not many");
    let outside = "component T {}\nfloat Update(float x) { return x / x / x / x; }";
    assert!(!blocks(outside), "not the component's");

    assert!(!with(&"a += Sqrt(dt); ".repeat(1000)), "too long to build");
    // Each of them holds the rest, which must not nest without end.
    assert!(with(&"if (a > 5) return;\n".repeat(5000)));
    // Neither must functions that call one another.
    let mut chain = in_update(&format!("{heavy} F0();"));
    for i in 0..5000 {
        chain += &format!("void F{i}() {{ F{}(); }}\n", i + 1);
    }
    assert!(!blocks(&(chain + "void F5000() {}")));
}
