//! Scenes with links to prefabs, end to end on the built editor, in a small project of
//! their own.
//!
//! Needs a Vulkan device, like `headless.rs`.
#![cfg(feature = "editor")]

mod common;

use common::project::{content, project, run};
use common::vulkan_support;
use std::path::Path;

const CUBE: &str = "prefabs/graph_cube.prefab";
const SCENE: &str = "scenes/demo.scene";
const SAVE: &str = r#"Tap(key: KeyS, with: [ControlLeft])"#;
const ADD_THE_CUBE: [&str; 3] = [
    r#"Click(widget: "toolbar/add")"#,
    r#"Click(widget: "toolbar/add/Prefab")"#,
    r#"Click(widget: "toolbar/add/Prefab/prefabs|graph_cube.prefab")"#,
];

/// How often `text` is in the scene's file.
fn count(project: &Path, text: &str) -> usize {
    content(project, SCENE).matches(text).count()
}

#[test]
fn a_placed_prefab_is_saved_as_a_link_and_what_is_different() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("prefab-link", &[CUBE]);
    let field = "dock/inspector/Transform/Scale/x";
    let click = format!(r#"Click(widget: "{field}")"#);
    let steps = [
        &ADD_THE_CUBE[..],
        &[SAVE],
        &[
            &click,
            r#"Tap(key: KeyA, with: [ControlLeft])"#,
            r#"Type("0.25")"#,
            r#"Tap(key: Enter)"#,
            SAVE,
        ],
    ];
    run(&dir, &steps[..2].concat());
    assert_eq!(count(&dir, "prefab: \"prefabs/graph_cube.prefab\""), 1);
    assert_eq!(count(&dir, "__primitive__/Cube"), 0);
    assert_eq!(count(&dir, "Set("), 0);

    let dir = project("prefab-link", &[CUBE]);
    run(&dir, &steps.concat());
    assert_eq!(count(&dir, "Set("), 1);
    assert_eq!(count(&dir, "0.25"), 1);
}

/// Somebody else saves the prefab while the scene is open, and again while it is behind
/// another tab.
#[test]
fn a_prefab_that_changes_on_disk_changes_in_the_open_scenes() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("prefab-changes", &[CUBE]);
    run(&dir, &[&ADD_THE_CUBE[..], &[SAVE]].concat());
    let before = content(&dir, SCENE);

    let cube = content(&dir, CUBE);
    let end = cube
        .trim_end()
        .strip_suffix("    ],\n)")
        .expect("the end of a prefab");
    for name in ["Lid", "Lid of steel"] {
        let child = format!(
            r#"(name: "{name}", guid: Some("00000000-0000-0000-0000-000000000005"),
            components: [(type: "Parent", parent_name: "GraphCube", parent_guid: Some("6d1c7d0e-3f0b-4a55-9d2c-8f2f6f0a7c11"))]),"#
        );
        std::fs::write(dir.join(name), format!("{end}{child}\n    ],\n)")).expect("writable");
    }
    let steps = [
        r#"Click(widget: "dock/hierarchy/entities/GraphCube")"#,
        r#"Replace(file: "content/prefabs/graph_cube.prefab", with: "Lid")"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/GraphCube", checked: true)"#,
        r#"Click(widget: "dock/hierarchy/entities/GraphCube/expand")"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Lid")"#,
        r#"Click(widget: "dock/new tab")"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Lid", exists: false)"#,
        r#"Replace(file: "content/prefabs/graph_cube.prefab", with: "Lid of steel")"#,
        r#"Click(widget: "dock/tabs/viewport:0")"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Lid", exists: false)"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Lid of steel")"#,
        r#"MoveTo(At(640, 300))"#,
        SAVE,
    ];
    run(&dir, &steps);
    assert_eq!(content(&dir, SCENE), before);
}
