//! `cargo xtask fly`: flies the client along the fixed path over the big world, from its pak.
//! In a window it takes as long as the path does, and nothing may be missing near the camera.
//! `--headless` waits for everything, and holds each frame to the limits of M16's gate.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::project::{Profile, build, read_json, root, target_dir};
use crate::{at, big_world, smoke, verify};

/// Of the path, 15 m apart, and one at its end: `engine/src/engine/world/flight.rs`.
const FRAMES: usize = 535;
const SECONDS_A_FRAME: &str = "0.25";
/// The camera and four cascades.
const VIEWS: usize = 5;

const GB: u64 = 1 << 30;
/// The most of each in any frame.
const CALLS: u64 = 64;
const TRIANGLES: u64 = 3_000_000;
const GPU_MEMORY: u64 = 3 * GB;
const PROCESS_MEMORY: u64 = 6 * GB;

/// The client's `--timings` file, as far as it is of interest here.
#[derive(Deserialize)]
struct Flight {
    process_memory_bytes: u64,
    frames: Vec<Frame>,
}

#[derive(Clone, Deserialize)]
struct Frame {
    counters: Counters,
    /// The triangles that the GPU drew for each view, the camera first.
    #[serde(default)]
    drawn: Vec<u64>,
    #[serde(default)]
    missing: Vec<Missing>,
}

#[derive(Clone, Deserialize)]
struct Counters {
    geometry_indirect_draws: u64,
    shadow_indirect_draws: Vec<u64>,
    gpu_memory_bytes: u64,
}

impl Counters {
    fn calls(&self) -> u64 {
        self.geometry_indirect_draws + self.shadow_indirect_draws.iter().sum::<u64>()
    }
}

/// What a cell near the camera lacked.
#[derive(Clone, Deserialize)]
struct Missing {
    cell: [i32; 2],
    ground: bool,
    textures: bool,
    collision: bool,
}

pub fn run(args: &[String]) -> Result<bool, String> {
    let late = match args {
        [] => return in_a_window(),
        [headless] if headless == "--headless" => None,
        [headless, late, what] if headless == "--headless" && late == "--late" => Some(what),
        _ => return Err(crate::USAGE.into()),
    };
    let from = world()?;
    let game = build(root(), &[], Profile::Dev)?;
    // The client reads a preset where it is started.
    let (preset, presets) = (root().join("presets/floor.ron"), from.join("presets"));
    std::fs::create_dir_all(&presets).map_err(at(&presets))?;
    std::fs::copy(&preset, presets.join("floor.ron")).map_err(at(&preset))?;

    let file = target_dir(root())?.join("big-world/flight.json");
    let mut client = Command::new(&game);
    client
        .current_dir(&from)
        .args(["--headless", "--flight", "0"]);
    client.args(["--frames", &FRAMES.to_string(), "--dt", SECONDS_A_FRAME]);
    client.args(["--preset", "floor", "--timings"]).arg(&file);
    if let Some(late) = late {
        client.args(["--late", late]);
    }
    let flight = fly(client, &game, &file)?;
    println!("{}", flight.summary());
    let problems = flight.problems();
    for problem in &problems {
        println!("FAILED  {problem}");
    }
    println!("Every frame is in {}", file.display());
    Ok(problems.is_empty())
}

/// Makes the big world and gives the folder that its pak is in.
fn world() -> Result<PathBuf, String> {
    if !big_world::run(&[])? {
        return Err("making the big world failed".into());
    }
    Ok(target_dir(root())?.join("big-world/128/game"))
}

fn fly(mut client: Command, game: &Path, file: &Path) -> Result<Flight, String> {
    // What an earlier flight wrote is not taken for this one's.
    let _ = std::fs::remove_file(file);
    verify::use_lavapipe(&mut client);
    let output = client.output().map_err(at(game))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "the client stopped with {}:\n{stderr}",
            output.status
        ));
    }
    read_json(file)?.ok_or_else(|| format!("the client wrote no {}", file.display()))
}

impl Flight {
    fn summary(&self) -> String {
        let most = |name: &str, value: &dyn Fn(&Frame) -> u64| {
            let frames = self.frames.iter().enumerate();
            let most = frames.map(|(i, frame)| (value(frame), i)).max();
            let (value, frame) = most.unwrap_or_default();
            format!("{name}: at most {value}, in frame {frame}\n")
        };
        let mb = |bytes: u64| bytes >> 20;
        let mut lines = format!("{} frames\n", self.frames.len());
        lines += &most("draw calls", &|frame| frame.counters.calls());
        lines += &most("triangles", &|frame| frame.drawn.iter().sum());
        lines += &most("triangles of the camera", &|frame| {
            frame.drawn.first().copied().unwrap_or_default()
        });
        lines += &most("GPU memory in MiB", &|frame| {
            mb(frame.counters.gpu_memory_bytes)
        });
        lines + &format!("process memory in MiB: {}", mb(self.process_memory_bytes))
    }

    /// One line for each thing that the gate does not allow.
    fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.frames.len() != FRAMES {
            let count = self.frames.len();
            problems.push(format!("the flight has {count} frames and not {FRAMES}"));
        }
        for (i, frame) in self.frames.iter().enumerate() {
            let mut limit = |name: &str, value: u64, most: u64| {
                if value > most {
                    problems.push(format!("frame {i}: {name} {value}, the limit is {most}"));
                }
            };
            limit("draw calls", frame.counters.calls(), CALLS);
            limit("triangles", frame.drawn.iter().sum(), TRIANGLES);
            limit("GPU memory", frame.counters.gpu_memory_bytes, GPU_MEMORY);
            let views = [
                frame.drawn.len(),
                1 + frame.counters.shadow_indirect_draws.len(),
            ];
            if views != [VIEWS; 2] {
                let views = views[0].min(views[1]);
                problems.push(format!("frame {i}: {views} views and not {VIEWS}"));
            }
        }
        if self.process_memory_bytes > PROCESS_MEMORY {
            let bytes = self.process_memory_bytes;
            problems.push(format!(
                "process memory {bytes}, the limit is {PROCESS_MEMORY}"
            ));
        }
        problems.extend(late(&self.frames, |frame| &frame.missing));
        problems
    }
}

/// One line for each part of a cell and for each time that it was missing.
fn late<F>(frames: &[F], missing: impl Fn(&F) -> &[Missing]) -> Vec<String> {
    let parts = |missing: &Missing| {
        let Missing {
            ground,
            textures,
            collision,
            ..
        } = *missing;
        // Without the ground its textures are not drawn either.
        [ground, textures && !ground, collision]
    };
    let is_missing = |frame: usize, cell: [i32; 2], part: usize| {
        let mut cells = frames.get(frame).into_iter().flat_map(&missing);
        cells.any(|missing| missing.cell == cell && parts(missing)[part])
    };
    let mut lines = Vec::new();
    for (i, frame) in frames.iter().enumerate() {
        for missing in missing(frame) {
            let cell @ [x, y] = missing.cell;
            for (part, name) in ["ground", "textures", "collision"].iter().enumerate() {
                let was_before = i > 0 && is_missing(i - 1, cell, part);
                if !parts(missing)[part] || was_before {
                    continue;
                }
                let frames = (i..).take_while(|&i| is_missing(i, cell, part));
                let last = i + frames.count() - 1;
                lines.push(format!(
                    "cell {x}, {y}: {name} missing in frames {i} to {last}"
                ));
            }
        }
    }
    lines
}

/// The file of the client's `--fly`.
#[derive(Deserialize)]
struct TimedFlight {
    frames: Vec<TimedFrame>,
}

#[derive(Deserialize)]
struct TimedFrame {
    /// Of the path.
    second: f32,
    streaming_ms: f32,
    #[serde(default)]
    missing: Vec<Missing>,
}

/// A second is as long as the camera takes for a cell. What was missing between two frames
/// that are farther apart, nobody has seen.
const LONGEST_FRAME: f32 = 1.0;

fn in_a_window() -> Result<bool, String> {
    let from = world()?;
    let game = build(root(), &[], Profile::Release)?;
    let file = target_dir(root())?.join("big-world/timed-flight.json");
    // What an earlier flight wrote is not taken for this one's.
    let _ = std::fs::remove_file(&file);
    println!("It takes 2 minutes and 13 seconds from the start on.");
    let mut client = smoke::in_window(&game, &["--fly", &file.to_string_lossy()]);
    client.current_dir(&from);
    let status = client.status().map_err(|e| smoke::no_window(&client, e))?;
    if !status.success() {
        return Err(format!("the client stopped with {status}"));
    }
    let flight: Option<TimedFlight> = read_json(&file)?;
    let flight = flight.ok_or("the window was closed before the end of the path")?;
    println!("{}", flight.summary());
    let problems = flight.problems();
    for problem in &problems {
        println!("FAILED  {problem}");
    }
    println!("Every frame is in {}", file.display());
    Ok(problems.is_empty())
}

impl TimedFlight {
    /// The worst and p99 of the main thread's streaming, as it was measured.
    fn summary(&self) -> String {
        let mut times: Vec<f32> = self.frames.iter().map(|frame| frame.streaming_ms).collect();
        times.sort_by(f32::total_cmp);
        let worst = times.last().copied().unwrap_or_default();
        let p99 = times.get((times.len() * 99).div_ceil(100).saturating_sub(1));
        format!(
            "{} frames\nstreaming on the main thread: {worst:.2} ms in the worst frame, {:.2} ms at p99",
            times.len(),
            p99.copied().unwrap_or_default()
        )
    }

    fn problems(&self) -> Vec<String> {
        let gaps = self.frames.windows(2).enumerate().filter_map(|(i, pair)| {
            let seconds = pair[1].second - pair[0].second;
            let next = i + 1;
            (seconds > LONGEST_FRAME)
                .then(|| format!("frame {next}: {seconds:.1} s after the last"))
        });
        gaps.chain(late(&self.frames, |frame| &frame.missing))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> Flight {
        let counters = Counters {
            geometry_indirect_draws: 12,
            shadow_indirect_draws: vec![12; 4],
            gpu_memory_bytes: GPU_MEMORY,
        };
        let frame = Frame {
            counters,
            drawn: vec![TRIANGLES / 5; 5],
            missing: Vec::new(),
        };
        Flight {
            process_memory_bytes: PROCESS_MEMORY,
            frames: vec![frame; FRAMES],
        }
    }

    fn problem(break_it: impl Fn(&mut Flight)) -> String {
        let mut flight = good();
        break_it(&mut flight);
        flight.problems().join("; ")
    }

    #[test]
    fn a_flight_is_held_to_the_gate_in_every_frame() {
        assert_eq!(good().problems(), [""; 0]);
        let calls = problem(|it| it.frames[17].counters.shadow_indirect_draws[3] = 17);
        assert_eq!(calls, "frame 17: draw calls 65, the limit is 64");
        assert!(problem(|it| it.frames[400].drawn[0] += 1).contains("frame 400: triangles"));
        assert!(problem(|it| it.frames[534].counters.gpu_memory_bytes += 1).contains("GPU memory"));
        assert!(problem(|it| it.process_memory_bytes += 1).contains("process memory"));
        let view = problem(|it| it.frames[3].drawn.truncate(4));
        assert_eq!(view, "frame 3: 4 views and not 5");
        let view = problem(|it| it.frames[3].counters.shadow_indirect_draws.truncate(3));
        assert_eq!(view, "frame 3: 4 views and not 5");
        let short = problem(|it| it.frames.truncate(534));
        assert_eq!(short, "the flight has 534 frames and not 535");
    }

    #[test]
    fn what_is_late_is_named_with_its_cell_and_its_frames() {
        let missing = |cell, [ground, textures, collision]: [bool; 3]| Missing {
            cell,
            ground,
            textures,
            collision,
        };
        let late = problem(|it| {
            for frame in [5, 6, 7, 9] {
                it.frames[frame].missing = vec![missing([-3, 4], [true, true, false])];
            }
            it.frames[7].missing[0].ground = false;
            it.frames[534].missing = vec![missing([1, 1], [false, false, true])];
        });
        let expected = [
            "cell -3, 4: ground missing in frames 5 to 6",
            "cell -3, 4: textures missing in frames 7 to 7",
            "cell -3, 4: ground missing in frames 9 to 9",
            "cell 1, 1: collision missing in frames 534 to 534",
        ];
        assert_eq!(late, expected.join("; "));
    }

    #[test]
    fn a_flight_by_the_clock_is_judged_by_what_it_lacks_and_not_by_its_times() {
        let frame = |i: usize| TimedFrame {
            second: i as f32 / 60.0,
            streaming_ms: i as f32,
            missing: Vec::new(),
        };
        let mut flight = TimedFlight {
            frames: (1..=200).map(frame).collect(),
        };
        assert_eq!(flight.problems(), [""; 0]);
        let summary = flight.summary();
        assert!(summary.contains("200.00 ms in the worst frame, 198.00 ms at p99"));
        flight.frames[20].missing = vec![Missing {
            cell: [1, 1],
            ground: false,
            textures: false,
            collision: true,
        }];
        flight.frames[199].second += 1.0;
        let expected = [
            "frame 199: 1.0 s after the last",
            "cell 1, 1: collision missing in frames 20 to 20",
        ];
        assert_eq!(flight.problems(), expected);
    }
}
