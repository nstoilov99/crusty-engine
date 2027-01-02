//! Unsaved work after an editor that did not get to close itself, on the built binary. A run
//! without a window that reaches its last frame is one: nothing that belongs to a close is done.
//!
//! Needs a Vulkan device, like `headless.rs`.
#![cfg(feature = "editor")]

mod common;

use common::project::{content, editor, project};
use common::{stderr, vulkan_support};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Output;

const RESTORE: &str = r#"Click(widget: "Restore Unsaved Work?/Restore")"#;
const NOT_ASKED: &str = r#"AssertWidget(widget: "Restore Unsaved Work?/Restore", exists: false)"#;
const ALL: &str = r#"Tap(key: KeyA, with: [ControlLeft])"#;
const ENTER: &str = r#"Tap(key: Enter)"#;
const DUPLICATE_THE_DUCK: [&str; 3] = [
    r#"Click(widget: "dock/hierarchy/entities/Duck")"#,
    r#"Click(widget: "menu/Edit")"#,
    r#"Click(widget: "menu/Edit/Duplicate")"#,
];

/// Copies unsaved work in each frame.
fn run(project: &Path, steps: &[&str]) -> Output {
    let mut editor = editor(project, steps);
    let output = editor.args(["--autosave", "0"]).output();
    let output = output.expect("the client starts");
    assert!(output.status.success(), "{}", stderr(&output));
    output
}

fn files_in(folder: &Path, path: &str, files: &mut BTreeMap<String, Vec<u8>>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = format!("{path}{}", entry.file_name().to_string_lossy());
        if entry.path().is_dir() {
            files_in(&entry.path(), &format!("{name}/"), files);
        } else {
            files.insert(name, std::fs::read(entry.path()).expect("readable"));
        }
    }
}

/// What the only folder of copies has.
fn copies(project: &Path) -> BTreeMap<String, String> {
    let folders = std::fs::read_dir(project.join(".autosave"));
    let folders: Vec<PathBuf> = folders
        .into_iter()
        .flatten()
        .flatten()
        .map(|it| it.path())
        .collect();
    assert!(folders.len() <= 1, "{folders:?}");
    let mut files = BTreeMap::new();
    for folder in &folders {
        files_in(folder, "", &mut files);
    }
    files.remove("lock");
    let files = files.into_iter().map(|(place, text)| {
        // The tab can have another number.
        let place = match place.starts_with("new/") {
            true => "new".to_string(),
            false => place,
        };
        (place, String::from_utf8(text).expect("a text"))
    });
    files.collect()
}

/// The files that a save writes.
fn originals(project: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    files_in(&project.join("content"), "content/", &mut files);
    files_in(project, "", &mut files);
    files.retain(|path, _| path.starts_with("content/") || path == "project.ron");
    files
}

/// From the scene: beside the documents Assets is hidden.
fn open(file: &str) -> [String; 5] {
    let (_, name) = file.rsplit_once('/').unwrap_or(("", file));
    let item = file.replace('/', "|");
    [
        r#"Click(widget: "dock/tabs/viewport:0")"#.into(),
        r#"Click(widget: "dock/assets/search")"#.into(),
        ALL.into(),
        format!("Type({name:?})"),
        format!("DoubleClick(widget: \"dock/assets/items/{item}\")"),
    ]
}

#[test]
fn work_of_each_kind_comes_back_after_a_crash() {
    if vulkan_support().is_none() {
        return;
    }
    const FILES: [&str; 6] = [
        "curves/duck_hop.curve",
        "graphs/demo.graph",
        "blendspaces/locomotion.blendspace",
        "data/abilities.table",
        "Defeated.fbx",
        "prefabs/lamp.prefab",
    ];
    let dir = project(
        "autosave-kinds",
        &[&FILES[..], &["Defeated.fbx.import"]].concat(),
    );
    let edits: [&[&str]; 6] = [
        &[r#"Drag(from: Widget("dock/curve:curves|duck_hop.curve/keys/2"), to: At(640, 300))"#],
        &[r#"Drag(from: Widget("dock/graph:graphs|demo.graph/nodes/calc"), to: At(640, 300))"#],
        &[r#"Click(widget: "dock/blendspace:blendspaces|locomotion.blendspace/samples/1/remove")"#],
        &[
            r#"Click(widget: "dock/table:data|abilities.table/rows/heal/mana_cost")"#,
            r#"Type("90")"#,
            ENTER,
        ],
        &[
            r#"Click(widget: "dock/mesh:Defeated.fbx/Materials/Beta_HighLimbsGeoSG3")"#,
            r#"Click(widget: "dock/mesh:Defeated.fbx/Materials/Beta_HighLimbsGeoSG3/None")"#,
        ],
        &[
            r#"Click(widget: "dock/inspector/Transform/Position/x")"#,
            ALL,
            r#"Type("7.5")"#,
            ENTER,
        ],
    ];
    let mut steps: Vec<String> = DUPLICATE_THE_DUCK.map(String::from).into();
    for (file, edit) in FILES.iter().zip(edits) {
        steps.extend(open(file));
        steps.extend(edit.iter().map(|step| step.to_string()));
    }
    let rest = [
        r#"Click(widget: "dock/new tab")"#,
        r#"Click(widget: "dock/hierarchy/add")"#,
        ENTER,
        r#"Click(widget: "menu/File")"#,
        r#"Click(widget: "menu/File/Project Settings…")"#,
        r#"Click(widget: "Project Settings/categories/World")"#,
        r#"DoubleClick(widget: "Project Settings/Gravity")"#,
        ALL,
        r#"Type("40")"#,
        ENTER,
        r#"Click(widget: "Project Settings/categories/Input")"#,
        r#"Click(widget: "Project Settings/New action")"#,
        r#"Type("fly")"#,
        ENTER,
    ];
    steps.extend(rest.map(String::from));
    let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
    let before = originals(&dir);
    run(&dir, &steps);
    assert!(originals(&dir) == before, "a file of the project changed");
    let first = copies(&dir);
    let places: Vec<&str> = first.keys().map(String::as_str).collect();
    let expected = [
        "content/Defeated.fbx.slots",
        "content/blendspaces/locomotion.blendspace",
        "content/curves/duck_hop.curve",
        "content/data/abilities.table",
        "content/graphs/demo.graph",
        "content/input/default.input",
        "content/prefabs/lamp.prefab",
        "content/scenes/demo.scene",
        "new",
        "project.ron",
    ];
    assert_eq!(places, expected);

    // It crashes again before anything is saved.
    // Project Settings and Input each have a file and count separately.
    let unsaved = format!(
        r#"AssertWidget(widget: "status/unsaved", text: "{} unsaved")"#,
        expected.len()
    );
    run(&dir, &[RESTORE, &unsaved]);
    assert!(originals(&dir) == before, "a file of the project changed");
    for (place, text) in copies(&dir) {
        assert_eq!(first[&place], text, "{place}");
    }
    assert_eq!(copies(&dir).len(), first.len());

    let save = [
        RESTORE,
        r#"Click(widget: "status/unsaved")"#,
        r#"Click(widget: "status/unsaved/Save All")"#,
        ALL,
        r#"Type("new")"#,
        ENTER,
        r#"AssertWidget(widget: "status/unsaved", exists: false)"#,
    ];
    run(&dir, &save);
    for (place, text) in &first {
        let saved = match place.as_str() {
            // Its slots are a part of another file.
            "content/Defeated.fbx.slots" => {
                let import = content(&dir, "Defeated.fbx.import");
                assert!(import.contains(r#"path: """#), "{import}");
                continue;
            }
            // The save gave it a name.
            "new" => {
                let name = |name: &str| format!("name: \"{name}\"");
                let text = text.replacen(&name("Untitled Scene"), &name("new"), 1);
                assert_eq!(content(&dir, "scenes/new.scene"), text);
                continue;
            }
            place => std::fs::read_to_string(dir.join(place)).expect("saved"),
        };
        assert_eq!(&saved, text, "{place}");
    }
    assert_eq!(copies(&dir), BTreeMap::new());
    run(&dir, &[NOT_ASKED]);
}

#[test]
fn animation_markers_come_back_in_their_tab() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("autosave-markers", &["Defeated.fbx", "Defeated.fbx.import"]);
    let steps = [
        r#"RightClick(widget: "dock/assets/items/Defeated.fbx")"#,
        r#"Click(widget: "dock/assets/items/Defeated.fbx/context/Open Animation")"#,
        r#"Click(widget: "dock/clip:Defeated.fbx/Markers/Add Marker")"#,
    ];
    run(&dir, &steps);
    assert!(content(&dir, "Defeated.fbx.import").contains("events: []"));
    let steps = [
        RESTORE,
        r#"AssertWidget(widget: "dock/clip:Defeated.fbx/Markers/markers/1/time")"#,
        r#"Click(widget: "status/unsaved")"#,
        r#"Click(widget: "status/unsaved/Save All")"#,
        r#"AssertWidget(widget: "status/unsaved", exists: false)"#,
    ];
    run(&dir, &steps);
    assert!(!content(&dir, "Defeated.fbx.import").contains("events: []"));
    assert_eq!(copies(&dir), BTreeMap::new());
}

/// A cell takes its text when the user leaves it, which can be long after.
#[test]
fn a_cell_that_is_still_open_has_its_text_in_the_copy() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("autosave-cell", &["data/abilities.table"]);
    let mut steps = open("data/abilities.table").to_vec();
    steps.push(r#"Click(widget: "dock/table:data|abilities.table/rows/heal/mana_cost")"#.into());
    steps.push(r#"Type("91")"#.into());
    let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
    run(&dir, &steps);
    let copy = &copies(&dir)["content/data/abilities.table"];
    assert!(copy.contains("mana_cost: 91"), "{copy}");
}

/// Two editors on one project crashed.
#[test]
fn the_newer_of_two_copies_is_offered_first() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("autosave-two", &[]);
    run(&dir, &DUPLICATE_THE_DUCK);
    let edited = copies(&dir);
    let root = dir.join(".autosave");
    let own = std::fs::read_dir(&root).expect("copies").next();
    let own = own.expect("a folder").expect("readable").path();
    std::fs::rename(own, root.join("1-1")).expect("nobody has it open");
    let older = root.join("2-2/content/scenes");
    std::fs::create_dir_all(&older).expect("writable");
    let older = older.join("demo.scene");
    std::fs::write(&older, "(name: ").expect("writable");
    let file = std::fs::File::options().write(true).open(&older);
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    let set = file.and_then(|file| file.set_modified(hour_ago));
    set.expect("writable");

    let fine = r#"AssertWidget(widget: "Could Not Restore/OK", exists: false)"#;
    let clear = [
        r#"Click(widget: "menu/File")"#,
        r#"Click(widget: "menu/File/Exit")"#,
        r#"Click(widget: "Save Changes?/Discard")"#,
    ];
    run(&dir, &[&[RESTORE, fine][..], &clear].concat());
    assert!(older.exists(), "nobody was asked about it");
    assert_eq!(edited.len(), 1);
    let delete = r#"Click(widget: "Restore Unsaved Work?/Delete Copies")"#;
    run(&dir, &[delete]);
    assert_eq!(copies(&dir), BTreeMap::new());
}

/// While the game runs, its world is not what the user made.
#[test]
fn the_copy_in_play_is_the_scene_from_before() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("autosave-play", &[]);
    run(&dir, &DUPLICATE_THE_DUCK);
    let edited = copies(&dir);
    assert_eq!(edited.len(), 1);
    let unsaved = r#"AssertWidget(widget: "status/unsaved", text: "Demo Scene unsaved")"#;
    run(
        &dir,
        &[
            RESTORE,
            unsaved,
            r#"Click(widget: "toolbar/play")"#,
            unsaved,
        ],
    );
    assert_eq!(copies(&dir), edited);
}

#[test]
fn the_user_can_wait_with_it_or_delete_it() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("autosave-answers", &[]);
    let answer = |button: &str| {
        let click = format!("Click(widget: \"Restore Unsaved Work?/{button}\")");
        let clean = r#"AssertWidget(widget: "status/unsaved", exists: false)"#;
        run(&dir, &[&click, clean]);
        copies(&dir).len()
    };
    run(&dir, &DUPLICATE_THE_DUCK);
    assert_eq!(answer("Later"), 1);
    assert_eq!(answer("Delete Copies"), 0);
    run(&dir, &[NOT_ASKED]);

    // What the user did not want to save is not offered.
    let discard = [
        r#"Click(widget: "menu/File")"#,
        r#"Click(widget: "menu/File/Exit")"#,
        r#"Click(widget: "Save Changes?/Discard")"#,
    ];
    run(&dir, &[&DUPLICATE_THE_DUCK[..], &discard].concat());
    assert_eq!(copies(&dir).len(), 0);
}

/// One that cannot be opened is told, and stays.
#[test]
fn a_copy_that_cannot_be_opened_stays() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("autosave-broken", &[]);
    let folder = dir.join(".autosave/1-1/content/scenes");
    std::fs::create_dir_all(&folder).expect("writable");
    std::fs::write(folder.join("demo.scene"), "(name: ").expect("writable");
    let told = r#"Click(widget: "Could Not Restore/OK")"#;
    let there = r#"AssertWidget(widget: "dock/hierarchy/entities/Duck")"#;
    run(&dir, &[RESTORE, told, there]);
    assert_eq!(copies(&dir).len(), 1);
}
