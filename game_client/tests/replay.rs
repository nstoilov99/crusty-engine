//! `--replay` and `--dump-ui` end to end, on the built binary.
//!
//! Built with `--features editor` the replays drive the editor's UI by
//! widget path; without it they drive the standalone client's keys.
//!
//! Needs a Vulkan device, like `headless.rs`.

mod common;

use common::{client, scratch, stderr, vulkan_support};
use std::path::Path;

fn write(dir: &Path, name: &str, text: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("writable");
    path
}

/// `--replay` and `--dump-ui` belong to a headless run: with a window the
/// frames are not on a fixed step.
#[test]
fn replay_flags_need_headless() {
    for flag in ["--replay", "--dump-ui"] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_game"))
            .current_dir(common::repo_root())
            .args([flag, "anything"])
            .output()
            .expect("the client starts");
        assert!(!output.status.success());
        let error = stderr(&output);
        assert!(
            error.contains(flag) && error.contains("--headless"),
            "{error}"
        );
    }
}

#[test]
fn a_replay_that_cannot_fit_the_run_is_refused_before_it_starts() {
    let dir = scratch("replay-refused");
    let late = write(
        &dir,
        "late.replay.ron",
        "(steps: [(frame: 9, do: Tap(key: KeyW))])",
    );
    let output = client()
        .args(["--frames", "10", "--replay"])
        .arg(&late)
        .output()
        .expect("the client starts");
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("the steps need 11 frames"),
        "{}",
        stderr(&output)
    );

    let capture = write(
        &dir,
        "capture.replay.ron",
        "(steps: [(frame: 1, do: Capture(\"x\"))])",
    );
    let output = client()
        .args(["--frames", "10", "--replay"])
        .arg(&capture)
        .output()
        .expect("the client starts");
    assert!(
        stderr(&output).contains("needs --capture"),
        "{}",
        stderr(&output)
    );

    let output = client()
        .args(["--frames", "10", "--replay"])
        .arg(dir.join("missing.replay.ron"))
        .output()
        .expect("the client starts");
    assert!(
        stderr(&output).contains("missing.replay.ron"),
        "{}",
        stderr(&output)
    );
}

/// Keys reach the game: the demo's character stands still without them and
/// has moved with them, so the same frame differs.
#[cfg(not(feature = "editor"))]
#[test]
fn held_keys_move_the_character() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = scratch("replay-walk");
    let idle = write(
        &dir,
        "idle.replay.ron",
        "(steps: [(frame: 59, do: Capture(\"end\"))])",
    );
    let walk = write(
        &dir,
        "walk.replay.ron",
        "(steps: [
            (frame: 5, do: KeyDown(KeyW)),
            (frame: 50, do: KeyUp(KeyW)),
            (frame: 59, do: Capture(\"end\")),
            (frame: 59, do: AssertCounter(name: \"draw_calls\", at_least: 1)),
        ])",
    );
    let run = |replay: &Path, out: &str| {
        let out = dir.join(out);
        let output = client()
            .args([
                "--scene",
                "scenes/locomotion_demo.scene",
                "--size",
                "640x360",
            ])
            .args(["--frames", "60", "--replay"])
            .arg(replay)
            .arg("--capture")
            .arg(&out)
            .output()
            .expect("the client starts");
        assert!(output.status.success(), "{}", stderr(&output));
        std::fs::read(out.join("frame_00059_end.png")).expect("the named capture")
    };
    let stood = run(&idle, "idle");
    let walked = run(&walk, "walk");
    assert_ne!(stood, walked, "holding W changed nothing");
    assert_eq!(
        walked,
        run(&walk, "walk-again"),
        "a replay is the same twice"
    );
}

#[cfg(feature = "editor")]
mod editor {
    use super::*;

    const SCENE: [&str; 4] = [
        "--scene",
        "scenes/locomotion_demo.scene",
        "--size",
        "1280x720",
    ];

    #[test]
    fn a_replay_opens_a_menu_by_name_and_reads_it() {
        if vulkan_support().is_none() {
            return;
        }
        let dir = scratch("replay-menu");
        let replay = write(
            &dir,
            "menu.replay.ron",
            "(steps: [
                (frame: 3, do: AssertWidget(widget: \"menu/File/Exit\", exists: false)),
                (frame: 4, do: Click(widget: \"menu/File\")),
                (frame: 8, do: AssertWidget(widget: \"menu/File/Exit\", enabled: true)),
                (frame: 8, do: Capture(\"menu\")),
                (frame: 9, do: Tap(key: Escape)),
                (frame: 12, do: AssertWidget(widget: \"menu/File/Exit\", exists: false)),
                (frame: 12, do: AssertCounter(name: \"draw_calls\", at_least: 1)),
            ])",
        );
        let run = |out: &str| {
            let out = dir.join(out);
            let output = client()
                .args(SCENE)
                .args(["--frames", "14", "--capture-frames", "13", "--replay"])
                .arg(&replay)
                .arg("--capture")
                .arg(&out)
                .output()
                .expect("the client starts");
            assert!(output.status.success(), "{}", stderr(&output));
            let read = |name: &str| std::fs::read(out.join(name)).expect(name);
            (read("frame_00008_menu.png"), read("frame_00013.png"))
        };
        let (menu, closed) = run("first");
        assert_ne!(menu, closed, "the open menu is in the named capture");
        assert_eq!((menu, closed), run("second"), "a replay is the same twice");
    }

    /// The camera reads the mouse by itself: what a menu used up, or what went
    /// down on a tool, must not reach it.
    #[test]
    fn input_for_the_tools_on_the_picture_leaves_the_camera_alone() {
        if vulkan_support().is_none() {
            return;
        }
        let dir = scratch("replay-viewport-input");
        // Flies the camera to the right when it starts on the picture.
        let drag = |frame: u64, from: &str| {
            let step = |after: u64, does: &str| format!("(frame: {}, do: {does}),", frame + after);
            [
                step(0, &format!("MoveTo({from})")),
                step(1, "MouseDown(Right)"),
                step(3, "MoveTo(At(850.0, 300.0))"),
                step(4, "KeyDown(KeyD)"),
                step(8, "KeyUp(KeyD)"),
                step(9, "MouseUp(Right)"),
            ]
            .concat()
        };
        let menu = |frame: u64| {
            format!("(frame: {frame}, do: Click(widget: \"dock/viewport:0/view menu\")),")
        };
        // Beside the menu.
        let picture = "At(600.0, 300.0)";
        let run = |name: &str, steps: &str| {
            let text = format!("(steps: [{steps} (frame: 40, do: MoveTo(At(500.0, 400.0))),])");
            let replay = write(&dir, &format!("{name}.replay.ron"), &text);
            let out = dir.join(name);
            let output = client()
                .args(SCENE)
                .args(["--frames", "46", "--capture-frames", "45", "--replay"])
                .arg(&replay)
                .arg("--capture")
                .arg(&out)
                .output()
                .expect("the client starts");
            assert!(output.status.success(), "{}", stderr(&output));
            std::fs::read(out.join("frame_00045.png")).expect("the capture")
        };
        let wheel = format!(
            "{} (frame: 10, do: MoveTo({picture})), (frame: 11, do: Scroll(3)),",
            menu(5)
        );
        let runs = [
            ("still", String::new()),
            ("flown", drag(5, picture)),
            ("wheel closes the menu", wheel),
            ("press closes the menu", menu(5) + &drag(10, picture)),
            (
                "press on a tool",
                drag(5, "Widget(\"dock/viewport:0/translate\")"),
            ),
        ];
        let [still, flown, used_up @ ..] = std::thread::scope(|scope| {
            let run = &run;
            runs.each_ref()
                .map(|(name, steps)| scope.spawn(move || run(name, steps)))
                .map(|run| run.join().expect("the run"))
        });
        assert!(still != flown, "a press on the picture flies the camera");
        for (picture, (name, _)) in used_up.iter().zip(&runs[2..]) {
            assert!(*picture == still, "{name}");
        }
    }

    /// The last line names the step, and the tree it was looked up in is
    /// left beside the captures.
    #[test]
    fn a_step_that_fails_stops_the_run_and_leaves_the_tree() {
        if vulkan_support().is_none() {
            return;
        }
        let dir = scratch("replay-fails");
        for (name, step, why) in [
            (
                "missing",
                "Click(widget: \"menu/File/Exxit\")",
                "'menu/File/Exxit': no such widget",
            ),
            (
                "assert",
                "AssertWidget(widget: \"dock/tabs/assets\", checked: false)",
                "checked is true, not false",
            ),
        ] {
            let replay = write(
                &dir,
                &format!("{name}.replay.ron"),
                &format!("(steps: [(frame: 4, do: {step})])"),
            );
            let out = dir.join(name);
            let output = client()
                .args(SCENE)
                .args(["--frames", "8", "--replay"])
                .arg(&replay)
                .arg("--capture")
                .arg(&out)
                .output()
                .expect("the client starts");
            // Its own exit code: `verify` tells it from a run that could
            // not render.
            assert_eq!(output.status.code(), Some(3), "{name} should fail");
            let error = stderr(&output);
            let last = error.lines().last().unwrap_or_default();
            assert!(
                last.contains("replay: frame 4: step 0") && last.contains(why),
                "{name}: {last}"
            );
            let tree: serde_json::Value =
                serde_json::from_slice(&std::fs::read(out.join("ui.json")).expect("ui.json"))
                    .expect("JSON");
            assert!(tree["widgets"].as_array().is_some_and(|w| !w.is_empty()));
        }
    }

    /// A tab let go over no drop target would become a window of its own,
    /// which a headless run cannot open: the run stops there and says so.
    #[test]
    fn a_tab_dropped_outside_every_target_stops_the_run() {
        if vulkan_support().is_none() {
            return;
        }
        let dir = scratch("replay-float");
        let replay = write(
            &dir,
            "float.replay.ron",
            "(steps: [
                (frame: 3, do: MoveTo(Widget(\"dock/tabs/profiler\"))),
                (frame: 4, do: MouseDown(Left)),
                // Off the tab bar, and on none of the viewport's drop buttons,
                // which sit around its centre.
                (frame: 5, do: MoveTo(At(420, 170))),
                (frame: 8, do: MouseUp(Left)),
                (frame: 12, do: AssertWidget(widget: \"dock/tabs/profiler\")),
            ])",
        );
        let output = client()
            .args(SCENE)
            .args(["--frames", "14", "--replay"])
            .arg(&replay)
            .output()
            .expect("the client starts");
        assert_eq!(output.status.code(), Some(3), "{}", stderr(&output));
        let error = stderr(&output);
        let last = error.lines().last().unwrap_or_default();
        assert!(
            last.contains("frame 8: tab 'profiler' was dropped outside every dock target"),
            "{last}"
        );
    }

    /// A document tab can be carried too. While it is out of the dock the
    /// layout stays the document's: the panels of a graph are still there
    /// to drop it beside.
    #[test]
    fn carrying_a_document_tab_keeps_its_layout() {
        if vulkan_support().is_none() {
            return;
        }
        const GRAPH: &str = "graph:graphs|runner_demo.graph";
        let steps = format!(
            "(steps: [
            {open}
            (frame: 26, do: AssertWidget(widget: \"dock/tabs/graph_variables\")),
            (frame: 27, do: MoveTo(Widget(\"dock/tabs/{GRAPH}\"))),
            (frame: 28, do: MouseDown(Left)),
            (frame: 29, do: MoveTo(Widget(\"dock/graph_variables/filter\"))),
            // Picked up: out of the dock, and the graph's side panels stay.
            (frame: 33, do: AssertWidget(widget: \"dock/tabs/{GRAPH}\", exists: false)),
            (frame: 33, do: AssertWidget(widget: \"dock/tabs/graph_variables\")),
            (frame: 33, do: AssertWidget(widget: \"dock/drop/viewport:0/tabs\")),
            (frame: 34, do: MoveTo(Widget(\"dock/drop/viewport:0/tabs\"))),
            (frame: 36, do: MouseUp(Left)),
            (frame: 41, do: AssertWidget(widget: \"dock/tabs/{GRAPH}\")),
            (frame: 41, do: AssertWidget(widget: \"dock/tabs/graph_variables\")),
            (frame: 41, do: AssertWidget(widget: \"dock/{GRAPH}/nodes/For Loop\")),
        ])",
            open = open_asset(8, "graphs/runner_demo.graph"),
        );
        dump("carry-document", "43", Some(&steps));
    }

    /// Run the editor with `--dump-ui`, after `replay` when there is one,
    /// and return the tree.
    fn dump(name: &str, frames: &str, replay: Option<&str>) -> serde_json::Value {
        let dir = scratch(name);
        let file = dir.join("ui.json");
        let mut command = client();
        command.args(SCENE).args(["--frames", frames, "--dump-ui"]);
        command.arg(&file);
        if let Some(text) = replay {
            command
                .arg("--replay")
                .arg(write(&dir, "steps.replay.ron", text));
        }
        let output = command.output().expect("the client starts");
        assert!(output.status.success(), "{}", stderr(&output));
        serde_json::from_slice(&std::fs::read(&file).expect("the dump")).expect("JSON")
    }

    fn paths(tree: &serde_json::Value) -> Vec<&str> {
        tree["widgets"]
            .as_array()
            .expect("widgets")
            .iter()
            .map(|w| w["path"].as_str().expect("a path"))
            .collect()
    }

    /// Every widget has a name that is its own: no path twice, and none of
    /// the `?<n>` a widget gets when nobody named it.
    fn assert_every_widget_is_named(tree: &serde_json::Value) {
        assert_eq!(tree["duplicates"], serde_json::json!([]));
        assert_eq!(tree["problems"], serde_json::json!([]));
        let unnamed: Vec<&str> = paths(tree)
            .into_iter()
            .filter(|path| {
                let leaf = path.rsplit('/').next().unwrap_or(path);
                leaf.strip_prefix('?')
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            })
            .collect();
        assert_eq!(unnamed, Vec::<&str>::new());
    }

    /// The roadmap's acceptance: `--dump-ui` lists every interactive widget
    /// of the default editor layout with a unique id.
    #[test]
    fn the_default_layout_has_a_unique_name_for_every_widget() {
        if vulkan_support().is_none() {
            return;
        }
        let tree = dump("dump-default", "5", None);
        assert_every_widget_is_named(&tree);
        let paths = paths(&tree);
        for known in [
            "menu/File",
            "toolbar/play",
            "status/save",
            "toolbar/search",
            "dock/tabs/hierarchy",
            "dock/tabs/inspector/close",
            "dock/split/hierarchy+viewport:0",
            "dock/split/hierarchy+assets",
            "dock/assets/search",
            "dock/inspector/Scene/Gravity/Change…",
            "dock/hierarchy/add",
            "dock/hierarchy/search",
            "dock/hierarchy/entities/Player",
            "dock/hierarchy/entities/Floor/visible",
            "dock/viewport:0/view",
            "dock/viewport:0/translate",
            "dock/viewport:0/grid snap",
            "dock/hide tabs/viewport:0",
            "dock/hide bottom panel",
        ] {
            assert!(
                paths.contains(&known),
                "no widget '{known}' among {paths:#?}"
            );
        }
        // Each entry says what it is and where.
        let floor = tree["widgets"]
            .as_array()
            .expect("widgets")
            .iter()
            .find(|w| w["path"] == "dock/hierarchy/entities/Floor")
            .expect("the row");
        assert_eq!(floor["kind"], "tree_node");
        assert_eq!(floor["text"], "Floor");
        assert_eq!(floor["checked"], false);
        assert_eq!(floor["visible"], true);
        assert_eq!(floor["rect"].as_array().map(Vec::len), Some(4));
    }

    /// The Inspector fills when an entity is selected: its rows are named
    /// by section and label.
    #[test]
    fn the_inspector_of_a_selected_entity_is_named_too() {
        if vulkan_support().is_none() {
            return;
        }
        let tree = dump(
            "dump-selected",
            "14",
            // Hide the bottom panel, and scroll to the end of the Hierarchy.
            Some(
                "(steps: [
                (frame: 1, do: Tap(key: Space, with: [ControlLeft])),
                (frame: 2, do: MoveTo(Widget(\"dock/hierarchy/entities/Block 11\"))),
                (frame: 3, do: Scroll(-20)),
                (frame: 5, do: Click(widget: \"dock/hierarchy/entities/Player\")),
            ])",
            ),
        );
        assert_every_widget_is_named(&tree);
        let paths = paths(&tree);
        for known in [
            "dock/hierarchy/entities/Player/expand",
            "dock/hierarchy/entities/Player/visible",
            "dock/inspector/filter",
            "dock/inspector/Transform",
            "dock/inspector/Transform/Position/x",
            "dock/inspector/Transform/Position/reset",
            "dock/inspector/Rigid Body/Gravity scale",
            "dock/inspector/Rigid Body/Linear damping",
            "dock/inspector/Rigid Body/Lock rotation/y",
            "dock/inspector/Player Input/Jump action/name",
        ] {
            assert!(
                paths.contains(&known),
                "no widget '{known}' among {paths:#?}"
            );
        }
    }

    /// The Console and the Profiler are in the default layout, behind the
    /// Assets tab.
    #[test]
    fn the_tabs_behind_assets_are_named_too() {
        if vulkan_support().is_none() {
            return;
        }
        for (tab, known) in [
            ("console", ["dock/console/Errors", "dock/console/command"]),
            (
                "profiler",
                ["dock/profiler/pause", "dock/profiler/frame history"],
            ),
        ] {
            let steps = format!("(steps: [(frame: 3, do: Click(widget: \"dock/tabs/{tab}\"))])");
            let tree = dump(&format!("dump-{tab}"), "10", Some(&steps));
            assert_every_widget_is_named(&tree);
            let paths = paths(&tree);
            for known in known {
                assert!(
                    paths.contains(&known),
                    "no widget '{known}' among {paths:#?}"
                );
            }
        }
    }

    /// The Assets tab: both views, the type filter, a folder's menu, an
    /// asset's menu and the dialog that confirms a delete. `AssertNamed`
    /// fails the run where a widget has no name of its own.
    #[test]
    fn the_asset_browser_is_named() {
        if vulkan_support().is_none() {
            return;
        }
        let tree = dump(
            "walk-assets",
            "70",
            Some(
                "(steps: [
                // Room for every folder.
                (frame: 6, do: Drag(from: Widget(\"dock/split/hierarchy+assets\"), to: At(640, 250))),
                (frame: 14, do: AssertNamed),
                (frame: 15, do: AssertWidget(widget: \"dock/assets/folders/graphs\")),
                (frame: 19, do: Click(widget: \"dock/assets/folders/graphs\")),
                (frame: 24, do: AssertNamed),
                (frame: 24, do: AssertWidget(widget: \"dock/assets/folders/graphs\", checked: true)),
                (frame: 24, do: AssertWidget(widget: \"dock/assets/items/graphs|runner_demo.graph\")),
                (frame: 25, do: Click(widget: \"dock/assets/path/Content\")),
                (frame: 29, do: Click(widget: \"dock/assets/list view\")),
                (frame: 34, do: AssertNamed),
                (frame: 34, do: AssertWidget(widget: \"dock/assets/list view\", checked: true)),
                (frame: 35, do: Click(widget: \"dock/assets/filter\")),
                (frame: 40, do: AssertNamed),
                (frame: 40, do: AssertWidget(widget: \"dock/assets/filter/Animation Clip\")),
                (frame: 41, do: Tap(key: Escape)),
                (frame: 44, do: RightClick(widget: \"dock/assets/folders/Content\")),
                (frame: 49, do: AssertNamed),
                (frame: 49, do: AssertWidget(widget: \"dock/assets/folders/Content/context/New\")),
                (frame: 50, do: Tap(key: Escape)),
                // The root has its own files only, not those of its folders.
                (frame: 52, do: AssertWidget(widget: \"dock/assets/items/textures|sprite.png\", exists: false)),
                (frame: 53, do: Click(widget: \"dock/assets/search\")),
                (frame: 57, do: Type(\"Defeated\")),
                (frame: 59, do: RightClick(widget: \"dock/assets/items/Defeated.fbx\")),
                (frame: 64, do: AssertNamed),
                (frame: 64, do: Click(widget: \"dock/assets/items/Defeated.fbx/context/Delete\")),
            ])",
            ),
        );
        assert_every_widget_is_named(&tree);
        let paths = paths(&tree);
        for known in [
            "dock/assets/search",
            "dock/assets/list view",
            "dock/assets/items/sort by Name",
            "dock/assets/Delete Asset/Cancel",
        ] {
            assert!(
                paths.contains(&known),
                "no widget '{known}' among {paths:#?}"
            );
        }
    }

    /// Steps that open `asset` (a path under `content/`) from the Assets
    /// tab, starting at `frame`: 16 frames.
    fn open_asset(frame: u64, asset: &str) -> String {
        let item = format!("dock/assets/items/{}", asset.replace('/', "|"));
        let file = asset.rsplit('/').next().unwrap_or(asset);
        format!(
            "(frame: {}, do: Click(widget: \"dock/assets/search\")),
             (frame: {}, do: Type(\"{file}\")),
             (frame: {}, do: DoubleClick(widget: \"{item}\")),",
            frame,
            frame + 4,
            frame + 6
        )
    }

    /// The graph editor on a script graph: the canvas with its nodes, pins
    /// and values, both variable lists, the menus, the node palette, and
    /// the dialog a changed graph asks before it closes.
    #[test]
    fn the_graph_editor_is_named() {
        if vulkan_support().is_none() {
            return;
        }
        const TAB: &str = "dock/graph:graphs|runner_demo.graph";
        let steps = format!(
            "(steps: [
            {open}
            (frame: 26, do: AssertNamed),
            // Variables: a row, its details, the add menu and a draft.
            (frame: 27, do: Click(widget: \"dock/graph_variables/steps\")),
            (frame: 32, do: AssertNamed),
            (frame: 32, do: AssertWidget(widget: \"dock/graph_details/Type\", value: \"Int\")),
            (frame: 33, do: Click(widget: \"dock/graph_variables/add\")),
            (frame: 38, do: AssertNamed),
            (frame: 39, do: Click(widget: \"dock/graph_variables/add/Add Variable\")),
            (frame: 44, do: AssertNamed),
            (frame: 44, do: AssertWidget(widget: \"dock/graph_variables/new variable/name\")),
            (frame: 45, do: Tap(key: Escape)),
            // A node's menu, the canvas's menu, the palette.
            (frame: 48, do: RightClick(widget: \"{TAB}/nodes/For Loop\")),
            (frame: 53, do: AssertNamed),
            (frame: 53, do: AssertWidget(widget: \"{TAB}/context/Break all links\", enabled: true)),
            (frame: 54, do: Tap(key: Escape)),
            // Empty canvas below Begin Play, clear of the Delay node on the right.
            (frame: 57, do: MoveTo(At(400, 360))),
            (frame: 58, do: MouseDown(Right)),
            (frame: 59, do: MouseUp(Right)),
            (frame: 62, do: AssertNamed),
            (frame: 63, do: Click(widget: \"{TAB}/context/Add Node…\")),
            (frame: 69, do: AssertNamed),
            // With a menu open the nodes are still in the tree.
            (frame: 69, do: AssertWidget(widget: \"{TAB}/nodes/Print#2\")),
            (frame: 70, do: Type(\"print\")),
            (frame: 74, do: AssertNamed),
            (frame: 74, do: AssertWidget(widget: \"{TAB}/palette/print\", text: \"Print\")),
            (frame: 75, do: Tap(key: Escape)),
            // Framed, a node shows its pins and values.
            (frame: 78, do: Click(widget: \"{TAB}/nodes/For Loop\")),
            (frame: 82, do: Tap(key: KeyF)),
            (frame: 88, do: AssertNamed),
            (frame: 88, do: AssertWidget(widget: \"{TAB}/nodes/For Loop\", checked: true)),
            (frame: 88, do: AssertWidget(widget: \"{TAB}/nodes/For Loop/values/last\", value: \"3\")),
            (frame: 88, do: AssertWidget(widget: \"{TAB}/nodes/For Loop/out/body\", checked: true)),
            // Moved, the graph is changed, and closing it asks first.
            (frame: 89, do: Drag(from: Widget(\"{TAB}/nodes/For Loop\"), to: At(760, 420))),
            (frame: 97, do: Click(widget: \"dock/tabs/graph:graphs|runner_demo.graph/close\")),
            (frame: 102, do: AssertNamed),
            (frame: 102, do: Click(widget: \"Save Changes?/Cancel\")),
            (frame: 107, do: AssertWidget(widget: \"Save Changes?\", exists: false)),
            (frame: 107, do: AssertWidget(widget: \"{TAB}/nodes/For Loop\")),
        ])",
            open = open_asset(8, "graphs/runner_demo.graph"),
        );
        dump("walk-graph", "109", Some(&steps));
    }

    /// What the graph canvas opens from the keyboard: the find bar, a
    /// group and its rename field.
    #[test]
    fn the_graph_canvas_overlays_are_named() {
        if vulkan_support().is_none() {
            return;
        }
        const TAB: &str = "dock/graph:graphs|runner_demo.graph";
        let steps = format!(
            "(steps: [
            {open}
            (frame: 26, do: Click(widget: \"{TAB}/nodes/For Loop\")),
            (frame: 30, do: Tap(key: KeyF, with: [ControlLeft])),
            (frame: 36, do: AssertNamed),
            (frame: 36, do: AssertWidget(widget: \"{TAB}/find\")),
            (frame: 37, do: Tap(key: Escape)),
            (frame: 40, do: Click(widget: \"{TAB}/nodes/For Loop\")),
            (frame: 44, do: Tap(key: KeyC)),
            (frame: 50, do: AssertNamed),
            (frame: 50, do: AssertWidget(widget: \"{TAB}/group 1\")),
            // The new group is selected: F2 renames it.
            (frame: 51, do: Tap(key: F2)),
            (frame: 57, do: AssertNamed),
            (frame: 57, do: AssertWidget(widget: \"{TAB}/edit text\")),
        ])",
            open = open_asset(8, "graphs/runner_demo.graph"),
        );
        dump("walk-graph-overlays", "59", Some(&steps));
    }

    /// An animation graph: the pipeline canvas with the Preview tab and
    /// the parameter strip, the Details of a node, the state machine, and
    /// a transition's rule, which is a second canvas in the same tab.
    #[test]
    fn the_animation_canvases_are_named() {
        if vulkan_support().is_none() {
            return;
        }
        const TAB: &str = "dock/graph:graphs|locomotion_demo.animgraph";
        let steps = format!(
            "(steps: [
            {open}
            (frame: 26, do: AssertNamed),
            (frame: 26, do: AssertWidget(widget: \"{TAB}/params/speed\", value: \"0.00\")),
            (frame: 26, do: AssertWidget(widget: \"dock/anim_preview/play\")),
            // The graph opens at full size on its last node: see all of it.
            (frame: 27, do: Click(widget: \"{TAB}/Fit all\")),
            (frame: 32, do: Click(widget: \"{TAB}/nodes/Upper body\")),
            (frame: 37, do: AssertNamed),
            (frame: 37, do: AssertWidget(widget: \"dock/graph_details/Weight\", value: \"Aim\")),
            // Into the state machine: states and transitions.
            (frame: 38, do: DoubleClick(widget: \"{TAB}/nodes/State Machine\")),
            (frame: 44, do: Click(widget: \"{TAB}/Fit all\")),
            (frame: 49, do: AssertNamed),
            (frame: 49, do: AssertWidget(widget: \"{TAB}/nodes/Entry\")),
            (frame: 49, do: AssertWidget(widget: \"{TAB}/nodes/Upper body\", exists: false)),
            (frame: 50, do: Click(widget: \"{TAB}/nodes/Idle -> Locomotion\")),
            (frame: 55, do: AssertNamed),
            (frame: 55, do: AssertWidget(widget: \"dock/graph_details/Duration\", value: \"0.150 s\")),
            // The rule opens over the machine: both canvases are in the tree.
            (frame: 56, do: DoubleClick(widget: \"{TAB}/nodes/Idle -> Locomotion\")),
            (frame: 67, do: AssertNamed),
            // It opens at full size on its first node, beside the pointer: see all of it.
            (frame: 67, do: MoveTo(Widget(\"{TAB}/rule/nodes/Get Speed\"))),
            (frame: 69, do: Tap(key: Home)),
            (frame: 73, do: AssertWidget(widget: \"{TAB}/rule/nodes/Result/in/value\", checked: true)),
            (frame: 73, do: AssertWidget(widget: \"{TAB}/nodes/Idle\")),
            (frame: 74, do: Click(widget: \"{TAB}/close rule\")),
            (frame: 79, do: AssertWidget(widget: \"{TAB}/rule/nodes/Result\", exists: false)),
            // Back out by the breadcrumb.
            (frame: 80, do: Click(widget: \"{TAB}/breadcrumb/locomotion_demo.animgraph\")),
            (frame: 85, do: AssertWidget(widget: \"{TAB}/nodes/Upper body\")),
            (frame: 85, do: AssertNamed),
        ])",
            open = open_asset(8, "graphs/locomotion_demo.animgraph"),
        );
        dump("walk-anim", "87", Some(&steps));
    }

    /// The other document editors, each on a file of its kind: the first
    /// screen, and one or two things opened from it.
    #[test]
    fn the_document_editors_are_named() {
        if vulkan_support().is_none() {
            return;
        }
        // (file, last frame, steps after the document opened at frame 26)
        let documents = [
            (
                "curves/duck_hop.curve",
                62,
                "(frame: 27, do: Click(widget: \"{TAB}/keys/2\")),
                 (frame: 32, do: AssertNamed),
                 (frame: 32, do: AssertWidget(widget: \"{TAB}/Keys/Shape/shape\")),
                 (frame: 32, do: AssertWidget(widget: \"{TAB}/Keys/Time\")),
                 (frame: 33, do: RightClick(widget: \"{TAB}/keys/2\")),
                 (frame: 38, do: AssertNamed),
                 (frame: 38, do: AssertWidget(widget: \"{TAB}/context/Smooth\")),
                 (frame: 39, do: Tap(key: Escape)),
                 (frame: 42, do: Click(widget: \"{TAB}/Tracks/add track\")),
                 (frame: 47, do: AssertNamed),
                 (frame: 47, do: AssertWidget(widget: \"{TAB}/Tracks/new track\")),
                 (frame: 48, do: Tap(key: Escape)),
                 (frame: 52, do: DoubleClick(widget: \"{TAB}/Tracks/tracks/lean\")),
                 (frame: 60, do: AssertNamed),
                 (frame: 60, do: AssertWidget(widget: \"{TAB}/Tracks/rename track\", value: \"Lean\")),",
            ),
            (
                "blendspaces/locomotion.blendspace",
                40,
                "(frame: 27, do: Click(widget: \"{TAB}/points/2\")),
                 (frame: 32, do: AssertNamed),
                 (frame: 32, do: AssertWidget(widget: \"{TAB}/Axes/x axis/Range/Maximum\", value: \"6.00\")),
                 (frame: 32, do: AssertWidget(widget: \"{TAB}/samples/2/Rate\", value: \"×1.0\")),
                 (frame: 33, do: Click(widget: \"{TAB}/samples/2/clip\")),
                 (frame: 38, do: AssertNamed),
                 (frame: 38, do: AssertWidget(widget: \"{TAB}/samples/2/clip/anims|Idle.anim\")),",
            ),
            (
                "Defeated.fbx",
                36,
                "(frame: 27, do: Click(widget: \"{TAB}/Materials/Beta_HighLimbsGeoSG3\")),
                 (frame: 33, do: AssertNamed),
                 (frame: 33, do: AssertWidget(widget: \"{TAB}/Materials/Beta_HighLimbsGeoSG3/Defeated_Beta_HighLimbsGeoSG3.material\", checked: true)),",
            ),
        ];
        for (file, last, steps) in documents {
            // By the file's path under `content/`.
            let tab = match file.rsplit('.').next() {
                Some("curve") => format!("dock/curve:{}", file.replace('/', "|")),
                Some("blendspace") => format!("dock/blendspace:{}", file.replace('/', "|")),
                _ => format!("dock/mesh:{file}"),
            };
            let steps = format!(
                "(steps: [
                {open}
                (frame: 26, do: AssertNamed),
                {steps}
            ])",
                open = open_asset(8, file),
                steps = steps.replace("{TAB}", &tab),
            );
            let name = format!("walk-{}", file.replace(['/', '.'], "-"));
            dump(&name, &(last + 2).to_string(), Some(&steps));
        }
    }

    /// Project Settings ▸ Input, with all that an action has unfolded.
    /// The palette opens the window.
    #[test]
    fn the_input_page_is_named() {
        if vulkan_support().is_none() {
            return;
        }
        let tree = dump(
            "walk-input-settings",
            "88",
            Some(
                "(steps: [
                (frame: 3, do: Tap(key: KeyP, with: [ControlLeft, ShiftLeft])),
                (frame: 9, do: Type(\"Open Settings\")),
                (frame: 12, do: Tap(key: Enter)),
                (frame: 16, do: Click(widget: \"Project Settings/categories/Input\")),
                (frame: 20, do: AssertNamed),
                (frame: 21, do: Click(widget: \"Project Settings/contexts/global\")),
                (frame: 25, do: AssertWidget(widget: \"Project Settings/context/Priority\")),
                (frame: 25, do: AssertWidget(widget: \"Project Settings/context/Advanced\", exists: false)),
                (frame: 26, do: DoubleClick(widget: \"Project Settings/context/Priority\")),
                (frame: 30, do: AssertNamed),
                (frame: 30, do: AssertWidget(widget: \"Project Settings/context/Priority\")),
                (frame: 31, do: Click(widget: \"Project Settings/actions/move\")),
                (frame: 36, do: AssertNamed),
                (frame: 37, do: Click(widget: \"Project Settings/action/gameplay/binding 1/Rebind\")),
                (frame: 42, do: AssertNamed),
                (frame: 43, do: Click(widget: \"Project Settings/listening/Cancel\")),
                (frame: 48, do: AssertWidget(widget: \"Project Settings/listening/Cancel\", exists: false)),
                (frame: 48, do: AssertWidget(widget: \"Project Settings/action/Triggers\", exists: false)),
                (frame: 49, do: Click(widget: \"Project Settings/action/Advanced\")),
                (frame: 53, do: Click(widget: \"Project Settings/action/Triggers\")),
                (frame: 57, do: MoveTo(Widget(\"Project Settings/action/Triggers\"))),
                (frame: 58, do: Scroll(-20)),
                (frame: 62, do: AssertNamed),
                (frame: 62, do: AssertWidget(widget: \"Project Settings/action/Triggers/add\")),
                (frame: 63, do: Scroll(20)),
                (frame: 67, do: Click(widget: \"Project Settings/action/gameplay/binding 1/details\")),
                (frame: 72, do: Click(widget: \"Project Settings/action/gameplay/binding 1/details/modifiers/add\")),
                (frame: 77, do: AssertNamed),
                (frame: 78, do: Click(widget: \"Project Settings/action/gameplay/binding 1/details/modifiers/add/Dead zone\")),
                (frame: 83, do: AssertNamed),
            ])",
            ),
        );
        let paths = paths(&tree);
        for known in [
            "Project Settings/action/Value type/2 axes",
            "Project Settings/action/gameplay/binding 1/input",
            "Project Settings/action/gameplay/binding 1/details/modifiers/1/Dead zone/Inner",
        ] {
            assert!(
                paths.contains(&known),
                "no widget '{known}' among {paths:#?}"
            );
        }
    }

    /// Steps that click each of `categories` in the settings window
    /// `window` and check its page, from `frame`: five frames each.
    fn each_category(window: &str, categories: &[&str], frame: u64) -> String {
        let mut steps = String::new();
        for (i, category) in categories.iter().enumerate() {
            let at = frame + i as u64 * 5;
            // `checked` shows that the page did change.
            steps += &format!(
                "(frame: {at}, do: Click(widget: \"{window}/categories/{category}\")),
                 (frame: {after}, do: AssertWidget(widget: \"{window}/categories/{category}\", checked: true)),
                 (frame: {after}, do: AssertNamed),",
                after = at + 4
            );
        }
        steps
    }

    /// Editor Preferences and Project Settings, page by page. The Plugins
    /// page of Project Settings is the plugin manager.
    #[test]
    fn the_settings_windows_are_named() {
        if vulkan_support().is_none() {
            return;
        }
        let preferences = ["General", "Viewport", "Keyboard Shortcuts", "Graph"];
        let project = ["Project", "World", "Networking", "Input", "Plugins"];
        for (name, menu, item, window, categories, known) in [
            (
                "walk-preferences",
                "Edit",
                "Editor Preferences…",
                "Editor Preferences",
                &preferences[..],
                [
                    "Editor Preferences/Wire style/Manhattan",
                    "Editor Preferences/Smallest zoom",
                ],
            ),
            (
                "walk-project-settings",
                "File",
                "Project Settings…",
                "Project Settings",
                &project[..],
                [
                    "Project Settings/plugins/physics_rapier",
                    "Project Settings/plugins/physics_rapier/enabled",
                ],
            ),
        ] {
            let steps = format!(
                "(steps: [
                (frame: 3, do: Click(widget: \"menu/{menu}\")),
                (frame: 7, do: Click(widget: \"menu/{menu}/{item}\")),
                (frame: 11, do: AssertNamed),
                {pages}
            ])",
                pages = each_category(window, categories, 12),
            );
            let frames = 12 + categories.len() as u64 * 5 + 2;
            let tree = dump(name, &frames.to_string(), Some(&steps));
            let paths = paths(&tree);
            for path in known {
                assert!(paths.contains(&path), "no widget '{path}' among {paths:#?}");
            }
        }
    }

    /// The dialogs: Build Game, the command palette, Save Scene As, a
    /// toast, and Import, which a dropped model file opens. Then the tab of a clip.
    /// Each is opened, checked and closed without its action.
    #[test]
    fn the_dialogs_are_named() {
        if vulkan_support().is_none() {
            return;
        }
        let steps = "(steps: [
            (frame: 3, do: Click(widget: \"menu/File\")),
            (frame: 7, do: Click(widget: \"menu/File/Build Game…\")),
            (frame: 12, do: AssertNamed),
            (frame: 12, do: AssertWidget(widget: \"Build Game/Target/Single-player game\", checked: true)),
            (frame: 13, do: Tap(key: Escape)),
            (frame: 15, do: AssertWidget(widget: \"Build Game\", exists: false)),

            (frame: 18, do: Click(widget: \"toolbar/search\")),
            (frame: 23, do: AssertNamed),
            (frame: 24, do: Type(\"Save Scene As\")),
            (frame: 27, do: AssertWidget(widget: \"command palette/Save Scene As…\", checked: true)),
            (frame: 28, do: Tap(key: Enter)),
            (frame: 34, do: AssertNamed),
            (frame: 34, do: AssertWidget(widget: \"Save Scene As/name\", value: \"locomotion_demo\")),
            (frame: 35, do: Click(widget: \"Save Scene As/Cancel\")),

            // What cannot be done in play mode answers with a toast.
            (frame: 40, do: Click(widget: \"toolbar/play\")),
            (frame: 44, do: Tap(key: F1)),
            (frame: 46, do: MoveTo(At(640, 300))),
            (frame: 48, do: Tap(key: KeyS, with: [ControlLeft])),
            (frame: 54, do: AssertNamed),
            (frame: 54, do: AssertWidget(widget: \"toasts/1\")),
            (frame: 55, do: Click(widget: \"toasts/1/close\")),
            (frame: 57, do: Tap(key: F5)),
            (frame: 60, do: AssertWidget(widget: \"toasts/1\", exists: false)),

            (frame: 61, do: DropFiles([\"content/Defeated.fbx\"])),
            (frame: 68, do: AssertNamed),
            (frame: 68, do: AssertWidget(widget: \"Import Model/Compute tangents\")),
            (frame: 69, do: Click(widget: \"Import Model/Cancel\")),
            (frame: 74, do: AssertWidget(widget: \"Import Model\", exists: false)),

            // The clips of a model are opened from the Assets tab.
            (frame: 75, do: Click(widget: \"dock/tabs/assets\")),
            (frame: 79, do: AssertWidget(widget: \"dock/tabs/assets\", checked: true)),
            (frame: 80, do: Click(widget: \"dock/assets/search\")),
            (frame: 84, do: Type(\"Defeated.fbx\")),
            (frame: 86, do: RightClick(widget: \"dock/assets/items/Defeated.fbx\")),
            (frame: 91, do: Click(widget: \"dock/assets/items/Defeated.fbx/context/Open Animation\")),
            (frame: 98, do: AssertNamed),
            (frame: 99, do: Click(widget: \"dock/clip:Defeated.fbx/Markers/Add Marker\")),
            (frame: 104, do: AssertNamed),
            (frame: 104, do: AssertWidget(widget: \"dock/clip:Defeated.fbx/Markers/markers/1/time\")),
        ])";
        dump("walk-dialogs", "108", Some(steps));
    }

    /// The tabs that a double click on a material, a texture, a sound and an animation opens.
    #[test]
    fn the_tabs_of_assets_are_named() {
        if vulkan_support().is_none() {
            return;
        }
        let assets = [
            ("materials|floor.material", "material", "Surface/Roughness"),
            ("models|Duck_red.matinst", "material", "Parent/open parent"),
            ("textures|sprite.png", "texture", "1:1"),
            ("sounds|gold.mp3", "sound", "Listen/Volume"),
            ("anims|Walking.anim", "clip", "Markers/markers/4/delete"),
        ];
        let mut steps = String::from("(steps: [");
        for ((item, kind, widget), at) in assets.iter().zip((0..).map(|n| 8 + n * 35)) {
            let name = item.rsplit('|').next().unwrap_or(item);
            steps += &format!(
                "(frame: {}, do: Click(widget: \"dock/tabs/viewport:0\")),
                 (frame: {}, do: Click(widget: \"dock/assets/search\")),
                 (frame: {}, do: Tap(key: KeyA, with: [ControlLeft])),
                 (frame: {}, do: Type({name:?})),
                 (frame: {}, do: DoubleClick(widget: \"dock/assets/items/{item}\")),
                 (frame: {}, do: AssertNamed),
                 (frame: {}, do: AssertWidget(widget: \"dock/{kind}:{item}/{widget}\")),",
                at - 5,
                at,
                at + 4,
                at + 6,
                at + 10,
                at + 28,
                at + 28,
            );
        }
        steps += "])";
        dump("walk-asset-tabs", "180", Some(&steps));
    }

    /// What is behind the start screen gets no key and no click, and the
    /// screen itself is used without the mouse.
    #[test]
    fn the_start_screen_keeps_the_keys() {
        if vulkan_support().is_none() {
            return;
        }
        const GRAPH: &str = "graph:graphs|runner_demo.graph";
        let steps = format!(
            "(steps: [
            {open}
            // Behind it: a graph, and an asset that is selected.
            // Beside a graph the bottom panel is hidden.
            (frame: 21, do: Tap(key: Space, with: [ControlLeft])),
            (frame: 26, do: Click(widget: \"dock/assets/items/graphs|runner_demo.graph\")),
            (frame: 30, do: Click(widget: \"menu/File\")),
            (frame: 35, do: Click(widget: \"menu/File/Start Screen\")),
            (frame: 40, do: Tap(key: Delete)),
            (frame: 44, do: AssertWidget(widget: \"dock/assets/Delete Asset/Cancel\", exists: false)),
            (frame: 44, do: AssertWidget(widget: \"dock/tabs/{GRAPH}\", checked: true)),
            // A new comment in the graph would take the keys that follow.
            (frame: 44, do: MoveTo(At(640, 300))),
            (frame: 46, do: Tap(key: KeyC, with: [ShiftLeft])),
            (frame: 50, do: Tap(key: F5)),
            (frame: 54, do: AssertWidget(widget: \"toolbar/stop\", enabled: false)),
            // Basic has the keyboard: Empty, Open Scene, Project Settings, Component Help,
            // the check box, the scene that is open. Its tab comes to the front.
            (frame: 57, do: Tap(key: Tab)),
            (frame: 59, do: Tap(key: Tab)),
            (frame: 61, do: Tap(key: Tab)),
            (frame: 63, do: Tap(key: Tab)),
            (frame: 65, do: Tap(key: Tab)),
            (frame: 67, do: Tap(key: Tab)),
            (frame: 69, do: Tap(key: Enter)),
            (frame: 73, do: AssertWidget(widget: \"Start/new scene/Basic\", exists: false)),
            (frame: 73, do: AssertWidget(widget: \"dock/tabs/viewport:0\", checked: true)),
            (frame: 73, do: AssertWidget(widget: \"dock/tabs/viewport:1\", exists: false)),
        ])",
            open = open_asset(8, "graphs/runner_demo.graph"),
        );
        dump("start-screen-keys", "76", Some(&steps));
    }

    /// Step Frame lets a paused game go on for one step of the physics, and it is paused again.
    #[test]
    fn a_paused_game_goes_one_step() {
        if vulkan_support().is_none() {
            return;
        }
        let place_after = |query: &str| {
            let dir = scratch(&format!("step-{}", query.len()));
            let steps = format!(
                "(steps: [
                (frame: 3, do: Click(widget: \"dock/hierarchy/entities/BouncyBox\")),
                (frame: 8, do: Tap(key: F5)),
                (frame: 12, do: Tap(key: F6)),
                (frame: 16, do: Tap(key: KeyP, with: [ControlLeft, ShiftLeft])),
                (frame: 20, do: Type(\"{query}\")),
                (frame: 23, do: Tap(key: Enter)),
                (frame: 30, do: AssertWidget(widget: \"dock/viewport:0/play state\", text: \"Paused\")),
            ])"
            );
            let file = dir.join("ui.json");
            let mut command = client();
            command.args(["--scene", "scenes/main.scene", "--size", "1280x720"]);
            command.args(["--frames", "32", "--dump-ui"]).arg(&file);
            let replay = write(&dir, "steps.replay.ron", &steps);
            let output = command.arg("--replay").arg(replay).output();
            let output = output.expect("the client starts");
            assert!(output.status.success(), "{}", stderr(&output));
            let tree = std::fs::read(&file).expect("the dump");
            let tree: serde_json::Value = serde_json::from_slice(&tree).expect("JSON");
            let widgets = tree["widgets"].as_array().expect("widgets");
            // In play mode it is one text.
            let is_place = |it: &&serde_json::Value| {
                let path = it["path"].as_str().unwrap_or_default();
                path.starts_with("dock/inspector/Transform/Position")
            };
            let place: Vec<String> = widgets
                .iter()
                .filter(is_place)
                .map(|it| it.to_string())
                .collect();
            assert!(!place.is_empty());
            place
        };
        // The second one is no command, so nothing is done.
        let (stepped, stayed) = (place_after("step frame"), place_after("no such thing"));
        assert_ne!(stepped, stayed);
        assert_eq!(stayed, place_after("nor this"));
    }

    /// The two palettes are never open together, and one that closed leaves
    /// the keyboard to the editor.
    #[test]
    fn one_palette_at_a_time() {
        if vulkan_support().is_none() {
            return;
        }
        let steps = "(steps: [
            (frame: 3, do: Click(widget: \"dock/hierarchy/entities/Floor\")),
            (frame: 8, do: Click(widget: \"menu/File\")),
            (frame: 13, do: Click(widget: \"menu/File/Open Scene…\")),
            (frame: 18, do: AssertWidget(widget: \"open scene/search\")),
            (frame: 19, do: Tap(key: KeyP, with: [ControlLeft, ShiftLeft])),
            (frame: 23, do: AssertWidget(widget: \"open scene/search\", exists: false)),
            (frame: 23, do: AssertWidget(widget: \"command palette/search\")),
            (frame: 24, do: Type(\"Open Scene\")),
            (frame: 26, do: Tap(key: Enter)),
            (frame: 30, do: AssertWidget(widget: \"command palette/search\", exists: false)),
            // Open already, with the selection it had.
            (frame: 30, do: Type(\"locomotion_demo\")),
            (frame: 33, do: Tap(key: Enter)),
            (frame: 37, do: AssertWidget(widget: \"open scene/search\", exists: false)),
            (frame: 37, do: AssertWidget(widget: \"dock/hierarchy/entities/Floor\", checked: true)),
            (frame: 38, do: Tap(key: Delete)),
            (frame: 43, do: AssertWidget(widget: \"dock/hierarchy/entities/Floor\", exists: false)),
        ])";
        dump("one-palette", "45", Some(steps));
    }

    /// What has no mesh has a mark in the 3D view that selects it. One that is locked keeps its
    /// mark and is not picked, one that is hidden has none, and a game that runs draws none.
    #[test]
    fn marks_are_picked_and_a_game_has_none() {
        if vulkan_support().is_none() {
            return;
        }
        const MARK: &str = "dock/viewport:0/marks/Camera";
        const ROW: &str = "dock/hierarchy/entities/Camera";
        let click = |widget: &str| format!("Click(widget: \"{widget}\")");
        let tap = |key: &str| format!("Tap(key: {key})");
        let has_mark = |yes: bool| format!("AssertWidget(widget: \"{MARK}\", exists: {yes})");
        let is =
            |widget: &str, on: bool| format!("AssertWidget(widget: \"{widget}\", checked: {on})");
        let (eye, lock) = (format!("{ROW}/visible"), format!("{ROW}/locked"));
        let steps = [
            click("dock/hierarchy/search"),
            "Type(\"Camera\")".into(),
            is(ROW, false),
            click(MARK),
            is(ROW, true),
            is(MARK, true),
            tap("Escape"),
            is(ROW, false),
            click(&lock),
            click(MARK),
            is(ROW, false),
            has_mark(true),
            click(&lock),
            click(&eye),
            has_mark(false),
            click(&eye),
            has_mark(true),
            tap("F5"),
            has_mark(false),
            tap("F8"),
            has_mark(false),
            tap("F5"),
            has_mark(true),
            click("dock/viewport:0/view menu"),
            click("dock/viewport:0/view menu/Icons"),
            has_mark(false),
        ];
        let frames = 3 + 7 * steps.len();
        let steps = steps.iter().enumerate();
        let steps = steps.map(|(at, step)| format!("(frame: {}, do: {step}),", 3 + 7 * at));
        let text = format!("(steps: [{}])", steps.collect::<Vec<_>>().join("\n"));
        dump("marks", &frames.to_string(), Some(&text));
    }

    /// What is changed in the Inspector while the game runs is back at Stop. Keep makes it one
    /// step of undo of the scene, and Escape, or the next Play, lets it go.
    #[test]
    fn a_value_of_a_running_game_can_be_kept() {
        if vulkan_support().is_none() {
            return;
        }
        const CHIP: &str = "dock/viewport:0/play changes";
        let value = "dock/inspector/Directional Light/Intensity";
        let is = |text: &str| format!("AssertWidget(widget: \"{value}\", value: \"{text}\")");
        let is_there =
            |widget: &str, yes: bool| format!("AssertWidget(widget: \"{widget}\", exists: {yes})");
        let click = |widget: &str| format!("Click(widget: \"{widget}\")");
        let play = || "Tap(key: F5)".to_string();
        let set_in_game = || {
            [
                play(),
                "Tap(key: F8)".into(),
                format!("DoubleClick(widget: \"{value}\")"),
                "Tap(key: KeyA, with: [ControlLeft])".into(),
                "Type(\"9\")".into(),
                "Tap(key: Enter)".into(),
                is("9.0"),
            ]
        };
        let step = |key: &str| format!("Tap(key: {key}, with: [ControlLeft])");
        let steps = [
            vec![
                click("dock/hierarchy/search"),
                "Type(\"Sun\")".into(),
                click("dock/hierarchy/entities/Sun"),
                is("4.0"),
            ],
            set_in_game().into(),
            // The undo of the game, and not that of the scene.
            vec![step("KeyZ"), is("4.0"), step("KeyY"), is("9.0")],
            vec![is_there("status/unsaved", false), play()],
            vec![is("4.0"), is_there(CHIP, true)],
            vec!["Tap(key: Escape)".into(), is_there(CHIP, false), is("4.0")],
            set_in_game().into(),
            vec![play(), is_there(CHIP, true), play(), play()],
            vec![is_there(CHIP, false), is("4.0")],
            set_in_game().into(),
            vec![play(), is_there("status/unsaved", false)],
            vec![
                click("dock/viewport:0/Show"),
                click("Changed While Playing/Keep"),
            ],
            vec![
                is("9.0"),
                is_there(CHIP, false),
                is_there("dock/viewport:0/kept changes", true),
                is_there("status/unsaved", true),
            ],
            vec![step("KeyZ"), is("4.0"), is_there("status/unsaved", false)],
            vec![step("KeyY"), is("9.0")],
        ];
        let steps: Vec<_> = steps.concat();
        let frames = 3 + 7 * steps.len();
        let steps = steps.iter().enumerate();
        let steps = steps.map(|(at, step)| format!("(frame: {}, do: {step}),", 3 + 7 * at));
        let steps = steps.collect::<Vec<_>>().join("\n");
        let text = format!("(steps: [{steps}])");
        dump("keep-after-play", &frames.to_string(), Some(&text));
    }

    /// The popups of the default layout: a tab's menu, the play settings,
    /// the Hierarchy's rename field, the Inspector's Add Component menu and
    /// a colour picker.
    #[test]
    fn the_popups_of_the_default_layout_are_named() {
        if vulkan_support().is_none() {
            return;
        }
        dump(
            "walk-popups",
            "62",
            Some(
                "(steps: [
                (frame: 3, do: RightClick(widget: \"dock/tabs/console\")),
                (frame: 8, do: AssertNamed),
                (frame: 8, do: AssertWidget(widget: \"dock/tabs/console/context/Close\")),
                (frame: 9, do: Tap(key: Escape)),
                // Without the bottom panel nearly every row of the Hierarchy is
                // in view.
                (frame: 13, do: Tap(key: Space, with: [ControlLeft])),
                (frame: 21, do: Click(widget: \"toolbar/play settings\")),
                (frame: 26, do: AssertNamed),
                (frame: 26, do: AssertWidget(widget: \"toolbar/play settings/Mode/Single Player\", checked: true)),
                (frame: 27, do: Tap(key: Escape)),
                (frame: 28, do: MoveTo(Widget(\"dock/hierarchy/entities/Floor\"))),
                (frame: 29, do: Scroll(-20)),
                (frame: 31, do: Click(widget: \"dock/hierarchy/entities/Sun\")),
                (frame: 35, do: Tap(key: F2)),
                (frame: 39, do: AssertNamed),
                (frame: 39, do: AssertWidget(widget: \"dock/hierarchy/entities/Sun/rename\", value: \"Sun\")),
                (frame: 40, do: Tap(key: Escape)),
                (frame: 43, do: Click(widget: \"dock/inspector/add component\")),
                (frame: 49, do: AssertNamed),
                (frame: 49, do: AssertWidget(widget: \"dock/inspector/add component/Mesh Renderer\")),
                (frame: 50, do: Tap(key: Escape)),
                (frame: 53, do: Click(widget: \"dock/inspector/Directional Light/Color\")),
                (frame: 60, do: AssertNamed),
                (frame: 60, do: AssertWidget(widget: \"dock/inspector/Directional Light/Color/hex\", value: \"#FFFFFF\")),
                (frame: 60, do: AssertWidget(widget: \"dock/inspector/Directional Light/Color/r\", value: \"255\")),
            ])",
            ),
        );
    }

    /// The Inspector's sections: the ones the scene has, and each
    /// component the Add Component menu offers. Nothing is saved.
    #[test]
    fn the_inspector_sections_are_named() {
        if vulkan_support().is_none() {
            return;
        }
        // A filter that matches no row hides every section, so the menu's
        // button stays where it is while sections are added behind it.
        let add_all = |steps: &mut String, frame: &mut u64, components: &[&str]| {
            *steps += &format!(
                "(frame: {}, do: Click(widget: \"dock/inspector/filter\")),
                 (frame: {}, do: Type(\"zzz\")),",
                *frame,
                *frame + 4
            );
            *frame += 7;
            for component in components {
                *steps += &format!(
                    "(frame: {}, do: Click(widget: \"dock/inspector/add component\")),
                     (frame: {}, do: Click(widget: \"dock/inspector/add component/{component}\")),",
                    *frame,
                    *frame + 4
                );
                *frame += 8;
            }
            *steps += &format!(
                "(frame: {}, do: Click(widget: \"dock/inspector/filter\")),
                 (frame: {}, do: Tap(key: KeyA, with: [ControlLeft])),
                 (frame: {}, do: Tap(key: Backspace)),
                 (frame: {}, do: AssertNamed),",
                *frame,
                *frame + 3,
                *frame + 5,
                *frame + 9
            );
            *frame += 9;
            for component in components {
                *steps += &format!(
                    "(frame: {}, do: AssertWidget(widget: \"dock/inspector/{component}\")),",
                    *frame
                );
            }
            *frame += 1;
        };
        let mut steps = String::from(
            // Without the bottom panel one scroll shows the rest of the
            // Hierarchy.
            "(frame: 0, do: Tap(key: Space, with: [ControlLeft])),
             (frame: 3, do: Click(widget: \"dock/hierarchy/entities/Floor\")),
             (frame: 8, do: AssertNamed),
             (frame: 9, do: Click(widget: \"dock/inspector/Mesh Renderer/Mesh\")),
             (frame: 15, do: AssertNamed),
             (frame: 15, do: AssertWidget(widget: \"dock/inspector/Mesh Renderer/Mesh/__primitive__|Cube\", checked: true)),
             (frame: 16, do: Tap(key: Escape)),
             (frame: 17, do: MoveTo(Widget(\"dock/hierarchy/entities/Block 11\"))),
             (frame: 18, do: Scroll(-20)),
             // A Sky decides where the sun is, so without it.
             (frame: 20, do: Click(widget: \"dock/hierarchy/entities/Sky\")),
             (frame: 24, do: Tap(key: Delete)),
             (frame: 29, do: Click(widget: \"dock/hierarchy/entities/Sun\")),
             (frame: 33, do: AssertNamed),
             (frame: 33, do: AssertWidget(widget: \"dock/inspector/Directional Light/Direction/y\")),
             (frame: 36, do: Click(widget: \"dock/hierarchy/entities/Camera\")),
             (frame: 41, do: AssertNamed),",
        );
        let mut frame = 42;
        add_all(
            &mut steps,
            &mut frame,
            &[
                "Mesh Renderer",
                "Rigid Body",
                "Collider",
                "Graph Runner",
                "Anim Graph Runner",
                "Audio Emitter",
                "Audio Listener",
                "Static Collision",
                "Character Movement",
                "Player Input",
                "Particle Effect",
            ],
        );
        // A point light cannot share an entity with a camera.
        steps += &format!(
            "(frame: {frame}, do: Click(widget: \"dock/hierarchy/entities/Stair Landing\")),"
        );
        frame += 5;
        add_all(&mut steps, &mut frame, &["Point Light"]);
        // The skeleton is on the Player's child, and no menu adds one. The
        // row is below the panel's edge until it is scrolled. (No entity
        // of this scene has an Animation Player, the one section left out.)
        steps += &format!(
            "(frame: {}, do: Click(widget: \"dock/hierarchy/entities/Player/expand\")),
             (frame: {}, do: MoveTo(Widget(\"dock/hierarchy/entities/Block 21\"))),
             (frame: {}, do: Scroll(-8)),
             (frame: {}, do: Click(widget: \"dock/hierarchy/entities/Character Rig\")),
             (frame: {at}, do: AssertNamed),
             (frame: {at}, do: AssertWidget(widget: \"dock/inspector/Skeleton\")),",
            frame,
            frame + 4,
            frame + 5,
            frame + 8,
            at = frame + 13,
        );
        frame += 14;
        let steps = format!("(steps: [{steps}])");
        dump("walk-inspector", &(frame + 1).to_string(), Some(&steps));
    }

    /// In a low window both sides of the start screen scroll, to what Tab goes
    /// to as well. A click fails on what is out of view.
    #[test]
    fn tab_scrolls_a_low_start_screen() {
        if vulkan_support().is_none() {
            return;
        }
        let steps = r#"(steps: [
            (frame: 3, do: Click(widget: "menu/File")),
            (frame: 7, do: Click(widget: "menu/File/Start Screen")),
            (frame: 12, do: AssertNamed),
            // Basic has the keyboard: Empty, Open Scene, Project Settings.
            (frame: 14, do: Tap(key: Tab)),
            (frame: 16, do: Tap(key: Tab)),
            (frame: 18, do: Tap(key: Tab)),
            (frame: 22, do: MoveTo(Widget("Start/actions/Project Settings…"))),
            // Component Help, the checkbox, the open scene, and the samples in two rows.
            (frame: 22, do: Tap(key: Tab)),
            (frame: 23, do: Tap(key: Tab)),
            (frame: 24, do: Tap(key: Tab)),
            (frame: 25, do: Tap(key: Tab)),
            (frame: 26, do: Tap(key: Tab)),
            (frame: 28, do: Tap(key: Tab)),
            (frame: 32, do: Click(widget: "Start/samples/Graph Demo")),
            (frame: 37, do: AssertWidget(widget: "Start/samples/Graph Demo", exists: false)),
        ])"#;
        let dir = scratch("low-start-screen");
        let mut command = client();
        command
            .args(SCENE)
            .args(["--size", "640x360", "--frames", "39", "--replay"])
            .arg(write(&dir, "steps.replay.ron", steps));
        let output = command.output().expect("the client starts");
        assert!(output.status.success(), "{}", stderr(&output));
    }

    /// Each menu of the menu bar, open.
    #[test]
    fn every_menu_of_the_menu_bar_is_named() {
        if vulkan_support().is_none() {
            return;
        }
        for menu in ["File", "Edit", "View", "Debug", "Help"] {
            let click = format!("(steps: [(frame: 3, do: Click(widget: \"menu/{menu}\"))])");
            let tree = dump(&format!("dump-menu-{menu}"), "9", Some(&click));
            assert_every_widget_is_named(&tree);
            let scope = format!("menu/{menu}/");
            let items = paths(&tree)
                .into_iter()
                .filter(|path| path.starts_with(&scope))
                .count();
            assert!(items > 0, "the {menu} menu is open and has items");
        }
    }
}
