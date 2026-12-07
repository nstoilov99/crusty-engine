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
                (frame: 3, do: AssertWidget(widget: \"File/Exit\", exists: false)),
                (frame: 4, do: Click(widget: \"File\")),
                (frame: 8, do: AssertWidget(widget: \"File/Exit\", enabled: true)),
                (frame: 8, do: Capture(\"menu\")),
                (frame: 9, do: Tap(key: Escape)),
                (frame: 12, do: AssertWidget(widget: \"File/Exit\", exists: false)),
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
                "Click(widget: \"File/Exxit\")",
                "'File/Exxit': no such widget",
            ),
            (
                "assert",
                "AssertWidget(widget: \"dock/tabs/console\", checked: false)",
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
            assert!(!output.status.success(), "{name} should fail");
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
}
