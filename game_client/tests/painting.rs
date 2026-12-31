//! The paint half of the Landscape mode with the mouse and the keys, on the built editor.
//!
//! Needs a Vulkan device, like `headless.rs`.
#![cfg(feature = "editor")]

mod common;

use common::hills::{heights, hills, on_disk, run, view, SAVE, SAVED, SCENE, SECTORS, UNSAVED};
use common::project::content;
use common::vulkan_support;
use std::path::{Path, PathBuf};

const PAINT: [&str; 2] = [
    r#"Click(widget: "dock/viewport:0/sculpt")"#,
    r#"Click(widget: "dock/inspector/Landscape/Mode/Paint")"#,
];
/// From beside the world over the edge of the two sectors.
const STROKE: &str = "Drag(from: At(480, 420), to: At(800, 420))";
const UNDO: &str = "Tap(key: KeyZ, with: [ControlLeft])";
const LIST: &str = "world/hills.paint.ron";
const AWAY: &str = "MoveTo(At(820, 600))";

/// The ground is grey, and there is a red material that nobody uses.
fn grey_hills(name: &str) -> PathBuf {
    let dir = hills(name);
    let folder = dir.join("content/materials");
    std::fs::create_dir_all(&folder).expect("writable");
    for (name, color) in [
        ("grey", "(0.3, 0.3, 0.3, 1.0)"),
        ("red", "(0.8, 0.0, 0.0, 1.0)"),
    ] {
        let material = format!(
            r#"(name: "{name}", base_color_factor: {color}, metallic_factor: 0.0,
            roughness_factor: 0.9, albedo_texture: "", normal_texture: "",
            metallic_roughness_texture: "", ao_texture: "")"#
        );
        std::fs::write(folder.join(format!("{name}.material")), material).expect("writable");
    }
    for (at, sector) in on_disk(&dir).sectors() {
        let sector = sector.clone().with_material("materials/grey.material");
        let file = dir.join("content").join(heights(at.x));
        std::fs::write(file, sector.to_bytes()).expect("writable");
    }
    dir
}

fn add_red<'a>() -> [&'a str; 4] {
    [
        r#"Click(widget: "dock/inspector/Landscape/Add Material")"#,
        r#"Type("red")"#,
        "Tap(key: Enter)",
        r#"AssertWidget(widget: "dock/inspector/Landscape/Layer 2", text: "red", checked: true)"#,
    ]
}

fn exists(dir: &Path, file: &str) -> bool {
    dir.join("content").join(file).exists()
}

/// A step in which another program writes a file.
fn others_write(dir: &Path, file: &str, bytes: &[u8]) -> String {
    std::fs::write(dir.join("theirs"), bytes).expect("writable");
    format!(r#"Replace(file: "content/{file}", with: "theirs")"#)
}

#[test]
fn paint_is_saved_and_the_objects_stay_as_somebody_else_made_them() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = grey_hills("paint-save");
    let goose = content(&dir, SCENE).replace("\"Duck\"", "\"Goose\"");
    let theirs = others_write(&dir, SCENE, goose.as_bytes());
    let before = on_disk(&dir);
    let steps = [
        &PAINT[..],
        // With one material there is nothing to paint.
        &[STROKE, SAVED, AWAY, r#"Capture("grey")"#],
        &add_red(),
        // Another stroke than the one that was undone, so the history has no way back.
        &[STROKE, UNDO, STROKE, AWAY, UNSAVED, r#"Capture("red")"#],
        &[&theirs, SAVE, SAVED, SAVE, SAVED],
    ];
    run(&dir, &steps.concat());
    let [grey, red] = ["grey", "red"].map(|name| view(&dir, name));
    assert!(grey != red, "no paint");
    assert!(content(&dir, SCENE) == goose, "the scene was written");
    assert_eq!(on_disk(&dir), before);
    let list = content(&dir, LIST);
    assert!(list.contains("grey.material") && list.contains("red.material"));
    for x in SECTORS {
        assert!(exists(&dir, &format!("paint/hills/{x}_0.weights")), "{x}");
    }

    std::fs::remove_dir_all(dir.join("captures")).expect("captured");
    run(&dir, &[&PAINT[..], &[AWAY, r#"Capture("again")"#]].concat());
    assert!(view(&dir, "again") == red, "the files have something else");
}

/// The row of the selected one is the field of its material: Escape leaves it, and another
/// material takes its place, which an undo brings back.
#[test]
fn the_row_of_the_selected_material_replaces_it() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = grey_hills("paint-replace");
    let is = |name: &str| {
        let row = "dock/inspector/Landscape/Layer 1";
        format!(r#"AssertWidget(widget: "{row}", text: "{name}", checked: true)"#)
    };
    let (grey, red) = (is("grey"), is("red"));
    let slot = r#"Click(widget: "dock/inspector/Landscape/Layer 1/Material")"#;
    let one_only = r#"AssertWidget(widget: "dock/inspector/Landscape/Layer 2", exists: false)"#;
    let steps = [
        &PAINT[..],
        &[&grey, slot, r#"Type("red")"#, "Tap(key: Escape)", &grey],
        &[
            "Tap(key: Escape)",
            slot,
            r#"Type("red")"#,
            "Tap(key: Enter)",
        ],
        &[&red, one_only, AWAY, UNDO, &grey, SAVED],
    ];
    run(&dir, &steps.concat());
}

/// Of ground that had paint before: the files are those from before the stroke, byte for byte.
#[test]
fn an_undo_of_what_was_saved_brings_the_files_back() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = grey_hills("paint-undo");
    run(
        &dir,
        &[&PAINT[..], &add_red(), &[STROKE, SAVE, SAVED]].concat(),
    );
    let files = || {
        let ends =
            ["weights", "far"].map(|end| SECTORS.map(|x| format!("paint/hills/{x}_0.{end}")));
        let files = ends.concat().into_iter().chain([LIST.to_string()]);
        let read = |file: String| std::fs::read(dir.join("content").join(&file)).expect(&file);
        files.map(read).collect::<Vec<_>>()
    };
    let before = files();
    let steps = [
        &PAINT[..],
        &[
            r#"Click(widget: "dock/inspector/Landscape/Layer 2")"#,
            "Drag(from: At(480, 520), to: At(800, 520))",
            SAVE,
            SAVED,
            UNDO,
            // So the files have the stroke.
            UNSAVED,
            SAVE,
            SAVED,
        ],
    ];
    run(&dir, &steps.concat());
    assert!(files() == before, "the undo left something in the files");
}

#[test]
fn paint_comes_back_after_a_crash_without_the_objects_of_then() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = grey_hills("paint-crash");
    run(&dir, &[&PAINT[..], &add_red(), &[STROKE, UNSAVED]].concat());
    assert!(!exists(&dir, LIST));
    let goose = content(&dir, SCENE).replace("\"Duck\"", "\"Goose\"");
    std::fs::write(dir.join("content").join(SCENE), &goose).expect("writable");
    let restore = r#"Click(widget: "Restore Unsaved Work?/Restore")"#;
    let there = r#"AssertWidget(widget: "dock/hierarchy/entities/Goose")"#;
    run(&dir, &[restore, there, UNSAVED, SAVE, SAVED, SAVE]);
    assert!(content(&dir, SCENE) == goose, "the scene was written");
    assert!(exists(&dir, "paint/hills/0_0.weights"));
}

/// The first list has the material of all sectors, as it is in their files at that moment.
#[test]
fn the_first_list_is_refused_if_a_sector_has_another_material_by_then() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = grey_hills("paint-first");
    let scene = format!("// By hand.\n{}", content(&dir, SCENE));
    std::fs::write(dir.join("content").join(SCENE), &scene).expect("writable");
    let sector = on_disk(&dir).sector(glam::IVec2::ZERO).cloned();
    let red = sector
        .expect("a sector")
        .with_material("materials/red.material");
    let theirs = others_write(&dir, &heights(0), &red.to_bytes());
    let told = r#"Click(widget: "Could Not Save/OK")"#;
    let steps = [
        &PAINT[..],
        &add_red(),
        &[STROKE, UNSAVED, &theirs, SAVE, told, UNSAVED],
    ];
    run(&dir, &steps.concat());
    assert!(!exists(&dir, LIST));
    assert!(content(&dir, SCENE) == scene, "the scene was written");
}

/// A material goes with its paint, by the bin and by Del: the ground is as if nobody had ever
/// painted with it, an undo brings all of it back, and the world itself is never what Del means.
#[test]
fn a_material_is_removed_with_its_paint_and_comes_back() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = grey_hills("paint-remove");
    let row = "dock/inspector/Landscape/Layer 2";
    let there = format!(r#"AssertWidget(widget: "{row}", text: "red", checked: true)"#);
    let gone = format!(r#"AssertWidget(widget: "{row}", exists: false)"#);
    let bin = format!(r#"Click(widget: "{row}/remove")"#);
    let base = "dock/inspector/Landscape/Layer 1";
    let no_bin = format!(r#"AssertWidget(widget: "{base}/remove", exists: false)"#);
    let to_base = format!(r#"MoveTo(Widget("{base}"))"#);
    let (delete, world) = (
        "Tap(key: Delete)",
        r#"AssertWidget(widget: "dock/inspector/Landscape")"#,
    );
    let steps = [
        &PAINT[..],
        &[AWAY, r#"Capture("grey")"#],
        &add_red(),
        &[STROKE, SAVE, SAVED, AWAY, r#"Capture("red")"#],
        &[&bin, &gone, &no_bin, UNSAVED, AWAY, r#"Capture("without")"#],
        &[UNDO, &there, SAVED, AWAY, r#"Capture("back")"#],
        // The base cannot go, and Del over the list is for the list.
        &[&to_base, delete, &gone, &to_base, delete, world],
        &[SAVE, SAVED, AWAY, r#"Capture("saved")"#],
    ];
    run(&dir, &steps.concat());
    let [grey, red, without, back, saved] =
        ["grey", "red", "without", "back", "saved"].map(|name| view(&dir, name));
    assert!(grey != red, "no paint");
    assert!(without == grey, "some of the paint is left");
    assert!(back == red, "the undo brought something else");
    assert!(saved == grey, "the save changed the ground");
    let list = content(&dir, LIST);
    assert!(list.contains("grey.material") && !list.contains("red.material"));

    std::fs::remove_dir_all(dir.join("captures")).expect("captured");
    run(&dir, &[&PAINT[..], &[AWAY, r#"Capture("again")"#]].concat());
    assert!(view(&dir, "again") == grey, "the files have something else");
}
