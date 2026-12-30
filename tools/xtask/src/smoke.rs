//! `cargo xtask smoke`: the game, a streamed world and the editor, each in a
//! real window.
//!
//! `verify` draws without a window, so it cannot see a broken swapchain, a
//! resize that the renderer does not follow, or a window that will not
//! open. This runs the client with `--smoke --validate` (see
//! `game_client/src/smoke.rs`): 120 frames, one resize, and an exit code. The
//! validation layer checks synchronisation too (`LAYER_SETTINGS`).
//!
//! On Linux the window is on a virtual display (`xvfb-run`) and the loader
//! is pinned to Mesa's lavapipe, as it is for `verify`, so it needs no
//! screen and no GPU. On Windows it opens on the desktop.
//!
//! A run must also leave the project as it found it: a windowed editor
//! saves its layout and window on exit, which `--smoke` is to prevent.

use crate::process::{own_group, stop, wait};
use crate::project::{Profile, build, changed_files, project_files, root, target_dir};
use std::fs;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// Under a virtual display, with lavapipe: Linux, where agents and CI run.
const VIRTUAL_DISPLAY: bool = cfg!(target_os = "linux");

/// A healthy run takes a few seconds. One that is still going after this
/// long is waiting for something that will not come.
const TIMEOUT: Duration = Duration::from_secs(180);

/// Settings of the validation layer: it also looks for a command that does not
/// wait for the one whose result it uses. lavapipe runs one after the other, so
/// nothing else here would notice. In a window, because a headless run waits
/// for each frame, which hides what is missing between two of them. Newer layers
/// do not know the second setting: they always do what it asks for.
const LAYER_SETTINGS: &str = "khronos_validation.validate_sync = true\n\
                              khronos_validation.sync_queue_submit = true\n";

/// The virtual screen, in `Xvfb`'s own words.
const SCREEN: &str = "-screen 0 1920x1080x24";

/// One windowed run of the client.
struct Run {
    name: &'static str,
    features: &'static [&'static str],
    /// After `--smoke --validate`.
    args: &'static [&'static str],
}

impl Run {
    fn all_args(&self) -> Vec<&'static str> {
        [&["--smoke", "--validate"], self.args].concat()
    }
}

const RUNS: [Run; 3] = [
    Run {
        name: "game",
        features: &[],
        // The scene `verify` draws: a character, a camera and a light.
        args: &["--scene", "scenes/locomotion_demo.scene"],
    },
    // The same build. It streams the cells of a world in and out, so the
    // validation layer sees meshes come and go while frames are drawn.
    // `--smoke-stream`: the client fails the run itself when no world came.
    Run {
        name: "world",
        features: &[],
        args: &["--scene", "scenes/greybox.scene", "--smoke-stream"],
    },
    Run {
        name: "editor",
        features: &["editor"],
        args: &[],
    },
];

/// `Ok(false)` when a run failed; `Err` when one could not be started.
pub fn run(args: &[String]) -> Result<bool, String> {
    if let Some(unknown) = args.first() {
        return Err(format!("smoke takes no argument, got '{unknown}'"));
    }
    let root = root();
    let out = target_dir(root)?.join("smoke");
    fs::create_dir_all(&out).map_err(crate::at(&out))?;
    let layer_settings = out.join("vk_layer_settings.txt");
    fs::write(&layer_settings, LAYER_SETTINGS).map_err(crate::at(&layer_settings))?;

    let mut failed = 0;
    for run in &RUNS {
        println!("\n{}", run.name);
        let features: Vec<String> = run.features.iter().map(|f| f.to_string()).collect();
        let client = build(root, &features, Profile::Dev)?;
        let log = out.join(format!("{}.log", run.name));
        let before = project_files(root)?;
        let started = Instant::now();
        let mut outcome = windowed(root, &client, run, &log, &layer_settings, TIMEOUT)?;
        let seconds = started.elapsed().as_secs_f32();
        let changed = changed_files(&before, &project_files(root)?);
        if outcome.passed() && !changed.is_empty() {
            outcome = Outcome::Wrote(changed);
        }
        let last = last_lines(&log, if outcome.passed() { 1 } else { 15 });
        match &outcome {
            Outcome::Passed => println!("  ok  in {seconds:.1} s. {last}"),
            Outcome::Wrote(files) => {
                failed += 1;
                println!("  FAILED  the run changed {}", files.join(", "));
            }
            Outcome::Failed(status) => {
                failed += 1;
                println!("  FAILED  the client stopped with {status}:\n{last}");
            }
            Outcome::Hung => {
                failed += 1;
                let seconds = TIMEOUT.as_secs();
                println!("  FAILED  still running after {seconds} s, stopped:\n{last}");
            }
        }
        if !outcome.passed() {
            println!("  (the whole output is in {})", log.display());
        }
    }
    println!("\n{failed} of {} windowed runs failed.", RUNS.len());
    Ok(failed == 0)
}

pub enum Outcome {
    Passed,
    /// It ended well and left these project files changed.
    Wrote(Vec<String>),
    Failed(ExitStatus),
    /// Stopped by this program after the timeout.
    Hung,
}

impl Outcome {
    fn passed(&self) -> bool {
        matches!(self, Outcome::Passed)
    }
}

/// The client with these arguments, in a window, which on Linux goes on a virtual display.
pub fn in_window(client: &Path, args: &[&str]) -> Command {
    let line = command_line(client, args, VIRTUAL_DISPLAY);
    let mut command = Command::new(&line[0]);
    command.args(&line[1..]);
    if VIRTUAL_DISPLAY {
        // lavapipe only, even beside a real GPU: it is what can draw to a
        // virtual display on every machine.
        command.env("VK_LOADER_DRIVERS_SELECT", "*lvp*");
        // In a desktop session winit would take Wayland and open the
        // window on the real screen.
        command.env_remove("WAYLAND_DISPLAY");
        // The virtual screen reports no physical size to take a scale from.
        command.env("WINIT_X11_SCALE_FACTOR", "1");
    }
    command
}

/// Why `command`, made by [`in_window`], did not start.
fn no_window(command: &Command, error: std::io::Error) -> String {
    let program = command.get_program().display();
    match VIRTUAL_DISPLAY {
        true => format!(
            "{program}: {error}\n  (the window opens on a virtual display: \
             sudo apt-get install xvfb libxkbcommon-x11-0)"
        ),
        false => format!("{program}: {error}"),
    }
}

/// The program and its arguments, wrapped in `xvfb-run` when the window goes on a virtual
/// display.
fn command_line(client: &Path, args: &[&str], virtual_display: bool) -> Vec<String> {
    let mut line: Vec<String> = Vec::new();
    if virtual_display {
        // `-a`: any free display number, so two runs can share a machine.
        // A screen larger than the client's window, at 24 bits.
        line.extend(["xvfb-run", "-a", "-s", SCREEN].map(String::from));
    }
    line.push(client.display().to_string());
    line.extend(args.iter().map(|arg| arg.to_string()));
    line
}

/// Runs the client in a window, with its output in `log`.
fn windowed(
    root: &Path,
    client: &Path,
    run: &Run,
    log: &Path,
    layer_settings: &Path,
    timeout: Duration,
) -> Result<Outcome, String> {
    let file = fs::File::create(log).map_err(crate::at(log))?;
    let mut command = in_window(client, &run.all_args());
    // The client finds `content/` from the working directory.
    command.current_dir(root);
    command.env("VK_LAYER_SETTINGS_PATH", layer_settings);
    command.stdin(Stdio::null());
    command.stdout(file.try_clone().map_err(crate::at(log))?);
    command.stderr(file);
    watched(&mut command, timeout)
}

/// Runs a command made by [`in_window`], and stops it with all that it started after `timeout`.
pub fn watched(command: &mut Command, timeout: Duration) -> Result<Outcome, String> {
    own_group(command);
    let mut child = command.spawn().map_err(|e| no_window(command, e))?;
    match wait(&mut child, timeout)? {
        Some(status) if status.success() => Ok(Outcome::Passed),
        Some(status) => Ok(Outcome::Failed(status)),
        None => {
            stop(&mut child);
            Ok(Outcome::Hung)
        }
    }
}

/// The last `count` lines of the log that say something, indented.
fn last_lines(log: &Path, count: usize) -> String {
    let text = fs::read(log).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let from = lines.len().saturating_sub(count);
    match count {
        1 => lines.last().copied().unwrap_or("(no output)").to_string(),
        _ => lines[from..]
            .iter()
            .map(|line| format!("    {line}"))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::scratch;

    #[test]
    fn the_client_is_run_with_smoke_and_validate() {
        let client = Path::new("target/debug/game");
        let direct = command_line(client, &RUNS[2].all_args(), false);
        assert_eq!(direct, ["target/debug/game", "--smoke", "--validate"]);

        let wrapped = command_line(client, &RUNS[0].all_args(), true);
        assert_eq!(
            wrapped,
            [
                "xvfb-run",
                "-a",
                "-s",
                "-screen 0 1920x1080x24",
                "target/debug/game",
                "--smoke",
                "--validate",
                "--scene",
                "scenes/locomotion_demo.scene",
            ]
        );
    }

    #[test]
    fn the_game_runs_twice_and_the_editor_once() {
        let builds: Vec<&[&str]> = RUNS.iter().map(|run| run.features).collect();
        assert_eq!(builds, [&[][..], &[][..], &["editor"][..]]);
        // The world run is the one that has to stream, and the client knows.
        let streams: Vec<bool> = RUNS
            .iter()
            .map(|run| run.args.contains(&"--smoke-stream"))
            .collect();
        assert_eq!(streams, [false, true, false]);
    }

    /// A child that does not end is reported, not waited for, and what it
    /// started ends with it: `xvfb-run` is a script whose children are the
    /// display server and the client.
    /// Linux only: it reads the grandchild's state from `/proc`.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_run_that_hangs_is_stopped_with_what_it_started() {
        use std::io::{BufRead, BufReader};
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 30 & echo $!; wait"]);
        command.stdout(Stdio::piped());
        own_group(&mut command);
        let mut child = command.spawn().expect("sh starts");
        let mut grandchild = String::new();
        BufReader::new(child.stdout.take().expect("piped"))
            .read_line(&mut grandchild)
            .expect("the id of the sleep");
        let grandchild = Path::new("/proc").join(grandchild.trim());
        // Killed, and gone or waiting to be reaped: where nothing reaps
        // orphans (a container with no init) it stays a zombie.
        let running = || {
            let stat = fs::read_to_string(grandchild.join("stat")).unwrap_or_default();
            let state = stat
                .rsplit(')')
                .next()
                .and_then(|rest| rest.split_whitespace().next());
            state.is_some_and(|state| state != "Z" && state != "X")
        };
        assert!(running(), "the sleep runs");

        let started = Instant::now();
        let status = wait(&mut child, Duration::from_millis(200)).expect("waits");
        assert!(status.is_none(), "still running");
        stop(&mut child);
        // `stop` reaped the child: there is nothing left to wait for.
        assert!(child.try_wait().expect("reaped").is_some());
        // The signal is delivered a moment later.
        while running() && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!running(), "the sleep was stopped too");
    }

    /// On Windows the client is the child itself, so this is the case of
    /// something wrapping it: `taskkill /T` must end what the child started.
    #[cfg(windows)]
    #[test]
    fn a_run_that_hangs_is_stopped_with_what_it_started() {
        let output = |program: &str, args: &[&str]| {
            let output = Command::new(program).args(args).output().expect("starts");
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        };
        let mut child = Command::new("cmd")
            .args(["/C", "ping -n 60 127.0.0.1 >nul"])
            .spawn()
            .expect("cmd starts");
        let waited = wait(&mut child, Duration::from_millis(500)).expect("waits");
        assert!(waited.is_none(), "still running after the timeout");
        let started = format!(
            "(Get-CimInstance Win32_Process -Filter \
             'ParentProcessId={} AND Name=''PING.EXE''').ProcessId",
            child.id()
        );
        let ping = output("powershell", &["-NoProfile", "-Command", &started]);
        assert!(ping.parse::<u32>().is_ok(), "cmd started ping: {ping:?}");

        stop(&mut child);
        // Ending a process takes Windows a moment.
        let filter = format!("PID eq {ping}");
        let running = || output("tasklist", &["/FI", &filter, "/NH"]).contains(&ping);
        let stopped = Instant::now();
        while running() && stopped.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!running(), "ping was stopped too");
    }

    #[cfg(unix)]
    #[test]
    fn a_run_that_ends_gives_its_status() {
        let mut child = Command::new("false").spawn().expect("false starts");
        let status = wait(&mut child, Duration::from_secs(5)).expect("waits");
        assert!(status.is_some_and(|status| !status.success()));
    }

    #[test]
    fn a_log_is_shown_by_its_last_lines() {
        let dir = scratch("log");
        let log = dir.join("editor.log");
        fs::write(&log, "one\ntwo\n\nsmoke: 120 frames\n\n").expect("writable");
        assert_eq!(last_lines(&log, 1), "smoke: 120 frames");
        assert_eq!(last_lines(&log, 2), "    two\n    smoke: 120 frames");
        assert_eq!(last_lines(&dir.join("missing.log"), 1), "(no output)");
        let _ = fs::remove_dir_all(&dir);
    }
}
