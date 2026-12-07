//! `cargo xtask verify`: runs every visual scenario headless and compares
//! what it captured with the goldens in `tests/visual/golden/`.
//!
//! Counters are compared exactly on every system. Images are compared on
//! Linux only, with Mesa's lavapipe: that is the reference platform, and its
//! version is recorded in `reference.json` beside the goldens.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use golden_image::{Image, compare, read_png, write_png};
use serde::{Deserialize, Serialize};

use crate::at;
use crate::scenario::{self, Scenario};

const NO_GOLDEN: &str = "no golden yet; look at the capture, then run with --bless";

/// Whether this system's images can be compared with the goldens.
const REFERENCE_PLATFORM: bool = cfg!(target_os = "linux");

/// The driver the goldens were made with, as the client reports it.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Reference {
    device: String,
    driver: String,
}

/// One frame's entry in a `counters.json`. The client names the image file;
/// the golden keeps only the frame and its counters.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct FrameCounters {
    frame: u32,
    #[serde(default, skip_serializing)]
    image: String,
    counters: BTreeMap<String, serde_json::Value>,
}

/// The parts of the client's `counters.json` that are compared.
#[derive(Debug, Deserialize)]
struct Capture {
    #[serde(flatten)]
    reference: Reference,
    frames: Vec<FrameCounters>,
}

/// Where one scenario's captures and goldens are.
struct Dirs {
    out: PathBuf,
    golden: PathBuf,
}

/// What [`check`] does with a run.
#[derive(Clone, Copy)]
struct Mode {
    /// Whatever differs replaces its golden instead of failing.
    bless: bool,
    /// False off the reference platform, where only counters are compared.
    images: bool,
}

#[derive(Debug, PartialEq)]
struct Options {
    bless: bool,
    names: Vec<String>,
}

impl Options {
    fn parse(args: &[String], reference_platform: bool) -> Result<Self, String> {
        let (flags, names): (Vec<_>, Vec<_>) =
            args.iter().cloned().partition(|a| a.starts_with('-'));
        if let Some(unknown) = flags.iter().find(|flag| *flag != "--bless") {
            return Err(format!("unknown option {unknown}\n{}", crate::USAGE));
        }
        let bless = flags.iter().any(|flag| flag == "--bless");
        if bless && !reference_platform {
            return Err(
                "goldens are blessed on Linux with Mesa's lavapipe, the reference platform".into(),
            );
        }
        Ok(Self { bless, names })
    }

    /// The scenarios asked for, grouped by feature set so each is built once.
    fn select(&self, all: Vec<Scenario>) -> Result<Groups, String> {
        if let Some(unknown) = self
            .names
            .iter()
            .find(|n| all.iter().all(|s| s.name != **n))
        {
            let known: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
            return Err(format!(
                "no scenario is called {unknown}; there are: {}",
                known.join(", ")
            ));
        }
        let mut groups = Groups::new();
        for scenario in all {
            if self.names.is_empty() || self.names.contains(&scenario.name) {
                groups
                    .entry(scenario.features.clone())
                    .or_default()
                    .push(scenario);
            }
        }
        Ok(groups)
    }
}

/// The scenarios to run, by the features the client is built with.
type Groups = BTreeMap<Vec<String>, Vec<Scenario>>;

/// `Ok(false)` when a scenario failed; `Err` when nothing could be compared.
pub fn run(args: &[String]) -> Result<bool, String> {
    let options = Options::parse(args, REFERENCE_PLATFORM)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let groups = options.select(scenario::load_all(&root.join("tests/visual"))?)?;
    let golden_root = root.join("tests/visual/golden");
    let reference_file = golden_root.join("reference.json");
    let mut recorded: Option<Reference> = read_json(&reference_file)?;
    let blessing_all = options.bless && options.names.is_empty();
    let out_root = target_dir(&root)?.join("visual");
    if options.names.is_empty() {
        // A full run leaves nothing of an earlier one for CI to upload.
        let _ = fs::remove_dir_all(&out_root);
    }

    let mut announced = false;
    // A new driver is recorded once every golden has been blessed on it.
    let mut new_reference: Option<Reference> = None;
    let (mut failed, mut total) = (0, 0);
    for (features, scenarios) in &groups {
        let client = build(&root, features)?;
        for scenario in scenarios {
            total += 1;
            println!("\n{}", scenario.name);
            let dirs = Dirs {
                out: out_root.join(&scenario.name),
                golden: golden_root.join(&scenario.name),
            };
            // A replay can reach a Save: it must leave the project alone.
            let before = match &scenario.replay {
                Some(_) => Some(project_files(&root)?),
                None => None,
            };
            let captured = capture(&root, &client, scenario, &dirs.out);
            let changed = match &before {
                Some(before) => changed_files(before, &project_files(&root)?),
                None => Vec::new(),
            };
            // Reported whether or not the run itself finished.
            if !changed.is_empty() {
                println!("  FAILED  the run changed {}", changed.join(", "));
            }
            let capture = match captured {
                Ok(capture) if changed.is_empty() => capture,
                Ok(_) => {
                    failed += 1;
                    continue;
                }
                Err(message) => {
                    println!("  FAILED  {message}");
                    failed += 1;
                    continue;
                }
            };
            if REFERENCE_PLATFORM {
                let Reference { device, driver } = &capture.reference;
                if !std::mem::replace(&mut announced, true) {
                    println!("  on {device}, {driver}, {}", cpu_model());
                }
                if check_reference(recorded.as_ref(), &capture.reference, blessing_all)? {
                    recorded = Some(capture.reference.clone());
                    new_reference = recorded.clone();
                }
            }
            let mode = Mode {
                bless: options.bless,
                images: REFERENCE_PLATFORM,
            };
            if !check(scenario, &capture.frames, &dirs, mode)? {
                failed += 1;
            }
        }
    }

    if let Some(reference) = &new_reference {
        // Left as it was when a scenario failed: its goldens are still the
        // old driver's, and the next run must ask for the full bless again.
        if failed == 0 {
            write_json(&reference_file, reference)?;
            let Reference { device, driver } = reference;
            println!("\nreference.json now records {driver} on {device}");
        } else {
            println!("\nreference.json was not updated: bless every scenario again");
        }
    }
    println!(
        "\n{failed} of {total} scenarios failed. Captures are in {}",
        out_root.display()
    );
    Ok(failed == 0)
}

/// Compares one finished run with its goldens and prints a line per check.
fn check(
    scenario: &Scenario,
    actual: &[FrameCounters],
    dirs: &Dirs,
    Mode { bless, images }: Mode,
) -> Result<bool, String> {
    let mut passed = true;
    if bless {
        fs::create_dir_all(&dirs.golden).map_err(at(&dirs.golden))?;
    }

    let counters_file = dirs.golden.join("counters.json");
    let expected: Option<Vec<FrameCounters>> = read_json(&counters_file)?;
    let differences = match &expected {
        Some(expected) => counter_differences(expected, actual),
        None => vec![NO_GOLDEN.to_string()],
    };
    if differences.is_empty() {
        println!("  counters  match");
    } else if bless {
        write_json(&counters_file, &actual)?;
        println!("  counters  BLESSED");
    } else {
        passed = false;
        differences
            .iter()
            .for_each(|line| println!("  counters  FAILED  {line}"));
    }

    if !images {
        println!("  images  not compared on this system");
        return Ok(passed);
    }
    for frame in actual {
        passed &= check_frame(&frame.image, scenario, dirs, bless)?;
    }
    if bless {
        remove_stale_frames(actual, &dirs.golden)?;
    }
    Ok(passed)
}

/// Compares one captured frame with its golden of the same name. A frame
/// that differs gets `.expected.png` and `.diff.png` written beside it (no
/// difference image when the two are not the same size).
fn check_frame(name: &str, scenario: &Scenario, dirs: &Dirs, bless: bool) -> Result<bool, String> {
    let (actual_path, golden_path) = (dirs.out.join(name), dirs.golden.join(name));
    let actual = read_png(&actual_path).map_err(at(&actual_path))?;
    let golden = match read_png(&golden_path) {
        Ok(golden) => Some(golden),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(at(&golden_path)(e)),
    };
    let beside = |suffix: &str, image: &Image| {
        let path = actual_path.with_extension(format!("{suffix}.png"));
        write_png(&path, image).map_err(at(&path))
    };

    let (verdict, passed) = match &golden {
        None => (NO_GOLDEN.to_string(), false),
        Some(golden) => match compare(&actual, golden, scenario.tolerance) {
            Err(sizes) => {
                beside("expected", golden)?;
                let verdict = format!("is {:?}, the golden is {:?}", sizes.actual, sizes.golden);
                (verdict, false)
            }
            Ok(result) if result.max_delta == 0 => {
                println!("  {name}  identical");
                return Ok(true);
            }
            Ok(result) => {
                beside("expected", golden)?;
                beside("diff", &result.diff)?;
                let verdict = format!(
                    "{} of {} pixels differ, largest difference {}",
                    result.differing, result.total, result.max_delta
                );
                (verdict, result.passed())
            }
        },
    };
    if bless {
        fs::copy(&actual_path, &golden_path).map_err(at(&golden_path))?;
        println!("  {name}  BLESSED  (was: {verdict})");
        return Ok(true);
    }
    match passed {
        true => println!("  {name}  within tolerance  {verdict}"),
        false => println!(
            "  {name}  FAILED  {verdict}\n    see {}",
            actual_path.display()
        ),
    }
    Ok(passed)
}

/// Golden frames the scenario no longer captures would never be compared again.
fn remove_stale_frames(captured: &[FrameCounters], golden: &Path) -> Result<(), String> {
    for entry in fs::read_dir(golden).map_err(at(golden))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with("frame_") && !captured.iter().any(|f| f.image == name) {
            fs::remove_file(&path).map_err(at(&path))?;
            println!("  {name}  removed, no longer captured");
        }
    }
    Ok(())
}

/// One line per counter that is not what the golden says.
fn counter_differences(expected: &[FrameCounters], actual: &[FrameCounters]) -> Vec<String> {
    let frames = |list: &[FrameCounters]| list.iter().map(|f| f.frame).collect::<Vec<_>>();
    if frames(expected) != frames(actual) {
        return vec![format!(
            "frames {:?} were captured, the golden has {:?}",
            frames(actual),
            frames(expected)
        )];
    }
    let mut lines = Vec::new();
    for (expected, actual) in expected.iter().zip(actual) {
        let names: std::collections::BTreeSet<_> = expected
            .counters
            .keys()
            .chain(actual.counters.keys())
            .collect();
        for name in names {
            let show = |side: &FrameCounters| match side.counters.get(name) {
                Some(value) => value.to_string(),
                None => "missing".to_string(),
            };
            if expected.counters.get(name) != actual.counters.get(name) {
                lines.push(format!(
                    "frame {}: {name} is {}, expected {}",
                    expected.frame,
                    show(actual),
                    show(expected)
                ));
            }
        }
    }
    lines
}

/// Images from another driver cannot be compared with the goldens, so a
/// different one stops the whole run. The exception is a bless of every
/// scenario: `Ok(true)` then, and the caller records `found`. Blessing only
/// some scenarios would leave the others made with the old driver.
fn check_reference(
    recorded: Option<&Reference>,
    found: &Reference,
    blessing_all: bool,
) -> Result<bool, String> {
    const BLESS_ALL: &str = "cargo xtask verify --bless, with no scenario names";
    match recorded {
        Some(recorded) if recorded == found => Ok(false),
        _ if blessing_all => Ok(true),
        Some(recorded) => Err(format!(
            "this machine renders with {} on {}, and the goldens were made with {} on {}.\n\
             Images only compare on the recorded driver. Install that Mesa version, or bless \
             every scenario again on this one ({BLESS_ALL}) in a PR of its own.",
            found.driver, found.device, recorded.driver, recorded.device
        )),
        None => Err(format!(
            "tests/visual/golden/reference.json is missing; run {BLESS_ALL}"
        )),
    }
}

/// Every file under `dir` with its size and modification time: enough to
/// see that a run wrote one.
pub(crate) type Files = BTreeMap<PathBuf, (u64, Option<std::time::SystemTime>)>;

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
/// `content/`, and the settings files beside it (`project.ron`, the layout
/// and the window files), which Project Settings ▸ Save and its like write.
pub(crate) fn project_files(root: &Path) -> Result<Files, String> {
    let content = Path::new("content");
    let mut files: Files = files_of(&root.join(content))?
        .into_iter()
        .map(|(name, stamp)| (content.join(name), stamp))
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

/// The files that were added, removed or written between two listings.
pub(crate) fn changed_files(before: &Files, after: &Files) -> Vec<String> {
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

/// The client's exit code when its script stopped the run
/// (`game_client`'s `replay::ScriptFailed`).
const SCRIPT_FAILED: i32 = 3;

/// Runs the client for `scenario`, capturing into `out`.
fn capture(root: &Path, client: &Path, scenario: &Scenario, out: &Path) -> Result<Capture, String> {
    let _ = fs::remove_dir_all(out);
    let mut command = Command::new(client);
    // The client finds `content/` from the working directory.
    command.current_dir(root).args(scenario.client_args(out));
    if REFERENCE_PLATFORM {
        // lavapipe only, even beside a real GPU.
        command.env("VK_LOADER_DRIVERS_SELECT", "*lvp*");
        // lavapipe compiles shaders for the host CPU. With AVX and FMA an
        // Intel and an AMD CPU round about 1% of the pixels differently, so
        // it is held to SSE4.1, where both draw the same bytes, and to one
        // vector width.
        command.env("GALLIUM_OVERRIDE_CPU_CAPS", "sse4.1");
        command.env("LP_NATIVE_VECTOR_WIDTH", "256");
    }
    let output = command.output().map_err(at(client))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let last: Vec<&str> = stderr.lines().rev().take(5).collect();
        // A script that stopped the run (a replay step, an assert, the
        // names of the UI) did render; anything else on this platform is
        // most often a missing driver.
        let hint = match REFERENCE_PLATFORM && output.status.code() != Some(SCRIPT_FAILED) {
            true => "\n  (verify renders with Mesa's lavapipe: is mesa-vulkan-drivers installed?)",
            false => "",
        };
        return Err(format!(
            "the client stopped with {}:\n    {}{hint}",
            output.status,
            last.into_iter().rev().collect::<Vec<_>>().join("\n    ")
        ));
    }
    let file = out.join("counters.json");
    read_json(&file)?.ok_or_else(|| format!("the client wrote no {}", file.display()))
}

/// Builds the client and returns the binary. It uses the two commands CI
/// and `ci_local` already run, so nothing is compiled a second time:
/// `-p game_client` alone resolves other dependency features than
/// `--workspace` does.
pub(crate) fn build(root: &Path, features: &[String]) -> Result<PathBuf, String> {
    let mut command = cargo();
    command.current_dir(root).arg("build");
    match features {
        [] => command.arg("--workspace"),
        _ => command.args(["-p", "game_client", "--features", &features.join(",")]),
    };
    // cargo says on stdout where the binary is; progress and compiler
    // messages still go to the terminal.
    command.args(["--bin", "game", "--message-format=json-render-diagnostics"]);
    command.stdout(Stdio::piped()).stderr(Stdio::inherit());
    if std::env::var_os("CMAKE_POLICY_VERSION_MINIMUM").is_none() {
        // CMake 4 refuses shaderc-sys' bundled sources without it (see ci.yml).
        command.env("CMAKE_POLICY_VERSION_MINIMUM", "3.5");
    }
    let output = command
        .output()
        .map_err(|e| format!("cargo did not start: {e}"))?;
    if !output.status.success() {
        return Err(format!("building the client failed ({})", output.status));
    }
    built_binary(&String::from_utf8_lossy(&output.stdout))
        .ok_or_else(|| "cargo built no `game` binary".to_string())
}

/// The `game` executable named in cargo's JSON build messages.
fn built_binary(messages: &str) -> Option<PathBuf> {
    let messages = messages
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok());
    messages
        .filter(|m: &serde_json::Value| m["target"]["name"] == "game")
        .filter_map(|m| Some(PathBuf::from(m["executable"].as_str()?)))
        .next_back()
}

fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

pub(crate) fn target_dir(root: &Path) -> Result<PathBuf, String> {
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

/// Worth a line when two machines disagree: lavapipe compiles for the host
/// CPU, and [`capture`] only removes the differences that are known.
fn cpu_model() -> String {
    let info = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let model = info
        .lines()
        .find_map(|line| line.strip_prefix("model name")?.split(':').nth(1));
    model.unwrap_or("unknown CPU").trim().to_string()
}

/// `None` when the file does not exist.
fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(at(path)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(at(path)(e)),
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    fs::write(path, text + "\n").map_err(at(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERIFY: Mode = Mode {
        bless: false,
        images: true,
    };

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn scenario(name: &str, features: &[&str], capture: &[u32]) -> Scenario {
        Scenario {
            name: name.into(),
            scene: "scenes/demo.scene".into(),
            features: strings(features),
            frames: 120,
            capture: capture.to_vec(),
            replay: None,
            size: (4, 2),
            tolerance: Default::default(),
        }
    }

    fn frame(frame: u32, counters: &[(&str, u64)]) -> FrameCounters {
        let counters = counters
            .iter()
            .map(|(name, value)| (name.to_string(), (*value).into()));
        FrameCounters {
            frame,
            image: format!("frame_{frame:05}.png"),
            counters: counters.collect(),
        }
    }

    /// A 4x2 image of one grey level.
    fn grey(level: u8) -> Image {
        Image::new([4, 2], [level, level, level, 255].repeat(8)).expect("4x2")
    }

    /// Empty output and golden folders for one test.
    fn dirs(test: &str) -> Dirs {
        let base = std::env::temp_dir().join(format!("xtask_{test}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let dirs = Dirs {
            out: base.join("out"),
            golden: base.join("golden"),
        };
        fs::create_dir_all(&dirs.out).expect("out");
        fs::create_dir_all(&dirs.golden).expect("golden");
        dirs
    }

    #[test]
    fn options_are_bless_and_scenario_names() {
        let parsed = Options::parse(&strings(&["greybox", "--bless"]), true).expect("parses");
        assert_eq!(
            parsed,
            Options {
                bless: true,
                names: strings(&["greybox"])
            }
        );
        assert!(Options::parse(&strings(&["--blesss"]), true).is_err());
    }

    #[test]
    fn blessing_is_refused_off_the_reference_platform() {
        let refused = Options::parse(&strings(&["--bless"]), false).expect_err("refused");
        assert!(refused.contains("Linux"), "{refused}");
        assert!(Options::parse(&[], false).is_ok());
    }

    #[test]
    fn selected_scenarios_are_grouped_by_feature_set() {
        let all = vec![
            scenario("editor_a", &["editor"], &[0]),
            scenario("game_a", &[], &[0]),
            scenario("editor_b", &["editor"], &[0]),
            scenario("game_b", &[], &[0]),
        ];
        let names = |options: &Options| {
            let groups = options.select(all.clone()).expect("selected");
            groups
                .into_iter()
                .map(|(features, group)| (features, group.into_iter().map(|s| s.name).collect()))
                .collect::<Vec<(Vec<String>, Vec<String>)>>()
        };
        let everything = Options {
            bless: false,
            names: vec![],
        };
        assert_eq!(
            names(&everything),
            [
                (vec![], strings(&["game_a", "game_b"])),
                (strings(&["editor"]), strings(&["editor_a", "editor_b"])),
            ]
        );
        let one = Options {
            bless: false,
            names: strings(&["editor_b"]),
        };
        assert_eq!(
            names(&one),
            [(strings(&["editor"]), strings(&["editor_b"]))]
        );
        let unknown = Options {
            bless: false,
            names: strings(&["nope"]),
        };
        assert!(
            unknown
                .select(all.clone())
                .expect_err("unknown")
                .contains("game_a, editor_b")
        );
    }

    #[test]
    fn a_changed_counter_is_named_with_its_frame() {
        let golden = [
            frame(0, &[("draw_calls", 6), ("triangles", 100)]),
            frame(60, &[("draw_calls", 6)]),
        ];
        let mut actual = golden.clone();
        assert!(counter_differences(&golden, &actual).is_empty());

        actual[1].counters.insert("draw_calls".into(), 7.into());
        actual[0].counters.remove("triangles");
        assert_eq!(
            counter_differences(&golden, &actual),
            [
                "frame 0: triangles is missing, expected 100",
                "frame 60: draw_calls is 7, expected 6"
            ]
        );
        assert_eq!(
            counter_differences(&golden, &actual[..1]),
            ["frames [0] were captured, the golden has [0, 60]"]
        );
    }

    #[test]
    fn another_driver_is_refused_with_both_named() {
        let reference = |driver: &str| Reference {
            device: "llvmpipe (LLVM 20.1.2, 256 bits)".into(),
            driver: driver.into(),
        };
        let (recorded, newer) = (reference("Mesa 25.2.8"), reference("Mesa 26.0.1"));
        assert_eq!(
            check_reference(Some(&recorded), &recorded, false),
            Ok(false)
        );
        let refused = check_reference(Some(&recorded), &newer, false).expect_err("refused");
        assert!(
            refused.contains("Mesa 26.0.1") && refused.contains("Mesa 25.2.8"),
            "{refused}"
        );
        assert!(refused.contains("llvmpipe"), "{refused}");
        assert!(check_reference(None, &recorded, false).is_err());
    }

    #[test]
    fn only_a_bless_of_every_scenario_records_a_new_driver() {
        let reference = |driver: &str| Reference {
            device: "llvmpipe".into(),
            driver: driver.into(),
        };
        let (recorded, newer) = (reference("Mesa 25.2.8"), reference("Mesa 26.0.1"));
        // `blessing_all` is false for `--bless greybox`: the other goldens
        // would keep pixels of the old driver under the new one's name.
        assert!(check_reference(Some(&recorded), &newer, false).is_err());
        assert_eq!(check_reference(Some(&recorded), &newer, true), Ok(true));
        assert_eq!(check_reference(None, &newer, true), Ok(true));
        assert_eq!(check_reference(Some(&recorded), &recorded, true), Ok(false));
    }

    #[test]
    fn the_binary_is_the_one_cargo_reports() {
        let messages = r#"{"reason":"compiler-artifact","target":{"name":"rust_engine"},"executable":null}
not json
{"reason":"compiler-artifact","target":{"name":"game"},"executable":"/t/x86_64/debug/game"}
{"reason":"build-finished","success":true}"#;
        assert_eq!(
            built_binary(messages),
            Some(PathBuf::from("/t/x86_64/debug/game"))
        );
        assert_eq!(
            built_binary(r#"{"reason":"build-finished","success":true}"#),
            None
        );
    }

    #[test]
    fn a_frame_of_another_size_fails_and_leaves_the_golden_beside_it() {
        let dirs = dirs("size");
        let scenario = scenario("demo", &[], &[0]);
        let counters = [frame(0, &[("draw_calls", 6)])];
        write_json(&dirs.golden.join("counters.json"), &counters).expect("counters");
        write_png(&dirs.golden.join("frame_00000.png"), &grey(50)).expect("golden");
        let smaller = Image::new([2, 2], vec![50; 16]).expect("2x2");
        write_png(&dirs.out.join("frame_00000.png"), &smaller).expect("actual");

        assert_eq!(check(&scenario, &counters, &dirs, VERIFY), Ok(false));
        assert_eq!(
            read_png(&dirs.out.join("frame_00000.expected.png")).ok(),
            Some(grey(50))
        );
        let _ = fs::remove_dir_all(dirs.out.parent().expect("base"));
    }

    #[test]
    fn the_client_file_is_read_without_its_run_parameters() {
        let text = r#"{"size":[4,2],"dt":0.016,"seed":0,"device":"llvmpipe","driver":"Mesa 1",
            "frames":[{"frame":3,"image":"frame_00003.png","counters":{"draw_calls":6}}]}"#;
        let capture: Capture = serde_json::from_str(text).expect("parses");
        assert_eq!(capture.reference.driver, "Mesa 1");
        assert_eq!(capture.frames, [frame(3, &[("draw_calls", 6)])]);
        // The golden keeps the frame and its counters, and nothing of the machine.
        assert_eq!(
            serde_json::to_string(&capture.frames).expect("serialises"),
            r#"[{"frame":3,"counters":{"draw_calls":6}}]"#
        );
    }

    #[test]
    fn a_frame_that_differs_fails_and_leaves_three_images() {
        let dirs = dirs("differs");
        let scenario = scenario("demo", &[], &[0, 60]);
        let counters = [
            frame(0, &[("draw_calls", 6)]),
            frame(60, &[("draw_calls", 6)]),
        ];
        write_json(&dirs.golden.join("counters.json"), &counters).expect("counters");
        for (name, golden, actual) in [("frame_00000.png", 50, 50), ("frame_00060.png", 50, 51)] {
            write_png(&dirs.golden.join(name), &grey(golden)).expect("golden");
            write_png(&dirs.out.join(name), &grey(actual)).expect("actual");
        }

        assert_eq!(check(&scenario, &counters, &dirs, VERIFY), Ok(false));
        let written = |name: &str| read_png(&dirs.out.join(name)).ok();
        assert_eq!(written("frame_00060.expected.png"), Some(grey(50)));
        assert_eq!(written("frame_00060.png"), Some(grey(51)));
        assert!(written("frame_00060.diff.png").is_some());
        // The frame that matches gets no extra files.
        assert_eq!(written("frame_00000.expected.png"), None);

        // One grey level is inside a tolerance of one per channel.
        let mut tolerant = scenario.clone();
        tolerant.tolerance.channel = 1;
        assert_eq!(check(&tolerant, &counters, &dirs, VERIFY), Ok(true));

        // Off the reference platform only the counters decide.
        let counters_only = Mode {
            images: false,
            ..VERIFY
        };
        assert_eq!(check(&scenario, &counters, &dirs, counters_only), Ok(true));
        let _ = fs::remove_dir_all(dirs.out.parent().expect("base"));
    }

    #[test]
    fn blessing_replaces_what_differs_and_drops_frames_no_longer_captured() {
        let dirs = dirs("bless");
        let scenario = scenario("demo", &[], &[60]);
        let counters = [frame(60, &[("draw_calls", 7)])];
        write_png(&dirs.golden.join("frame_00000.png"), &grey(10)).expect("stale golden");
        write_png(&dirs.golden.join("frame_00060.png"), &grey(50)).expect("golden");
        write_png(&dirs.out.join("frame_00060.png"), &grey(90)).expect("actual");

        // Nothing matches yet: no counters, and a different frame.
        assert_eq!(check(&scenario, &counters, &dirs, VERIFY), Ok(false));
        let bless = Mode {
            bless: true,
            ..VERIFY
        };
        assert_eq!(check(&scenario, &counters, &dirs, bless), Ok(true));

        assert_eq!(
            read_png(&dirs.golden.join("frame_00060.png")).ok(),
            Some(grey(90))
        );
        assert!(!dirs.golden.join("frame_00000.png").exists());
        // The old golden is kept beside the capture for the PR description.
        assert_eq!(
            read_png(&dirs.out.join("frame_00060.expected.png")).ok(),
            Some(grey(50))
        );
        assert_eq!(check(&scenario, &counters, &dirs, VERIFY), Ok(true));
        let _ = fs::remove_dir_all(dirs.out.parent().expect("base"));
    }

    /// What `verify` uses to see that a replay saved over tracked content.
    #[test]
    fn a_file_a_run_wrote_added_or_removed_is_named() {
        let dir = dirs("content").out;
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

    /// The settings files beside `content/` are watched too, and nothing
    /// else there is.
    #[test]
    fn a_settings_file_a_run_wrote_is_named() {
        let root = dirs("project").out;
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
        assert_eq!(changed_files(&before, &after), ["project.ron"]);
        let _ = fs::remove_dir_all(&root);
    }
}
