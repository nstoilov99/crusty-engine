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

#[test]
fn paint_is_saved_without_the_scene_and_is_there_again() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = grey_hills("paint-save");
    // As if somebody else had changed the file since: the editor would write it otherwise.
    let scene = format!("// By hand.\n{}", content(&dir, SCENE));
    std::fs::write(dir.join("content").join(SCENE), &scene).expect("writable");
    let before = on_disk(&dir);
    let steps = [
        &PAINT[..],
        // With one material there is nothing to paint.
        &[STROKE, SAVED, AWAY, r#"Capture("grey")"#],
        &add_red(),
        &[STROKE, AWAY, UNSAVED, r#"Capture("red")"#, SAVE, SAVED],
    ];
    run(&dir, &steps.concat());
    let [grey, red] = ["grey", "red"].map(|name| view(&dir, name));
    assert!(grey != red, "no paint");
    assert_eq!(content(&dir, SCENE), scene, "the scene was written");
    assert_eq!(on_disk(&dir), before);
    let list = content(&dir, "world/hills.paint.ron");
    assert!(list.contains("grey.material") && list.contains("red.material"));
    for x in SECTORS {
        assert!(exists(&dir, &format!("paint/hills/{x}_0.weights")), "{x}");
    }

    std::fs::remove_dir_all(dir.join("captures")).expect("captured");
    run(&dir, &[&PAINT[..], &[AWAY, r#"Capture("again")"#]].concat());
    assert!(view(&dir, "again") == red, "the files have something else");
}

/// The first list has the material of all sectors, as it is in their files at that moment.
#[test]
fn the_first_list_is_refused_if_a_sector_has_another_material_by_then() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = grey_hills("paint-first");
    let file = dir.join("content").join(heights(SECTORS[0]));
    std::fs::remove_file(&file).expect("writable");
    let steps = [
        &PAINT[..],
        &add_red(),
        &["MouseDown(Left)", AWAY, "MouseUp(Left)", UNSAVED, SAVE],
    ];
    run(&dir, &[&steps.concat()[..], &[UNSAVED]].concat());
    assert!(!exists(&dir, "world/hills.paint.ron"));
}
