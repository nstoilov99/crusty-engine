//! Whatever the editor writes into a scene goes through a command, so that it can be undone.
//! Panels cannot do anything else: they get a `SceneView`. This finds the places of the rest
//! of the editor that could write past the history.
//!
//! A place that may do so says why, in a comment above it that begins with `Not undone:`. It
//! holds for the statement or the function that follows.

use std::path::{Path, PathBuf};

/// Where the editor is. A new file of the client counts as part of it.
const EDITOR: [&str; 3] = [
    "engine/src/engine/editor",
    "engine/src/engine/plugins",
    "game_client/src",
];

/// Whole files that may write to a world, each with why.
const OTHERS: [(&str, &str); 17] = [
    ("engine/src/engine/editor/commands.rs", UNDO),
    ("engine/src/engine/editor/document.rs", UNDO),
    ("engine/src/engine/editor/instances.rs", UNDO),
    ("engine/src/engine/plugins/rapier", GAME),
    ("engine/src/engine/plugins/graph_scripting.rs", GAME),
    ("game_client/src/anim_bridge.rs", GAME),
    ("game_client/src/asset_resolve.rs", LOADED),
    ("game_client/src/bench.rs", BENCH),
    ("game_client/src/bench_world.rs", BENCH),
    ("game_client/src/game_setup.rs", SETUP),
    ("game_client/src/net.rs", NET),
    ("game_client/src/net_anim_bridge.rs", NET),
    ("game_client/src/replication.rs", NET),
    ("game_client/src/standalone.rs", GAME),
    ("game_client/src/systems", GAME),
    ("game_client/src/world_population.rs", LOADED),
    ("game_client/src/world_setup.rs", SETUP),
];
const UNDO: &str = "the undo history writes here";
const SETUP: &str = "it registers what runs, before there is something to edit";
const GAME: &str = "systems of the running game";
const LOADED: &str = "it gives objects what their file or their asset says";
const BENCH: &str = "a world for measurements, which nobody edits";
const NET: &str = "it shows what the server says";

/// `source` with a space for each letter of its comments and texts.
fn code_of(source: &str) -> String {
    let mut code = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(first) = rest.chars().next() {
        let before = code.chars().next_back();
        let in_name = before.is_some_and(|it| it.is_alphanumeric() || it == '_');
        let raw = rest.strip_prefix('r').filter(|_| !in_name);
        let hashes = raw.map_or(0, |raw| raw.len() - raw.trim_start_matches('#').len());
        let length = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            rest.find("*/").map_or(rest.len(), |end| end + 2)
        } else if raw.is_some_and(|raw| raw[hashes..].starts_with('"')) {
            let start = hashes + 2;
            let end = format!("\"{}", "#".repeat(hashes));
            let inside = rest[start..].find(&end);
            inside.map_or(rest.len(), |inside| start + inside + end.len())
        } else if first == '"' {
            end_of_text(rest, '"')
        } else if first == '\'' && is_letter(rest) {
            end_of_text(rest, '\'')
        } else {
            code.push(first);
            rest = &rest[first.len_utf8()..];
            continue;
        };
        let blank = |it: char| if it == '\n' { it } else { ' ' };
        code.extend(rest[..length].chars().map(blank));
        rest = &rest[length..];
    }
    code
}

/// Not a lifetime.
fn is_letter(source: &str) -> bool {
    let mut letters = source.chars().skip(1);
    letters.next() == Some('\\') || letters.next() == Some('\'')
}

fn end_of_text(source: &str, end: char) -> usize {
    let mut is_escaped = false;
    for (at, letter) in source.char_indices().skip(1) {
        match letter {
            _ if is_escaped => is_escaped = false,
            '\\' => is_escaped = true,
            letter if letter == end => return at + letter.len_utf8(),
            _ => {}
        }
    }
    source.len()
}

/// Where the statement or the item ends that begins at line `start`.
fn end_of_item(code: &[&str], start: usize) -> usize {
    let mut depth = 0i32;
    for (at, line) in code.iter().enumerate().skip(start) {
        for letter in line.chars() {
            match letter {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                _ => {}
            }
            let ends = matches!(letter, ';' | '}') && depth == 0;
            if ends || depth < 0 {
                return at;
            }
        }
    }
    code.len()
}

/// Whether something that can write into a world begins at `code`, which has no spaces.
fn writes(code: &str) -> bool {
    let is_name = |it: char| it.is_alphanumeric() || it == '_';
    if let Some(reference) = code.strip_prefix('&') {
        for world in ["mutWorld", "muthecs::World"] {
            let Some((lifetime, rest)) = reference.split_once(world) else {
                continue;
            };
            let name = lifetime.strip_prefix('\'').unwrap_or(lifetime);
            let is_one = lifetime.is_empty() || (name != lifetime && name.chars().all(is_name));
            if is_one && !rest.starts_with(is_name) {
                return true;
            }
        }
    }
    if ["hecs_mut(", "world_and_resources_mut("]
        .iter()
        .any(|start| code.starts_with(start))
    {
        return true;
    }
    let of_world = ["world.", "game_world."].iter();
    if let Some(rest) = of_world.filter_map(|it| code.strip_prefix(it)).next() {
        let verbs = ["insert", "spawn", "remove", "despawn", "exchange"];
        let more = ["clear(", "take(", "commands(", "get_component_mut"];
        let mut verbs = verbs.iter().chain(&more).chain(&["get_mut_tracked"]);
        return verbs.any(|verb| rest.starts_with(verb));
    }
    let calls = ["get::<", "query::<", "query_mut::<", "query_one::<"];
    let more = ["query_one_mut::<", "query_many_mut::<", "view_mut::<"];
    let mut calls = calls.iter().chain(&more);
    let mut types = calls.by_ref().filter_map(|call| code.strip_prefix(call));
    types.next().is_some_and(|types| {
        let end = types.find(">(").unwrap_or(types.len());
        types[..end].contains("&mut")
    })
}

/// The lines of `source` that write past the history and do not say why.
fn unexplained(source: &str) -> Vec<usize> {
    let code = code_of(source);
    let code: Vec<&str> = code.split('\n').collect();
    let mut explained = vec![false; code.len()];
    for (at, line) in source.lines().enumerate() {
        let line = line.trim_start();
        let is_test = line.starts_with("#[cfg(test)]") || line.starts_with("#[test]");
        let reason = line
            .split_once("Not undone: ")
            .map(|(_, reason)| reason.trim());
        let says_why = line.starts_with("//") && reason.is_some_and(|it| !it.is_empty());
        if is_test || says_why {
            explained[at..=end_of_item(&code, at).min(code.len() - 1)].fill(true);
        }
    }
    // A chain of calls may be on several lines.
    let mut dense = String::new();
    let mut lines = Vec::new();
    for (at, line) in code.iter().enumerate() {
        for word in line.split_whitespace() {
            dense.push_str(word);
            lines.resize(dense.len(), at);
        }
    }
    let starts = dense.char_indices().filter(|&(at, _)| {
        let before = dense[..at].chars().next_back();
        let in_name = before.is_some_and(|it| it.is_alphanumeric() || it == '_');
        !in_name && writes(&dense[at..])
    });
    let mut found: Vec<usize> = starts.map(|(at, _)| lines[at]).collect();
    found.dedup();
    found.retain(|&at| !explained[at]);
    found.into_iter().map(|at| at + 1).collect()
}

fn files_in(folder: &Path, files: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(folder).expect("a folder of the repo");
    for entry in entries {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            files_in(&path, files);
        } else if path.extension().is_some_and(|it| it == "rs") {
            files.push(path);
        }
    }
}

#[test]
fn the_editor_writes_no_scene_past_its_history() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for (other, _) in OTHERS {
        assert!(root.join(other).exists(), "{other} has another name now");
    }
    let mut found = Vec::new();
    for folder in EDITOR {
        let mut files = Vec::new();
        files_in(&root.join(folder), &mut files);
        files.sort();
        assert!(!files.is_empty(), "{folder}");
        for file in files {
            let name = file.strip_prefix(&root).expect("inside");
            if OTHERS.iter().any(|(other, _)| name.starts_with(other)) {
                continue;
            }
            // The tests of a module in a file of their own.
            let stem = name.file_stem().and_then(|stem| stem.to_str());
            if stem.is_some_and(|stem| stem.ends_with("_tests")) {
                continue;
            }
            let source = std::fs::read_to_string(&file).expect("readable");
            let lines = unexplained(&source).into_iter();
            found.extend(lines.map(|line| format!("{}:{line}", name.display())));
        }
    }
    assert!(
        found.is_empty(),
        "These may change the scene without an undo. Use a command (`ChangeCommand`), or say \
         above it why it is none: `// Not undone: …`\n{}",
        found.join("\n")
    );
}

#[test]
fn a_write_is_found_and_a_reason_counts_for_what_follows() {
    for (source, lines) in [
        ("fn f(world: &World) { world.get::<&Name>(e); }", vec![]),
        ("fn f(world: &World) {\n world.get::<&mut Name>(e);\n}", vec![2]),
        ("fn f(world: &mut World) {}", vec![1]),
        ("fn f(world: &mut hecs::World) {}", vec![1]),
        ("fn f(view: &mut WorldView) {}", vec![]),
        ("struct A<'a> {\n world: &'a mut World,\n}", vec![2]),
        ("struct A<'a> {\n world: &'a mut hecs::World,\n}", vec![2]),
        ("struct A<'a> {\n a: &'a mut WorldView,\n b: &'a World,\n}", vec![]),
        ("self.core.game_world.despawn(e);", vec![1]),
        ("game_world.get_component_mut::<Name>(e);", vec![1]),
        ("world.exchange_one::<A, B>(e, b);", vec![1]),
        ("w.view_mut::<&mut A>();", vec![1]),
        ("for x in w.query::<(\n &Name,\n &mut Sky,\n)>().iter() {}", vec![1]),
        ("self.world\n .hecs_mut()\n .insert_one(e, 1);", vec![2]),
        ("self.document().world.insert_one(e, 1);", vec![1]),
        ("// world.get::<&mut Name>(e)", vec![]),
        ("let x = \"&mut World\"; let y = r#\"\"&mut World\"#;", vec![]),
        ("let x = '\"'; w.hecs_mut(); // \"", vec![1]),
        (
            "// Not undone: the runtime.\nw.hecs_mut();\nw.hecs_mut();",
            vec![3],
        ),
        (
            "/// Not undone: the runtime.\nfn f(\n w: &mut World,\n) {\n w.get::<&mut A>(e);\n}\nfn g(w: &mut World) {}",
            vec![7],
        ),
        ("// Not undone: \nw.hecs_mut();", vec![2]),
        ("#[cfg(test)]\nmod tests {\n w.hecs_mut();\n}", vec![]),
    ] {
        assert_eq!(unexplained(source), lines, "{source}");
    }
}
