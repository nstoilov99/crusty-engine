//! `cargo xtask fly`: flies the client along the fixed path over the big world, from its pak.
//! In a window it takes as long as the path does, and nothing may be missing near the camera.
//! `--headless` waits for everything, and holds each frame to the limits of M16's gate. With
//! `--slow` everything comes so many frames late, and still no frame may have a hole.
//! `--painted` flies over the painted world, and without a window over the plain one as well:
//! no frame may cost more than paint is allowed to.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::Deserialize;

use crate::project::{Profile, build, read_json, root, target_dir};
use crate::smoke::Outcome;
use crate::{at, big_world, smoke, verify};

/// Of the path, 15 m apart, and one at its end: `engine/src/engine/world/flight.rs`.
const FRAMES: usize = 535;
const SECONDS_A_FRAME: &str = "0.25";
const METRES_A_FRAME: f32 = 15.0;
const METRES: f32 = 8_000.0;
/// The camera and four cascades.
const VIEWS: usize = 5;

const GB: u64 = 1_000_000_000;
/// The most of each in any frame.
const CALLS: u64 = 45;
const TRIANGLES: u64 = 3_000_000;
const GPU_MEMORY: u64 = 3 * GB;
const PROCESS_MEMORY: u64 = 6 * GB;
/// What painted ground may have more than the same without paint. It has no more draw calls.
const PAINT_MEMORY: u64 = 100 * 1024 * 1024;

/// The client's `--timings` file, as far as it is of interest here.
#[derive(Deserialize)]
struct Flight {
    process_memory_bytes: u64,
    most_gpu_memory_bytes: u64,
    frames: Vec<Frame>,
}

#[derive(Clone, Deserialize)]
struct Frame {
    counters: Counters,
    /// The triangles that the GPU drew for each view, the camera first.
    #[serde(default)]
    drawn: Vec<u64>,
    #[serde(flatten)]
    seen: Seen,
}

/// What the client says of the ground and the collision that a frame had.
#[derive(Clone, Deserialize)]
struct Seen {
    camera: [f32; 3],
    missing: Vec<Missing>,
    /// The sectors that were not drawn, or twice.
    uncovered: Vec<[i32; 2]>,
    /// How many sectors were near and still showed their coarse ground, or lacked props.
    waiting: usize,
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
    props: bool,
}

pub fn run(args: &[String]) -> Result<bool, String> {
    let (args, painted) = match args {
        [args @ .., last] if last == "--painted" => (args, true),
        _ => (args, false),
    };
    let (option, slow) = match args {
        [] => return in_a_window(painted),
        [headless, option @ ..] if headless == "--headless" => match option {
            [] => (option, 0),
            [late, _] if late == "--late" => (option, 0),
            [slow, frames] if slow == "--slow" => {
                let frames = frames.parse().ok().filter(|frames| *frames > 0);
                (option, frames.ok_or("--slow: expected how many frames")?)
            }
            _ => return Err(crate::USAGE.into()),
        },
        _ => return Err(crate::USAGE.into()),
    };
    let (plain, mut problems) = headless(false, option, slow)?;
    if painted {
        let (flight, more) = headless(true, option, slow)?;
        problems.extend(more);
        problems.extend(flight.more_than(&plain));
    }
    for problem in &problems {
        println!("FAILED  {problem}");
    }
    Ok(problems.is_empty())
}

/// A flight, and what was wrong with it.
fn headless(
    painted: bool,
    option: &[String],
    slow: usize,
) -> Result<(Flight, Vec<String>), String> {
    let from = world_for("floor", painted)?;
    let game = build(root(), &[], Profile::Dev)?;

    let name = ["flight.json", "painted-flight.json"][usize::from(painted)];
    let file = target_dir(root())?.join("big-world").join(name);
    let mut client = Command::new(&game);
    client
        .current_dir(&from)
        .args(["--headless", "--flight", "0"]);
    client.args(["--frames", &FRAMES.to_string(), "--dt", SECONDS_A_FRAME]);
    client.args(["--preset", "floor", "--timings"]).arg(&file);
    client.args(option);
    let (flight, failure) = fly(client, &game, &file)?;
    println!("{}", flight.summary());
    let mut problems = flight.problems(slow);
    problems.extend(failure);
    println!("Every frame is in {}", file.display());
    Ok((flight, problems))
}

/// Makes the big world and gives the folder that its pak is in.
fn world(painted: bool) -> Result<PathBuf, String> {
    let (args, folder) = match painted {
        true => (vec!["--painted".to_string()], "big-world/128-painted/game"),
        false => (Vec::new(), "big-world/128/game"),
    };
    if !big_world::run(&args)? {
        return Err("making the big world failed".into());
    }
    Ok(target_dir(root())?.join(folder))
}

/// The same, for a client with this preset: it reads one where it is started.
pub fn world_for(preset: &str, painted: bool) -> Result<PathBuf, String> {
    let from = world(painted)?;
    let name = format!("{preset}.ron");
    let (preset, presets) = (root().join("presets").join(&name), from.join("presets"));
    std::fs::create_dir_all(&presets).map_err(at(&presets))?;
    std::fs::copy(&preset, presets.join(name)).map_err(at(&preset))?;
    Ok(from)
}

/// The flight, and why the client was not content with it: a file that it could not read, for
/// one, which the flight may show as a part of a cell that was missing.
fn fly(mut client: Command, game: &Path, file: &Path) -> Result<(Flight, Option<String>), String> {
    remove(file)?;
    verify::use_lavapipe(&mut client);
    // The vector width that the goldens need makes lavapipe stop now and then: KNOWLEDGE.md ▸
    // Visual Verification Gotchas. With AVX it has that width by itself.
    client.env("GALLIUM_OVERRIDE_CPU_CAPS", "avx");
    client.env_remove("LP_NATIVE_VECTOR_WIDTH");
    let output = client.output().map_err(at(game))?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let failure = format!("the client stopped with {}:\n{stderr}", output.status);
    if output.status.success() {
        // Why a part of a cell is missing, for one.
        eprint!("{stderr}");
    }
    match read_json(file)? {
        Some(flight) => Ok((flight, (!output.status.success()).then_some(failure))),
        None => Err(failure),
    }
}

/// What an earlier flight wrote is not to be taken for this one's.
fn remove(file: &Path) -> Result<(), String> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(at(file)(e)),
        _ => Ok(()),
    }
}

/// Whether a camera is over the path, so many metres from its start.
fn is_on_the_path(camera: [f32; 3], metres: f32) -> bool {
    let place = (metres.min(METRES) - METRES / 2.0) * std::f32::consts::FRAC_1_SQRT_2;
    camera[..2].iter().all(|at| (at - place).abs() < 0.1)
}

impl Flight {
    fn summary(&self) -> String {
        let most = |name: &str, value: &dyn Fn(&Frame) -> u64| {
            let frames = self.frames.iter().enumerate();
            let most = frames.map(|(i, frame)| (value(frame), i)).max();
            let (value, frame) = most.unwrap_or_default();
            format!("{name}: at most {value}, in frame {frame}\n")
        };
        let mb = |bytes: u64| bytes / 1_000_000;
        let mut lines = format!("{} frames\n", self.frames.len());
        lines += &most("draw calls", &|frame| frame.counters.calls());
        lines += &most("triangles", &|frame| frame.drawn.iter().sum());
        lines += &most("triangles of the camera", &|frame| {
            frame.drawn.first().copied().unwrap_or_default()
        });
        lines += &format!(
            "GPU memory: at most {} MB\n",
            mb(self.most_gpu_memory_bytes)
        );
        lines += &waiting(self.frames.iter().map(|frame| &frame.seen));
        lines
            + &format!(
                "process memory: at most {} MB",
                mb(self.process_memory_bytes)
            )
    }

    /// One line for each frame that costs more over painted ground than it may.
    fn more_than(&self, plain: &Flight) -> Vec<String> {
        let mut problems = Vec::new();
        let mut most = 0;
        for (i, (painted, plain)) in self.frames.iter().zip(&plain.frames).enumerate() {
            let (painted, plain) = (&painted.counters, &plain.counters);
            if painted.calls() > plain.calls() {
                let calls = [painted.calls(), plain.calls()];
                problems.push(format!(
                    "frame {i}: {} draw calls with paint and {} without",
                    calls[0], calls[1]
                ));
            }
            let more = (painted.gpu_memory_bytes).saturating_sub(plain.gpu_memory_bytes);
            most = most.max(more);
            if more > PAINT_MEMORY {
                problems.push(format!(
                    "frame {i}: paint takes {more} bytes of GPU memory, the limit is {PAINT_MEMORY}"
                ));
            }
        }
        println!("paint takes at most {} MB of GPU memory", most / 1_000_000);
        problems
    }

    /// One line for each thing that the gate does not allow. What loads comes `slow` frames
    /// late.
    fn problems(&self, slow: usize) -> Vec<String> {
        let mut problems = Vec::new();
        if self.frames.len() != FRAMES {
            let count = self.frames.len();
            problems.push(format!("the flight has {count} frames and not {FRAMES}"));
        }
        let mut frames = self.frames.iter().enumerate();
        let strays =
            |(i, it): &(usize, &Frame)| !is_on_the_path(it.seen.camera, *i as f32 * METRES_A_FRAME);
        if let Some((i, _)) = frames.find(strays) {
            problems.push(format!("frame {i}: the camera is not on the path"));
        }
        for (i, frame) in self.frames.iter().enumerate() {
            let mut limit = |name: &str, value: u64, most: u64| {
                if value > most {
                    problems.push(format!("frame {i}: {name} {value}, the limit is {most}"));
                }
            };
            limit("draw calls", frame.counters.calls(), CALLS);
            limit("triangles", frame.drawn.iter().sum(), TRIANGLES);
            let views = [
                frame.drawn.len(),
                1 + frame.counters.shadow_indirect_draws.len(),
            ];
            if views != [VIEWS; 2] {
                let views = views[0].min(views[1]);
                problems.push(format!("frame {i}: {views} views and not {VIEWS}"));
            }
            // Each view draws the same blocks.
            let of_camera = frame.counters.geometry_indirect_draws;
            let of_shadows = &frame.counters.shadow_indirect_draws;
            if of_camera == 0 || of_shadows.iter().any(|calls| *calls != of_camera) {
                problems.push(format!(
                    "frame {i}: {of_camera} draw calls for the camera and {of_shadows:?} for the cascades"
                ));
            }
        }
        for (name, bytes, most) in [
            ("GPU", self.most_gpu_memory_bytes, GPU_MEMORY),
            ("process", self.process_memory_bytes, PROCESS_MEMORY),
        ] {
            if bytes > most {
                problems.push(format!("{name} memory {bytes}, the limit is {most}"));
            }
        }
        let seen: Vec<&Seen> = self.frames.iter().map(|frame| &frame.seen).collect();
        problems.extend(uncovered(&seen));
        // At the start there is nothing yet.
        problems.extend(late(&seen, slow));
        let late = seen.iter().skip(slow).filter(|seen| seen.waiting > 0);
        match (slow, late.count()) {
            (0, frames @ 1..) => problems.push(format!(
                "sectors near the camera lack cells or props in {frames} frames"
            )),
            (1.., 0) => problems.push("nothing came late".into()),
            _ => {}
        }
        problems
    }
}

fn waiting<'a>(seen: impl Iterator<Item = &'a Seen>) -> String {
    let waiting: Vec<usize> = seen.map(|seen| seen.waiting).filter(|it| *it > 0).collect();
    let (most, frames) = (waiting.iter().max().unwrap_or(&0), waiting.len());
    format!("sectors that wait for cells or props: at most {most}, in {frames} frames\n")
}

/// One line for each sector and for each time that it was not drawn once.
fn uncovered(seen: &[&Seen]) -> Vec<String> {
    let is_uncovered = |i: usize, sector: &[i32; 2]| {
        let seen = seen.get(i);
        seen.is_some_and(|seen| seen.uncovered.contains(sector))
    };
    let mut lines = Vec::new();
    for (i, frame) in seen.iter().enumerate() {
        for sector @ [x, y] in &frame.uncovered {
            if i == 0 || !is_uncovered(i - 1, sector) {
                let last = (i..).take_while(|i| is_uncovered(*i, sector)).count() + i - 1;
                lines.push(format!(
                    "sector {x}, {y}: a hole, or drawn twice, in frames {i} to {last}"
                ));
            }
        }
    }
    lines
}

/// One line for each part of a cell and for each time that it was missing, from a frame on.
fn late(frames: &[&Seen], from: usize) -> Vec<String> {
    let parts = |missing: &Missing| {
        let Missing {
            ground,
            textures,
            collision,
            props,
            ..
        } = *missing;
        // Without the ground its textures are not drawn either.
        [ground, textures && !ground, collision, props]
    };
    let is_missing = |frame: usize, cell: [i32; 2], part: usize| {
        let mut cells = frames.get(frame).into_iter().flat_map(|seen| &seen.missing);
        cells.any(|missing| missing.cell == cell && parts(missing)[part])
    };
    let mut lines = Vec::new();
    for (i, frame) in frames.iter().enumerate().skip(from) {
        for missing in &frame.missing {
            let cell @ [x, y] = missing.cell;
            let names = ["ground", "textures", "collision", "props"];
            for (part, name) in names.iter().enumerate() {
                let was_before = i > from && is_missing(i - 1, cell, part);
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
    /// Since the camera left the start.
    second: f32,
    streaming_ms: f32,
    #[serde(flatten)]
    seen: Seen,
}

/// A second is as long as the camera takes for a cell. What was missing between two frames
/// that are farther apart, nobody has seen.
const LONGEST_FRAME: f32 = 1.0;
const METRES_A_SECOND: f32 = 60.0;
/// Of the main thread's streaming, in milliseconds.
const WORST_STREAMING: f32 = 2.0;
const P99_STREAMING: f32 = 1.0;
/// The client itself gives up a start that is not whole after one minute.
const TIMEOUT: Duration = Duration::from_secs(300);

fn in_a_window(painted: bool) -> Result<bool, String> {
    let from = world(painted)?;
    let game = build(root(), &[], Profile::Release)?;
    let file = target_dir(root())?.join("big-world/timed-flight.json");
    remove(&file)?;
    println!("It takes 2 minutes and 13 seconds from the start on.");
    let mut client = smoke::in_window(&game, &["--fly", &file.to_string_lossy()]);
    client.current_dir(&from);
    match smoke::watched(&mut client, TIMEOUT)? {
        Outcome::Failed(status) => return Err(format!("the client stopped with {status}")),
        Outcome::Hung => return Err(format!("still flying after {} s", TIMEOUT.as_secs())),
        Outcome::Passed | Outcome::Wrote(_) => {}
    }
    let flight: Option<TimedFlight> = read_json(&file)?;
    let flight = flight.ok_or("the client wrote no flight")?;
    println!("{}", flight.summary());
    let problems = flight.problems();
    for problem in &problems {
        println!("FAILED  {problem}");
    }
    println!("Every frame is in {}", file.display());
    Ok(problems.is_empty())
}

impl TimedFlight {
    /// The worst and p99 of the main thread's streaming.
    fn streaming(&self) -> [f32; 2] {
        let mut times: Vec<f32> = self.frames.iter().map(|frame| frame.streaming_ms).collect();
        times.sort_by(f32::total_cmp);
        let p99 = (times.len() * 99).div_ceil(100).saturating_sub(1);
        [times.len().saturating_sub(1), p99].map(|i| times.get(i).copied().unwrap_or_default())
    }

    fn summary(&self) -> String {
        let [worst, p99] = self.streaming();
        format!(
            "{} frames\n{}streaming on the main thread: {worst:.2} ms in the worst frame, {p99:.2} ms at p99",
            self.frames.len(),
            waiting(self.frames.iter().map(|frame| &frame.seen)),
        )
    }

    fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let mut last = 0.0;
        for (i, frame) in self.frames.iter().enumerate() {
            let seconds = frame.second - last;
            if !(0.0..=LONGEST_FRAME).contains(&seconds) {
                problems.push(format!("frame {i}: {seconds:.1} s after the last"));
            }
            last = frame.second;
        }
        if last * METRES_A_SECOND < METRES - 0.1 {
            problems.push(format!("the flight ends after {last:.1} s, on its way"));
        }
        let mut frames = self.frames.iter();
        let strays = |it: &TimedFrame| !is_on_the_path(it.seen.camera, it.second * METRES_A_SECOND);
        if let Some(i) = frames.position(strays) {
            problems.push(format!("frame {i}: the camera is not on the path"));
        }
        let seen: Vec<&Seen> = self.frames.iter().map(|frame| &frame.seen).collect();
        problems.extend(uncovered(&seen));
        problems.extend(late(&seen, 0));
        let [worst, p99] = self.streaming();
        for (what, ms, most) in [
            ("in the worst frame", worst, WORST_STREAMING),
            ("at p99", p99, P99_STREAMING),
        ] {
            if ms > most {
                problems.push(format!(
                    "streaming takes {ms:.2} ms {what}, the limit is {most}"
                ));
            }
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(place: f32) -> Seen {
        Seen {
            camera: [place, place, 30.0],
            missing: Vec::new(),
            uncovered: Vec::new(),
            waiting: 0,
        }
    }

    fn good() -> Flight {
        let counters = Counters {
            geometry_indirect_draws: 9,
            shadow_indirect_draws: vec![9; 4],
            gpu_memory_bytes: 2_000_000_000,
        };
        let frame = |i: usize| {
            let place = (i as f32 * 15.0 - 4_000.0).min(4_000.0) / 2f32.sqrt();
            Frame {
                counters: counters.clone(),
                drawn: vec![600_000; 5],
                seen: whole(place),
            }
        };
        Flight {
            process_memory_bytes: 6_000_000_000,
            most_gpu_memory_bytes: 3_000_000_000,
            frames: (0..535).map(frame).collect(),
        }
    }

    fn problem(break_it: impl Fn(&mut Flight)) -> String {
        let mut flight = good();
        break_it(&mut flight);
        flight.problems(0).join("; ")
    }

    #[test]
    fn a_flight_is_held_to_the_gate_in_every_frame() {
        assert_eq!(good().problems(0), [""; 0]);
        let calls = problem(|it| {
            let counters = &mut it.frames[17].counters;
            counters.geometry_indirect_draws = 10;
            counters.shadow_indirect_draws = vec![10; 4];
        });
        assert_eq!(calls, "frame 17: draw calls 50, the limit is 45");
        // A pass that was left out, though its view was culled.
        let shadow = problem(|it| it.frames[17].counters.shadow_indirect_draws[3] = 0);
        assert!(shadow.contains("frame 17: 9 draw calls for the camera and [9, 9, 9, 0]"));
        let camera = problem(|it| it.frames[17].counters.geometry_indirect_draws = 0);
        assert!(camera.contains("frame 17: 0 draw calls for the camera"));
        let nothing = problem(|it| {
            let counters = &mut it.frames[17].counters;
            counters.geometry_indirect_draws = 0;
            counters.shadow_indirect_draws = vec![0; 4];
        });
        assert!(nothing.contains("frame 17: 0 draw calls"));
        assert!(problem(|it| it.frames[400].drawn[0] += 1).contains("frame 400: triangles"));
        assert!(problem(|it| it.most_gpu_memory_bytes += 1).contains("GPU memory"));
        assert!(problem(|it| it.process_memory_bytes += 1).contains("process memory"));
        let view = problem(|it| it.frames[3].drawn.truncate(4));
        assert_eq!(view, "frame 3: 4 views and not 5");
        let view = problem(|it| it.frames[3].counters.shadow_indirect_draws.truncate(3));
        assert_eq!(view, "frame 3: 4 views and not 5");
        let stands = problem(|it| it.frames[534].seen.camera = it.frames[533].seen.camera);
        assert_eq!(stands, "frame 534: the camera is not on the path");
        let short = problem(|it| it.frames.truncate(534));
        assert_eq!(short, "the flight has 534 frames and not 535");
    }

    #[test]
    fn paint_costs_no_call_and_little_memory_in_every_frame() {
        let mut painted = good();
        painted.frames[8].counters.gpu_memory_bytes += PAINT_MEMORY;
        assert_eq!(painted.more_than(&good()), [""; 0]);
        painted.frames[8].counters.gpu_memory_bytes += 1;
        painted.frames[9].counters.geometry_indirect_draws += 1;
        let problems = painted.more_than(&good());
        assert_eq!(problems.len(), 2);
        assert!(problems[0].starts_with("frame 8: paint takes 104857601 bytes"));
        assert_eq!(
            problems[1],
            "frame 9: 46 draw calls with paint and 45 without"
        );
    }

    #[test]
    fn what_is_late_is_named_with_its_cell_and_its_frames() {
        let missing = |cell, [ground, textures, collision, props]: [bool; 4]| Missing {
            cell,
            ground,
            textures,
            collision,
            props,
        };
        let late = problem(|it| {
            for frame in [5, 6, 7, 9] {
                it.frames[frame].seen.missing = vec![missing([-3, 4], [true, true, false, false])];
            }
            it.frames[7].seen.missing[0].ground = false;
            it.frames[534].seen.missing = vec![missing([1, 1], [false, false, true, true])];
        });
        let expected = [
            "cell -3, 4: ground missing in frames 5 to 6",
            "cell -3, 4: textures missing in frames 7 to 7",
            "cell -3, 4: ground missing in frames 9 to 9",
            "cell 1, 1: collision missing in frames 534 to 534",
            "cell 1, 1: props missing in frames 534 to 534",
        ];
        assert_eq!(late, expected.join("; "));
    }

    #[test]
    fn a_hole_in_the_ground_is_named_with_its_sector() {
        let holes = problem(|it| {
            for frame in [5, 6, 9] {
                it.frames[frame].seen.uncovered = vec![[-3, 4]];
            }
        });
        let expected = [
            "sector -3, 4: a hole, or drawn twice, in frames 5 to 6",
            "sector -3, 4: a hole, or drawn twice, in frames 9 to 9",
        ];
        assert_eq!(holes, expected.join("; "));
        let coarse = problem(|it| it.frames[7].seen.waiting = 3);
        assert_eq!(
            coarse,
            "sectors near the camera lack cells or props in 1 frames"
        );
    }

    #[test]
    fn a_slow_flight_may_lack_its_start_and_has_to_be_late_after_that() {
        let mut flight = good();
        assert_eq!(flight.problems(2), ["nothing came late"]);
        let missing = Missing {
            cell: [1, 1],
            ground: true,
            textures: true,
            collision: true,
            props: true,
        };
        for frame in &mut flight.frames[..2] {
            frame.seen.missing = vec![missing.clone()];
            frame.seen.waiting = 9;
        }
        assert_eq!(flight.problems(2), ["nothing came late"]);
        flight.frames[100].seen.waiting = 1;
        assert_eq!(flight.problems(2), [""; 0]);
        assert!(flight.summary().contains("at most 9, in 3 frames"));
        flight.frames[2].seen.missing = vec![missing];
        let late = flight.problems(2).join("; ");
        assert!(
            late.contains("cell 1, 1: ground missing in frames 2 to 2"),
            "{late}"
        );
    }

    /// 60 frames each second, and `i` / 8000 milliseconds in each.
    fn good_by_the_clock() -> TimedFlight {
        let frame = |i: usize| {
            let second = i as f32 / 60.0;
            let place = (second * 60.0 - 4_000.0).min(4_000.0) / 2f32.sqrt();
            TimedFrame {
                second,
                streaming_ms: i as f32 / 8_000.0,
                seen: whole(place),
            }
        };
        TimedFlight {
            frames: (1..=8_000).map(frame).collect(),
        }
    }

    #[test]
    fn a_flight_by_the_clock_is_judged_by_its_times_and_what_it_lacks() {
        let mut flight = good_by_the_clock();
        assert_eq!(flight.problems(), [""; 0]);
        let summary = flight.summary();
        assert!(summary.contains("1.00 ms in the worst frame, 0.99 ms at p99"));
        flight.frames[20].seen.missing = vec![Missing {
            cell: [1, 1],
            ground: false,
            textures: false,
            collision: true,
            props: false,
        }];
        let expected = ["cell 1, 1: collision missing in frames 20 to 20"];
        assert_eq!(flight.problems(), expected);

        let mut flight = good_by_the_clock();
        flight.frames[20].streaming_ms = 2.5;
        let expected = ["streaming takes 2.50 ms in the worst frame, the limit is 2"];
        assert_eq!(flight.problems(), expected);
        for frame in &mut flight.frames[..100] {
            frame.streaming_ms = 1.5;
        }
        let expected = ["streaming takes 1.50 ms at p99, the limit is 1"];
        assert_eq!(flight.problems(), expected);
    }

    #[test]
    fn a_flight_by_the_clock_is_seen_from_its_start_to_its_end() {
        let problem = |break_it: &dyn Fn(&mut Vec<TimedFrame>)| {
            let mut flight = good_by_the_clock();
            break_it(&mut flight.frames);
            flight.problems().join("; ")
        };
        let late = problem(&|frames| drop(frames.drain(..70)));
        assert_eq!(late, "frame 0: 1.2 s after the last");
        let gap = problem(&|frames| drop(frames.drain(500..570)));
        assert_eq!(gap, "frame 500: 1.2 s after the last");
        // It ends on the path's last metre, and nobody saw the seconds before.
        let end = problem(&|frames| frames[7_999].second = 150.0);
        assert_eq!(end, "frame 7999: 16.7 s after the last");
        let short = problem(&|frames| frames.truncate(7_900));
        assert_eq!(short, "the flight ends after 131.7 s, on its way");
        assert!(problem(&|frames| frames.clear()).contains("the flight ends after 0.0 s"));
        let back = problem(&|frames| frames.swap(100, 101));
        assert_eq!(back, "frame 101: -0.0 s after the last");
        let stands = problem(&|frames| frames[4_000].seen.camera = frames[3_900].seen.camera);
        assert_eq!(stands, "frame 4000: the camera is not on the path");
    }
}
