//! The editor in a small project of its own, for tests that save files or
//! need a scene short enough to see whole.

use super::{client, repo_root, scratch, stderr};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// Frames between two steps: enough for a click to land and a dialog or a
/// panel to open.
const GAP: u64 = 8;

/// A project directory with one scene, its model, and `files` of the real content.
pub fn project(name: &str, files: &[&str]) -> PathBuf {
    let dir = scratch(name);
    for file in [
        "input/default.input",
        "scenes/demo.scene",
        // The one the game starts with: without it Project Settings cannot be saved.
        "scenes/main.scene",
        "models/Duck.glb",
        "models/Duck.glb.import",
    ]
    .iter()
    .chain(files)
    {
        let to = dir.join("content").join(file);
        std::fs::create_dir_all(to.parent().expect("a folder")).expect("writable");
        std::fs::copy(repo_root().join("content").join(file), to).expect(file);
    }
    dir
}

/// The editor on `project`'s scene, driven by `steps`.
pub fn editor(project: &Path, steps: &[&str]) -> Command {
    let mut command = editor_on("scenes/demo.scene", project, steps);
    command.current_dir(project);
    command
}

/// The editor in the repository on one of its scenes, driven by `steps`. The
/// script goes into `project`. The lines of one step are all on its frame.
pub fn editor_on(scene: &str, project: &Path, steps: &[&str]) -> Command {
    let script: Vec<String> = (1..)
        .zip(steps)
        .flat_map(|(n, step)| step.lines().map(move |line| (n * GAP, line)))
        .map(|(frame, line)| format!("(frame: {frame}, do: {line}),"))
        .collect();
    let replay = project.join("steps.replay.ron");
    std::fs::write(&replay, format!("(steps: [{}])", script.join("\n"))).expect("writable");
    let mut command = client();
    command
        .args(["--scene", scene, "--size", "1280x720"])
        .args(["--frames", &((steps.len() as u64 + 2) * GAP).to_string()])
        .arg("--replay")
        .arg(replay)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

pub fn run(project: &Path, steps: &[&str]) -> Output {
    let output = editor(project, steps).output().expect("the client starts");
    assert!(output.status.success(), "{}", stderr(&output));
    output
}

pub fn content(project: &Path, file: &str) -> String {
    std::fs::read_to_string(project.join("content").join(file)).expect(file)
}
