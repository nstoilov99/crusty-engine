//! Every open scene runs the whole game, end to end on the built editor.
//!
//! Needs a Vulkan device, like `headless.rs`.
#![cfg(all(feature = "editor", feature = "graph-scripting"))]

mod common;

use common::project::{project, run};
use common::vulkan_support;

/// An entity that runs a graph, and nothing else.
const SCENE: &str = r#"(version: "1.0", name: "runner", entities: [(
    name: "Runner",
    guid: Some("5b0b3a52-6f0e-4a56-9f0b-1f7c5a0c9d11"),
    components: [
        (type: "Transform", position: (0.0, 0.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)),
        (type: "GraphRunner", graph: "graphs/runner_demo.graph", enabled: true),
    ],
)])"#;

const PLAY: &str = "Tap(key: F5)";

/// The graph counts to three when Play begins. It does so in a scene that was
/// opened in a second tab, and no more once the loop was deleted from the graph
/// while that tab was in the back.
#[test]
fn a_scene_in_a_second_tab_runs_its_graph_as_it_was_last_saved() {
    if vulkan_support().is_none() {
        return;
    }
    let files = ["graphs/runner_demo.graph", "curves/duck_hop.curve"];
    let dir = project("worlds-second-tab", &files);
    std::fs::write(dir.join("content/scenes/runner.scene"), SCENE).expect("writable");
    let counted = |steps: &[&str]| {
        let output = run(&dir, steps);
        let said = String::from_utf8_lossy(&output.stdout).into_owned();
        let threes = said
            .lines()
            .filter(|line| line.ends_with("on Runner] Info: 3"));
        (threes.count(), said)
    };
    let play_in_the_tab = [
        r#"Click(widget: "menu/File")"#,
        r#"Click(widget: "menu/File/Open Scene…")"#,
        r#"Type("runner")"#,
        "Tap(key: Enter)",
        r#"AssertWidget(widget: "dock/tabs/viewport:1", checked: true)"#,
        PLAY,
        PLAY,
    ];
    let (count, said) = counted(&play_in_the_tab);
    assert_eq!(count, 1, "{said}");

    let again = [
        &play_in_the_tab[..],
        &[
            r#"Click(widget: "dock/tabs/viewport:0")"#,
            r#"Click(widget: "dock/assets/search")"#,
            r#"Type("runner_demo.graph")"#,
            r#"DoubleClick(widget: "dock/assets/items/graphs|runner_demo.graph")"#,
            r#"Click(widget: "dock/graph:graphs|runner_demo.graph/nodes/For Loop")"#,
            "Tap(key: Delete)",
            "Tap(key: KeyS, with: [ControlLeft])",
            r#"Click(widget: "dock/tabs/viewport:1")"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:1", checked: true)"#,
            PLAY,
            r#"AssertWidget(widget: "dock/viewport:0/play state", text: "Playing")"#,
        ],
    ]
    .concat();
    let (count, said) = counted(&again);
    let graph = common::project::content(&dir, "graphs/runner_demo.graph");
    assert!(!graph.contains("for_loop"), "{graph}");
    assert_eq!(count, 1, "{said}");
}
