//! What the commands share: building the client, cargo's target directory,
//! and seeing which project files a run wrote.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::at;

/// The repository's root.
pub fn root() -> &'static Path {
    let xtask = Path::new(env!("CARGO_MANIFEST_DIR"));
    xtask.ancestors().nth(2).unwrap_or(xtask)
}

/// The value that `part` of them do not exceed. `None` if there are none.
pub fn nearest_rank<T: Copy>(sorted: &[T], part: f64) -> Option<T> {
    let rank = (sorted.len() as f64 * part).ceil().max(1.0) as usize;
    sorted.get(rank - 1).copied()
}

/// What to build: the client with its debug assertions, or as it ships.
#[derive(Clone, Copy, PartialEq)]
pub enum Profile {
    Dev,
    Release,
}

/// Builds the client and returns the binary. It uses the two commands CI
/// and `ci_local` already run, so nothing is compiled a second time:
/// `-p game_client` alone resolves other dependency features than
/// `--workspace` does.
pub fn build(root: &Path, features: &[String], profile: Profile) -> Result<PathBuf, String> {
    let mut command = cargo();
    command.current_dir(root).arg("build");
    match features {
        [] => command.arg("--workspace"),
        _ => command.args(["-p", "game_client", "--features", &features.join(",")]),
    };
    if profile == Profile::Release {
        command.arg("--release");
    }
    // cargo says on stdout where the binary is; progress and compiler
    // messages still go to the terminal.
    command.args(["--bin", "game", "--message-format=json-render-diagnostics"]);
    command.stdout(Stdio::piped()).stderr(Stdio::inherit());
    let output = command
        .output()
        .map_err(|e| format!("cargo did not start: {e}"))?;
    if !output.status.success() {
        return Err(format!("building the client failed ({})", output.status));
    }
    let game = built_binary(&String::from_utf8_lossy(&output.stdout), "game")
        .ok_or("cargo built no `game` binary")?;
    // It would read that and not `content/`.
    for pak in [game.with_file_name("game.pak"), root.join("game.pak")] {
        if pak.exists() {
            return Err(format!("{} is in the way: remove it", pak.display()));
        }
    }
    Ok(game)
}

/// The executable of a program, from cargo's JSON build messages.
fn built_binary(messages: &str, name: &str) -> Option<PathBuf> {
    let messages = messages
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok());
    messages
        .filter(|m: &serde_json::Value| m["target"]["name"] == name)
        .filter_map(|m| Some(PathBuf::from(m["executable"].as_str()?)))
        .next_back()
}

/// Runs a command of the program of `crates/cook`, which is made with the engine;
/// xtask is not. Whether it succeeded.
pub fn cook(what: &str, args: &[String]) -> Result<bool, String> {
    let cook = build_tool("cook", "cook", false)?;
    let mut command = Command::new(&cook);
    command.current_dir(root()).arg(what).args(args);
    let status = command
        .status()
        .map_err(|e| format!("{}: {e}", cook.display()))?;
    Ok(status.success())
}

/// Builds a program of the workspace and returns it. In the dev profile with the features of the
/// whole workspace, as [`build`] does: with those of its package alone the engine would be
/// compiled once more.
pub fn build_tool(package: &str, bin: &str, release: bool) -> Result<PathBuf, String> {
    let mut command = cargo();
    command.current_dir(root());
    match release {
        true => command.args(["build", "-p", package, "--release"]),
        false => command.args(["build", "--workspace"]),
    };
    command.args(["--bin", bin]);
    command.arg("--message-format=json-render-diagnostics");
    command.stderr(Stdio::inherit());
    let output = command.output().map_err(|e| format!("cargo: {e}"))?;
    if !output.status.success() {
        return Err(format!("building {bin} failed ({})", output.status));
    }
    built_binary(&String::from_utf8_lossy(&output.stdout), bin)
        .ok_or_else(|| format!("cargo built no `{bin}`"))
}

pub fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

pub fn target_dir(root: &Path) -> Result<PathBuf, String> {
    let output = cargo()
        .current_dir(root)
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .output()
        .map_err(|e| format!("cargo did not start: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("cargo metadata failed: {}", stderr.trim()));
    }
    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).map_err(|e| format!("cargo metadata: {e}"))?;
    match metadata["target_directory"].as_str() {
        Some(dir) => Ok(PathBuf::from(dir)),
        None => Err("cargo metadata names no target directory".into()),
    }
}

/// Every file under `dir` with its size and modification time: enough to
/// see that a run wrote one.
pub type Files = BTreeMap<PathBuf, (u64, Option<std::time::SystemTime>)>;

fn files_of(root: &Path) -> Result<Files, String> {
    let mut files = Files::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).map_err(at(&dir))? {
            let path = entry.map_err(at(&dir))?.path();
            let meta = fs::metadata(&path).map_err(at(&path))?;
            if meta.is_dir() {
                pending.push(path);
            } else {
                // Named from `root`, which is how a failure reports it.
                let name = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
                files.insert(name, (meta.len(), meta.modified().ok()));
            }
        }
    }
    Ok(files)
}

/// What a scripted run must leave as it found it: everything under
/// `content/`, and the settings files beside it (`project.ron`, the layout and the
/// window files), which Project Settings ▸ Save and its like write.
pub fn project_files(root: &Path) -> Result<Files, String> {
    let folder = Path::new("content");
    let there = files_of(&root.join(folder))?.into_iter();
    let mut files: Files = there
        .map(|(name, stamp)| (folder.join(name), stamp))
        .collect();
    for entry in fs::read_dir(root).map_err(at(root))? {
        let path = entry.map_err(at(root))?.path();
        if path.extension().is_none_or(|ext| ext != "ron") {
            continue;
        }
        // Only now is the file looked at: nothing else in the root (a
        // dangling link, a build's temporary file) can stop the check.
        let meta = fs::metadata(&path).map_err(at(&path))?;
        if meta.is_file() {
            let name = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
            files.insert(name, (meta.len(), meta.modified().ok()));
        }
    }
    Ok(files)
}

/// Copies what the client reads of a project to a new folder, for a run that
/// writes there: the files that [`project_files`] lists, and the editor's icons.
pub fn copy_project(root: &Path, to: &Path) -> Result<(), String> {
    copy_files(root, to)?;
    let icons = Path::new("engine/icons");
    let there = files_of(&root.join(icons))?.into_keys();
    copy(root, to, there.map(|name| icons.join(name)))
}

/// The same without the icons, for a game.
pub fn copy_files(root: &Path, to: &Path) -> Result<(), String> {
    match fs::remove_dir_all(to) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(at(to)(e)),
        _ => {}
    }
    copy(root, to, project_files(root)?.into_keys())
}

/// The client reads a preset in the folder that it is started in.
pub fn take_preset(name: &str, folder: &Path) -> Result<(), String> {
    copy(root(), folder, [format!("presets/{name}.ron").into()])
}

fn copy(root: &Path, to: &Path, files: impl IntoIterator<Item = PathBuf>) -> Result<(), String> {
    for name in files {
        let (from, to) = (root.join(&name), to.join(&name));
        if let Some(folder) = to.parent() {
            fs::create_dir_all(folder).map_err(at(folder))?;
        }
        fs::copy(&from, &to).map_err(at(&from))?;
    }
    Ok(())
}

/// The files that were added, removed or written between two listings.
pub fn changed_files(before: &Files, after: &Files) -> Vec<String> {
    let mut changed: Vec<String> = before
        .iter()
        .filter(|(path, was)| after.get(*path) != Some(was))
        .chain(after.iter().filter(|(path, _)| !before.contains_key(*path)))
        .map(|(path, _)| path.display().to_string())
        .collect();
    changed.sort();
    changed.dedup();
    changed
}

/// The CPU, for telling machines apart: lavapipe compiles for it, and a
/// frame's CPU time is its.
pub fn cpu_model() -> String {
    let info = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let model = info
        .lines()
        .find_map(|line| line.strip_prefix("model name")?.split(':').nth(1))
        .map(str::to_string);
    // Windows has no such file, and keeps the name in the registry.
    let model = model.or_else(|| {
        let key = r"HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0";
        let query = ["query", key, "/v", "ProcessorNameString"];
        let output = Command::new("reg").args(query).output().ok()?;
        let answer = String::from_utf8_lossy(&output.stdout).into_owned();
        Some(answer.split("REG_SZ").nth(1)?.trim().to_string())
    });
    model.as_deref().unwrap_or("unknown CPU").trim().to_string()
}

/// `None` when the file does not exist.
pub fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(at(path)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(at(path)(e)),
    }
}

pub fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    fs::write(path, text + "\n").map_err(at(path))
}

/// An empty folder for one test.
#[cfg(test)]
pub fn scratch(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xtask_{test}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("a scratch directory");
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_binary_is_the_one_cargo_reports() {
        let messages = r#"{"reason":"compiler-artifact","target":{"name":"rust_engine"},"executable":null}
not json
{"reason":"compiler-artifact","target":{"name":"game"},"executable":"/t/x86_64/debug/game"}
{"reason":"build-finished","success":true}"#;
        assert_eq!(
            built_binary(messages, "game"),
            Some(PathBuf::from("/t/x86_64/debug/game"))
        );
        assert_eq!(
            built_binary(r#"{"reason":"build-finished","success":true}"#, "game"),
            None
        );
    }

    /// What `verify` uses to see that a replay saved over tracked content.
    #[test]
    fn a_file_a_run_wrote_added_or_removed_is_named() {
        let dir = scratch("content");
        fs::create_dir_all(dir.join("scenes")).expect("a directory");
        let write = |name: &str, text: &str| fs::write(dir.join(name), text).expect("writable");
        write("scenes/kept.scene", "same");
        write("scenes/saved.scene", "before");
        write("removed.graph", "x");
        let before = files_of(&dir).expect("listed");
        assert_eq!(changed_files(&before, &before), Vec::<String>::new());

        // A different length, so the test does not rest on the clock.
        write("scenes/saved.scene", "after a save");
        write("new.curve", "y");
        fs::remove_file(dir.join("removed.graph")).expect("removable");
        let after = files_of(&dir).expect("listed");
        let changed = changed_files(&before, &after);
        let saved = Path::new("scenes")
            .join("saved.scene")
            .display()
            .to_string();
        assert_eq!(changed, ["new.curve", "removed.graph", saved.as_str()]);
    }

    #[test]
    fn a_copy_has_the_files_of_the_project_and_no_others() {
        let dir = scratch("copy");
        let (root, copy) = (dir.join("project"), dir.join("copy"));
        for (name, text) in [
            ("content/scenes/a.scene", "scene"),
            ("engine/icons/a.svg", "icon"),
            ("project.ron", "()"),
            ("notes.txt", "x"),
        ] {
            let file = root.join(name);
            fs::create_dir_all(file.parent().expect("a folder")).expect("a directory");
            fs::write(file, text).expect("writable");
        }
        // What an earlier run wrote there is gone.
        fs::create_dir_all(copy.join("content")).expect("a directory");
        fs::write(copy.join("content/old.scene"), "old").expect("writable");
        copy_project(&root, &copy).expect("copied");
        let there: Vec<_> = files_of(&copy).expect("listed").into_keys().collect();
        let expected = [
            "content/scenes/a.scene",
            "engine/icons/a.svg",
            "project.ron",
        ];
        assert_eq!(there, expected.map(PathBuf::from));
        let _ = fs::remove_dir_all(&dir);
    }

    /// The settings files beside `content/` are watched too, and nothing
    /// else there is.
    #[test]
    fn a_settings_file_a_run_wrote_is_named() {
        let root = scratch("project");
        fs::create_dir_all(root.join("content")).expect("a directory");
        fs::create_dir_all(root.join("target")).expect("a directory");
        let write = |name: &str, text: &str| fs::write(root.join(name), text).expect("writable");
        write("content/a.scene", "scene");
        write("project.ron", "()");
        write("target/build.ron", "()");
        write("notes.txt", "x");
        let before = project_files(&root).expect("listed");

        write("project.ron", "(name: \"saved\")");
        write("target/build.ron", "(changed: true)");
        write("notes.txt", "changed");
        let after = project_files(&root).expect("listed");
        let changed: Vec<PathBuf> = changed_files(&before, &after)
            .into_iter()
            .map(PathBuf::from)
            .collect();
        assert_eq!(changed, [PathBuf::from("project.ron")]);
        let _ = fs::remove_dir_all(&root);
    }
}
