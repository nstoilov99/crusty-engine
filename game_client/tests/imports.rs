//! A model's source that changes while the editor is open.

#![cfg(feature = "editor")]

mod common;

use common::project::{editor, project};
use common::{stderr, vulkan_support};

/// A model of this many triangles.
fn obj(triangles: usize) -> String {
    let corners = "v -9 0 -9\nv 9 0 -9\nv 0 0 9\n";
    let faces = (0..triangles).map(|_| "f 1 2 3\nf 3 2 1\n");
    corners.to_string() + &faces.collect::<String>()
}

#[test]
fn the_scene_shows_a_source_as_it_is_now() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("imports-changed", &[]);
    let content = dir.join("content");
    for (file, triangles) in [("shown.obj", 1), ("other.obj", 3)] {
        std::fs::write(content.join(file), obj(triangles)).expect("writable");
    }
    std::fs::write(content.join("broken.obj"), "v 1 2\n").expect("writable");
    let scene = content.join("scenes/demo.scene");
    let text = std::fs::read_to_string(&scene).expect("a scene");
    let named = "type: \"MeshRenderer\",";
    assert!(text.contains(named));
    let text = text.replace(named, &format!("{named}\nmesh_path: \"shown.obj\","));
    std::fs::write(&scene, text).expect("writable");

    // Another file takes the name of the one that the scene shows.
    let steps = [
        r#"Click(widget: "dock/assets/search")"#,
        r#"Type(".obj")"#,
        r#"Click(widget: "dock/assets/items/shown.obj")"#,
        r#"Tap(key: F2)"#,
        r#"Type("before")"#,
        r#"Tap(key: Enter)"#,
        r#"AssertWidget(widget: "dock/assets/items/before.obj")"#,
        r#"Capture("without")"#,
        r#"Click(widget: "dock/assets/items/other.obj")"#,
        r#"Tap(key: F2)"#,
        r#"Type("shown")"#,
        r#"Tap(key: Enter)"#,
        r#"Capture("changed")"#,
        r#"RightClick(widget: "dock/assets/items/shown.obj")"#,
        r#"AssertNamed"#,
        r#"Click(widget: "dock/assets/items/shown.obj/context/Reimport")"#,
        r#"Capture("again")"#,
        r#"Click(widget: "dock/assets/items/shown.obj")"#,
        r#"Tap(key: F2)"#,
        r#"Type("good")"#,
        r#"Tap(key: Enter)"#,
        r#"Click(widget: "dock/assets/items/broken.obj")"#,
        r#"Tap(key: F2)"#,
        r#"Type("shown")"#,
        r#"Tap(key: Enter)"#,
        r#"RightClick(widget: "dock/assets/items/shown.obj")"#,
        r#"Click(widget: "dock/assets/items/shown.obj/context/Reimport")"#,
        r#"Capture("broken")"#,
        r#"Click(widget: "dock/assets/items/shown.obj")"#,
        r#"Tap(key: F2)"#,
        r#"Type("still broken")"#,
        r#"Tap(key: Enter)"#,
        r#"Click(widget: "dock/assets/items/before.obj")"#,
        r#"Tap(key: F2)"#,
        r#"Type("shown")"#,
        r#"Tap(key: Enter)"#,
        r#"Capture("repaired")"#,
    ];
    let captures = dir.join("captures");
    let mut editor = editor(&dir, &steps);
    let output = editor.arg("--capture").arg(&captures).output();
    let output = output.expect("the client starts");
    assert!(output.status.success(), "{}", stderr(&output));

    let counters = std::fs::read(captures.join("counters.json")).expect("written");
    let counters: serde_json::Value = serde_json::from_slice(&counters).expect("JSON");
    let frames = counters["frames"].as_array().expect("frames").iter();
    let triangles = frames.map(|frame| frame["counters"]["triangles"].as_u64());
    let triangles: Vec<u64> = triangles.map(|n| n.expect("a number")).collect();
    // A source that is gone or broken stays on the screen as it was.
    assert_eq!(triangles, [2, 6, 6, 6, 2]);
}
