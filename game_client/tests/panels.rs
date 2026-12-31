//! Parts of the editor that nothing else opens, on the built editor, in a small project of
//! its own: that they come, have names and do what they say.
//!
//! Needs a Vulkan device, like `headless.rs`.
#![cfg(feature = "editor")]

mod common;

use common::project::{content, editor_on, project, run};
use common::{scratch, stderr, vulkan_support};

const GRAPH: &str = "graphs/runner_demo.graph";
const CURVE: &str = "curves/duck_hop.curve";
const NAMED: &str = "AssertNamed";

/// `GRAPH/` in a step is the tab of the graph.
fn on_the_graph(name: &str, steps: &[&str]) -> std::path::PathBuf {
    let dir = project(name, &[GRAPH, CURVE]);
    let open = [
        r#"Click(widget: "dock/assets/search")"#,
        r#"Type("runner")"#,
        r#"DoubleClick(widget: "dock/assets/items/graphs|runner_demo.graph")"#,
        r#"MoveTo(Widget("GRAPH/background"))"#,
    ];
    let steps = open.iter().chain(steps);
    let steps: Vec<_> = steps
        .map(|step| step.replace("GRAPH/", "dock/graph:graphs|runner_demo.graph/"))
        .collect();
    run(&dir, &steps.iter().map(String::as_str).collect::<Vec<_>>());
    dir
}

#[test]
fn a_comment_folds_in_its_menu_and_the_sheet_shows_the_keys() {
    if vulkan_support().is_none() {
        return;
    }
    on_the_graph(
        "panels-comment",
        &[
            r#"MoveTo(At(900, 450))"#,
            r#"Tap(key: KeyC, with: [ShiftLeft])"#,
            NAMED,
            r#"Tap(key: Escape)"#,
            r#"RightClick(widget: "GRAPH/comment 1")"#,
            NAMED,
            r#"Click(widget: "GRAPH/context/Collapse")"#,
            r#"RightClick(widget: "GRAPH/comment 1")"#,
            r#"AssertWidget(widget: "GRAPH/context/Expand")"#,
            r#"Tap(key: Escape)"#,
            r#"MoveTo(At(900, 450))"#,
            r#"Tap(key: Slash, with: [ShiftLeft])"#,
            NAMED,
            // It has the keys as long as it is there.
            r#"Tap(key: Escape)"#,
            r#"Click(widget: "GRAPH/comment 1")"#,
        ],
    );
}

#[test]
fn a_wire_gets_a_bend_from_its_menu() {
    if vulkan_support().is_none() {
        return;
    }
    // A long wire with nothing beside it, once the whole graph is in view.
    let (over, down, up) = ("MoveTo(At(700, 243))", "MouseDown(Right)", "MouseUp(Right)");
    on_the_graph(
        "panels-wire",
        &[
            "Tap(key: Home)",
            over,
            down,
            up,
            NAMED,
            r#"Click(widget: "GRAPH/context/Add reroute")"#,
            r##"AssertWidget(widget: "GRAPH/nodes/reroute#2")"##,
            r#"Tap(key: KeyZ, with: [ControlLeft])"#,
            r##"AssertWidget(widget: "GRAPH/nodes/reroute#2", exists: false)"##,
            over,
            down,
            up,
            r#"Click(widget: "GRAPH/context/Break link")"#,
            // There is no wire any more.
            over,
            down,
            up,
            r#"AssertWidget(widget: "GRAPH/context/Break link", exists: false)"#,
        ],
    );
}

#[test]
fn a_variable_that_is_dropped_asks_and_one_in_use_is_not_gone_at_once() {
    if vulkan_support().is_none() {
        return;
    }
    let drop = r#"Drag(from: Widget("dock/graph_variables/steps"), to: At(900, 450))"#;
    on_the_graph(
        "panels-variable",
        &[
            drop,
            NAMED,
            r#"Click(widget: "GRAPH/Set Steps")"#,
            r#"AssertWidget(widget: "GRAPH/nodes/Set Steps#2")"#,
            r#"Click(widget: "dock/graph_variables/steps")"#,
            r#"Click(widget: "dock/graph_variables/details/delete")"#,
            NAMED,
            r#"Click(widget: "GRAPH/Delete Variable")"#,
            r#"AssertWidget(widget: "dock/graph_variables/steps", exists: false)"#,
            // Its nodes are left, and the list of errors leads to them.
            r#"Click(widget: "GRAPH/errors")"#,
            NAMED,
            r#"Click(widget: "GRAPH/error 1")"#,
            r#"AssertWidget(widget: "GRAPH/error 1", exists: false)"#,
        ],
    );
}

#[test]
fn an_asset_and_a_folder_are_renamed_in_place() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("panels-rename", &[CURVE]);
    let steps = [
        r#"Click(widget: "dock/assets/search")"#,
        r#"Type("duck_hop")"#,
        r#"RightClick(widget: "dock/assets/items/curves|duck_hop.curve")"#,
        r#"Click(widget: "dock/assets/items/curves|duck_hop.curve/context/Rename")"#,
        NAMED,
        r#"Tap(key: KeyA, with: [ControlLeft])"#,
        r#"Type("leap")"#,
        r#"Tap(key: Enter)"#,
        r#"AssertWidget(widget: "dock/assets/items/curves|duck_hop.curve", exists: false)"#,
        r#"Click(widget: "dock/assets/folders/Content/expand")"#,
        r#"RightClick(widget: "dock/assets/folders/curves")"#,
        r#"Click(widget: "dock/assets/folders/curves/context/Rename")"#,
        NAMED,
        r#"Tap(key: KeyA, with: [ControlLeft])"#,
        r#"Type("arcs")"#,
        r#"Tap(key: Enter)"#,
        r#"AssertWidget(widget: "dock/assets/folders/arcs")"#,
    ];
    run(&dir, &steps);
    assert!(!content(&dir, "arcs/leap.curve").is_empty());
}

#[test]
fn a_plugin_that_others_need_is_not_switched_off_at_once() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("panels-plugin", &[]);
    let switch = r#"Click(widget: "Project Settings/plugins/physics_rapier/enabled")"#;
    let steps = [
        r#"Click(widget: "menu/Edit")"#,
        r#"Click(widget: "menu/Edit/Project Settings…")"#,
        r#"Click(widget: "Project Settings/categories/Plugins")"#,
        switch,
        NAMED,
        r#"Click(widget: "Project Settings/Cancel")"#,
        r#"AssertWidget(widget: "Project Settings/plugins/physics_rapier/enabled", checked: true)"#,
        switch,
        r#"Click(widget: "Project Settings/Disable anyway")"#,
        r#"AssertWidget(widget: "Project Settings/plugins/physics_rapier/enabled", checked: false)"#,
    ];
    run(&dir, &steps);
}

#[test]
fn a_rule_opens_over_its_machine_and_in_full() {
    if vulkan_support().is_none() {
        return;
    }
    let steps = [
        r#"Click(widget: "dock/assets/search")"#,
        r#"Type("locomotion_demo.animgraph")"#,
        r#"DoubleClick(widget: "dock/assets/items/graphs|locomotion_demo.animgraph")"#,
        r#"DoubleClick(widget: "GRAPH/nodes/State Machine")"#,
        r#"DoubleClick(widget: "GRAPH/nodes/Idle -> Locomotion")"#,
        r#"Click(widget: "GRAPH/open rule")"#,
        NAMED,
        r#"AssertWidget(widget: "GRAPH/nodes/Idle", exists: false)"#,
        r#"AssertWidget(widget: "GRAPH/rule/nodes/Result")"#,
        r#"Tap(key: Escape)"#,
        r#"AssertWidget(widget: "GRAPH/nodes/Idle")"#,
    ]
    .map(|step| step.replace("GRAPH/", "dock/graph:graphs|locomotion_demo.animgraph/"));
    let dir = scratch("panels-rule");
    let steps = steps.each_ref().map(String::as_str);
    let output = editor_on("scenes/demo.scene", &dir, &steps).output();
    let output = output.expect("the client starts");
    assert!(output.status.success(), "{}", stderr(&output));
}

/// Only in a build with the plugin that has one, which the gate does not make:
/// `cargo test -p game_client --features editor,dev_nodes --test panels`.
#[cfg(feature = "dev_nodes")]
#[test]
fn a_plugin_has_a_panel_and_a_page() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("panels-of-a-plugin", &[]);
    let steps = [
        r#"Click(widget: "menu/View")"#,
        r#"Click(widget: "menu/View/Dev Nodes")"#,
        r#"AssertWidget(widget: "dock/tabs/plugin:dev_nodes", checked: true)"#,
        NAMED,
        r#"Click(widget: "menu/Edit")"#,
        r#"Click(widget: "menu/Edit/Project Settings…")"#,
        r#"Click(widget: "Project Settings/categories/Dev Nodes")"#,
        NAMED,
    ];
    run(&dir, &steps);
}

/// While the game runs its values can be changed in the Inspector, and Stop takes that back.
#[test]
fn a_value_is_changed_while_the_game_runs_and_is_back_after_it() {
    if vulkan_support().is_none() {
        return;
    }
    let scene = "scenes/locomotion_demo.scene";
    let dir = project("panels-edit-in-play", &[scene]);
    let before = content(&dir, scene);
    let height = "dock/inspector/Transform/Position/z";
    let click = format!(r#"Click(widget: "{height}")"#);
    let is = |value: &str| format!(r#"AssertWidget(widget: "{height}", value: "{value}")"#);
    let find = r#"Click(widget: "dock/hierarchy/search")"#;
    let filter = r#"Click(widget: "dock/inspector/filter")"#;
    let floor = r#"Click(widget: "dock/hierarchy/entities/Floor")"#;
    let grounded = |on: bool| {
        let field = "dock/inspector/Live/Character Movement/Grounded";
        format!(r#"AssertWidget(widget: "{field}", checked: {on})"#)
    };
    let all = r#"Tap(key: KeyA, with: [ControlLeft])"#;
    let steps = [
        floor,
        &is("-0.5"),
        r#"Tap(key: F5)"#,
        // The mouse is the game's until then.
        r#"Tap(key: F8)"#,
        find,
        r#"Type("Player")"#,
        r#"Click(widget: "dock/hierarchy/entities/Player")"#,
        &grounded(true),
        // Physics has it, too: the player is in the air. Its place is far down in the panel.
        filter,
        r#"Type("Transform")"#,
        &click,
        all,
        r#"Type("40")"#,
        r#"Tap(key: Enter)"#,
        filter,
        all,
        r#"Tap(key: Backspace)"#,
        &grounded(false),
        find,
        all,
        r#"Type("Floor")"#,
        floor,
        &click,
        all,
        r#"Type("-7")"#,
        r#"Tap(key: Enter)"#,
        &is("-7.0"),
        r#"AssertWidget(widget: "status/unsaved", text: "0 unsaved")"#,
        // What is typed when the game stops goes nowhere.
        &click,
        all,
        r#"Type("-9")"#,
        r#"Tap(key: F5)"#,
        r#"AssertWidget(widget: "status/state", text: "Ready")"#,
        &is("-0.5"),
        r#"Tap(key: KeyS, with: [ControlLeft])"#,
        r#"AssertWidget(widget: "status/unsaved", text: "0 unsaved")"#,
    ];
    let mut editor = editor_on(scene, &dir, &steps);
    let output = editor.current_dir(&dir).output();
    let output = output.expect("the client starts");
    assert!(output.status.success(), "{}", stderr(&output));
    // A save writes the file in the form of today.
    let after = content(&dir, scene);
    let places = |text: &str| {
        let lines = text.lines().filter(|line| line.contains("position: "));
        lines.map(String::from).collect::<Vec<_>>()
    };
    assert_eq!(places(&after), places(&before));
    assert!(places(&after).len() > 20 && after != before);
}

/// A key that was pressed in a text field and is still down when that ends does not move the
/// player.
#[test]
fn a_key_that_was_typed_is_none_of_the_game() {
    if vulkan_support().is_none() {
        return;
    }
    let scene = "scenes/locomotion_demo.scene";
    let dir = project("panels-typed-key", &[scene]);
    let stands =
        r#"AssertWidget(widget: "dock/inspector/Live/Character Movement/Speed", text: "0.0 m/s")"#;
    let away = r#"Click(widget: "dock/inspector/state")"#;
    let steps = [
        r#"Click(widget: "dock/hierarchy/search")"#,
        r#"Type("Player")"#,
        r#"Click(widget: "dock/hierarchy/entities/Player")"#,
        r#"Tap(key: F5)"#,
        // The mouse is free, and the keys are the game's.
        r#"Tap(key: F1)"#,
        r#"Click(widget: "dock/hierarchy/search")"#,
        "KeyDown(KeyW)",
        stands,
        away,
        away,
        away,
        stands,
    ];
    let mut editor = editor_on(scene, &dir, &steps);
    let output = editor.current_dir(&dir).output();
    let output = output.expect("the client starts");
    assert!(output.status.success(), "{}", stderr(&output));
}
