//! `cargo xtask bench`: how long a frame takes, and whether it got slower.
//!
//! Every scene of `benchmarks/scenes.ron` is a headless run of the release
//! client, several times over. The client writes what each frame cost
//! (`--timings`); this combines the runs, takes p50 and p99, and compares
//! them with the committed baseline.
//!
//! The runs draw the same frames, so they are combined frame by frame: the
//! time of frame N is the mean of its fastest times over the runs. What the
//! machine did in some of them drops out, and a frame that is slow in all of
//! them stays, which is what p99 is to show. A stall that comes at random is
//! not seen.
//!
//! Times mean nothing on another machine. The baseline names the one it was
//! measured on, and anywhere else the numbers are only printed.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::project::{
    Profile, build, copy_files, cpu_model, read_json, root, take_preset, target_dir, write_json,
};
use crate::{at, big_world};

const SCENES: &str = "benchmarks/scenes.ron";
const BASELINE: &str = "benchmarks/baseline-5080.json";
/// The GPU the baseline and the floor budget are for.
const BASELINE_GPU: &str = "RTX 5080";

/// Runs of each scene, and how many of a frame's times count. Chosen on the
/// RTX 5080, where one build has to pass against itself (docs/KNOWLEDGE.md).
const RUNS: usize = 15;
const FASTEST: usize = 2;
/// Frames left out at the start of a run: pipelines are built, the first
/// uploads happen, and the GPU raises its clock.
const WARM_UP: usize = 60;
/// A GPU this busy (percent) before the bench starts is shared with a game
/// or the like, and its times are not the engine's.
const BUSY: u32 = 25;
/// How much slower than the baseline still passes.
const P50_LIMIT: f64 = 0.05;
const P99_LIMIT: f64 = 0.10;
/// A smaller difference is ignored, in ms: one build differs from itself by up to 0.002
/// in a pass of 0.015 (docs/KNOWLEDGE.md).
const NOISE_MS: f64 = 0.005;
/// The floor preset's budget on the RTX 5080: an eighth of a 30 fps frame
/// (docs/roadmap/ROADMAP.md, tier 3). Reported, never a failure.
const FLOOR_MS: f64 = 4.2;

/// One entry of `benchmarks/scenes.ron`.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Scene {
    name: String,
    /// Passed to `--scene`, so relative to `content/`.
    scene: String,
    #[serde(default, skip_serializing_if = "Project::is_this")]
    project: Project,
    /// Only measured when it is asked for by its name, and left out of the baseline: until the
    /// machine of the baseline has measured it once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    by_name: bool,
    preset: String,
    frames: usize,
    /// Files, relative to the repository: `--replay` and `--camera-path`.
    #[serde(default)]
    replay: Option<String>,
    #[serde(default)]
    camera_path: Option<String>,
    /// Passes that are reported as one number too, their sum in each frame. The
    /// percentiles of the passes do not add up to its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    together: Vec<String>,
    /// More arguments for the client. A file named here is not part of the
    /// scene's [`fingerprint`]; give it a field.
    #[serde(default)]
    args: Vec<String>,
}

/// Where a scene is.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
enum Project {
    /// The `content/` of this repository.
    #[default]
    This,
    /// `tests/visual/project`.
    Tests,
    /// The pak of the big world, which is made first.
    BigWorld,
    /// The same for the one with houses.
    Village,
}

impl Project {
    fn is_this(&self) -> bool {
        *self == Self::This
    }

    /// The folder that the client is started in, for a scene with this name and preset.
    fn folder(self, scene: &str, preset: &str, out: &Path) -> Result<PathBuf, String> {
        let folder = match self {
            Self::This => return Ok(root().to_path_buf()),
            Self::Tests => {
                // Each scene has its own, so that no copy takes away what another one needs.
                let folder = out.join("projects").join(scene);
                copy_files(&root().join("tests/visual/project"), &folder)?;
                folder
            }
            Self::BigWorld => big_world::packaged(&[])?,
            Self::Village => big_world::packaged(&["--village"])?,
        };
        take_preset(preset, &folder)?;
        Ok(folder)
    }
}

/// What the client wrote for one run (`game_client/src/headless.rs`).
#[derive(Clone, Debug, Deserialize)]
struct Run {
    device: String,
    driver: String,
    frames: Vec<Frame>,
}

#[derive(Clone, Debug, Deserialize)]
struct Frame {
    cpu_ms: f64,
    record_ms: f64,
    /// In the order the GPU ran them.
    passes: Vec<(String, f64)>,
    /// What the frame drew.
    counters: serde_json::Value,
}

impl Frame {
    /// Everything measured of this frame, by the name it is reported under, and the sum
    /// of the passes `together`.
    fn values(&self, together: &[String]) -> Vec<(String, f64)> {
        let gpu = self.passes.iter().map(|(_, ms)| ms).sum();
        let mut values = vec![
            ("cpu frame".to_string(), self.cpu_ms),
            ("record".to_string(), self.record_ms),
            (GPU.to_string(), gpu),
        ];
        let passes = self.passes.iter();
        values.extend(passes.map(|(name, ms)| (format!("{GPU} {name}"), *ms)));
        if !together.is_empty() {
            let passes = self
                .passes
                .iter()
                .filter(|(name, _)| together.contains(name));
            let name = format!("{GPU} {}", together.join(" + "));
            values.push((name, passes.map(|(_, ms)| ms).sum()));
        }
        values
    }

    /// The same passes in the same order, drawing the same.
    fn draws_the_same_as(&self, other: &Self) -> bool {
        let names = |frame: &Self| -> Vec<String> {
            let passes = frame.passes.iter();
            passes.map(|(name, _)| name.clone()).collect()
        };
        names(self) == names(other) && self.counters == other.counters
    }
}

/// The name of the whole frame's GPU time; a pass is `gpu <pass>`.
const GPU: &str = "gpu";

/// Where numbers come from. They compare only when all of it is the same.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Machine {
    device: String,
    driver: String,
    cpu: String,
}

/// How a frame's time is made from the runs. Times made by another rule do not
/// compare: more of the slow runs in them would hide that something got slower.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Rule {
    runs: usize,
    fastest: usize,
    warm_up: usize,
}

const RULE: Rule = Rule {
    runs: RUNS,
    fastest: FASTEST,
    warm_up: WARM_UP,
};

/// The baseline file, and the report of a run.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Report {
    machine: Machine,
    rule: Rule,
    scenes: Vec<SceneReport>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct SceneReport {
    /// What was measured. Another number of frames or characters is another
    /// scene, and does not compare.
    scene: Scene,
    /// Of the files the scene is made from ([`fingerprint`]).
    files: String,
    measured: Vec<Measured>,
}

/// Milliseconds.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Measured {
    name: String,
    p50: f64,
    p99: f64,
}

#[derive(Debug, PartialEq)]
struct Options {
    /// Fail when there is no baseline to compare with.
    check: bool,
    /// Make this run the baseline.
    bless: bool,
    names: Vec<String>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let (flags, names): (Vec<_>, Vec<_>) =
            args.iter().cloned().partition(|a| a.starts_with('-'));
        let known = |flag: &&String| *flag == "--check" || *flag == "--bless";
        if let Some(unknown) = flags.iter().find(|flag| !known(flag)) {
            return Err(format!("unknown option {unknown}\n{}", crate::USAGE));
        }
        let options = Self {
            check: flags.iter().any(|flag| flag == "--check"),
            bless: flags.iter().any(|flag| flag == "--bless"),
            names,
        };
        if options.bless && (options.check || !options.names.is_empty()) {
            return Err("--bless measures every scene and compares nothing".into());
        }
        Ok(options)
    }
}

/// `Ok(false)` when something got slower; `Err` when nothing was measured.
pub fn run(args: &[String]) -> Result<bool, String> {
    let options = Options::parse(args)?;
    let root = root();
    let scenes = select(load_scenes(&root.join(SCENES))?, &options.names)?;
    let baseline_file = root.join(BASELINE);
    // A bless replaces it, so it need not be readable then.
    let baseline: Option<Report> = match options.bless {
        true => None,
        false => read_json(&baseline_file)?,
    };
    let out = target_dir(root)?.join("bench");
    let client = build(root, &[], Profile::Release)?;
    if let Some(load) = gpu_load().filter(|load| *load > BUSY) {
        let why = format!("something else keeps the GPU {load}% busy");
        if options.check || options.bless {
            return Err(format!("{why}: close it and run this again"));
        }
        println!("WARNING: {why}, so these times are not the engine's alone");
    }

    let mut folders = Vec::new();
    for scene in &scenes {
        folders.push(scene.project.folder(&scene.name, &scene.preset, &out)?);
    }

    // Round by round, not scene by scene, so that a slow moment of the
    // machine falls on one run of each scene and not on all runs of one.
    let mut runs: Vec<Vec<Run>> = vec![Vec::new(); scenes.len()];
    for round in 1..=RUNS {
        println!("round {round} of {RUNS}");
        for ((scene, folder), runs) in scenes.iter().zip(&folders).zip(&mut runs) {
            let file = out.join(format!("{}_{round}.json", scene.name));
            let run = run_client(folder, &client, scene, &file)?;
            if options.bless && !run.device.contains(BASELINE_GPU) {
                return Err(format!(
                    "{BASELINE} is for the {BASELINE_GPU}, this is {}",
                    run.device
                ));
            }
            runs.push(run);
        }
    }

    let first = &runs[0][0];
    let report = Report {
        machine: Machine {
            device: first.device.clone(),
            driver: first.driver.clone(),
            cpu: cpu_model(),
        },
        rule: RULE,
        scenes: scenes
            .iter()
            .zip(&runs)
            .map(|(scene, runs)| summarize(scene, fingerprint(root, scene)?, runs))
            .collect::<Result<_, _>>()?,
    };
    let report_file = out.join("report.json");
    write_json(&report_file, &report)?;

    let Machine {
        device,
        driver,
        cpu,
    } = &report.machine;
    println!("\non {device}, {driver}, {cpu}");
    let comparable = comparable(&report, baseline.as_ref(), options.names.is_empty());
    let baseline = baseline.filter(|_| comparable.is_ok());
    let mut slower = Vec::new();
    for scene in &report.scenes {
        let before = baseline.as_ref().and_then(|b| b.scene(&scene.scene.name));
        print_scene(scene, before, device);
        slower.extend(before.into_iter().flat_map(|b| regressions(b, scene)));
    }
    println!("\nThe numbers are in {}", report_file.display());

    if options.bless {
        write_json(&baseline_file, &report)?;
        println!("{BASELINE} now holds them");
        return Ok(true);
    }
    match comparable {
        Err(why) if options.check => return Err(why),
        Err(why) => println!("Not compared: {why}"),
        Ok(()) if slower.is_empty() => println!("Within the limits of {BASELINE}"),
        Ok(()) => println!("\nSLOWER than {BASELINE}:\n  {}", slower.join("\n  ")),
    }
    Ok(slower.is_empty())
}

fn load_scenes(file: &Path) -> Result<Vec<Scene>, String> {
    let text = fs::read_to_string(file).map_err(at(file))?;
    let scenes: Vec<Scene> = ron::from_str(&text).map_err(at(file))?;
    let mut names = HashSet::new();
    for scene in &scenes {
        if !names.insert(&scene.name) {
            return Err(at(file)(format!("two scenes are called {}", scene.name)));
        }
        if scene.frames <= WARM_UP {
            return Err(at(file)(format!(
                "{} needs more than the {WARM_UP} frames of warm-up",
                scene.name
            )));
        }
    }
    Ok(scenes)
}

/// The scenes asked for, or all that are always measured.
fn select(mut scenes: Vec<Scene>, names: &[String]) -> Result<Vec<Scene>, String> {
    let known: Vec<String> = scenes.iter().map(|s| s.name.clone()).collect();
    if let Some(unknown) = names.iter().find(|name| !known.contains(name)) {
        let known = known.join(", ");
        return Err(format!("no scene is called {unknown}; there are: {known}"));
    }
    if !names.is_empty() {
        scenes.retain(|scene| names.contains(&scene.name));
    } else {
        scenes.retain(|scene| !scene.by_name);
    }
    match scenes.is_empty() {
        true => Err(format!("{SCENES} lists no scene")),
        false => Ok(scenes),
    }
}

fn run_client(folder: &Path, client: &Path, scene: &Scene, file: &Path) -> Result<Run, String> {
    let _ = fs::remove_file(file);
    let mut command = Command::new(client);
    // The client finds `content/` or its pak from the working directory.
    command.current_dir(folder).arg("--headless");
    command.args(["--scene", &scene.scene, "--preset", &scene.preset]);
    command.args(["--frames", &scene.frames.to_string()]);
    for (option, file) in [
        ("--replay", &scene.replay),
        ("--camera-path", &scene.camera_path),
    ] {
        if let Some(file) = file {
            command.arg(option).arg(root().join(file));
        }
    }
    command.arg("--timings").arg(file).args(&scene.args);
    let output = command.output().map_err(at(client))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "{}: the client stopped with {}:\n{}",
            scene.name,
            output.status,
            stderr.trim()
        ));
    }
    read_json(file)?.ok_or_else(|| format!("the client wrote no {}", file.display()))
}

/// p50 and p99 of everything measured, over the frames after the warm-up.
fn summarize(scene: &Scene, files: String, runs: &[Run]) -> Result<SceneReport, String> {
    if runs.iter().any(|run| run.frames.len() != scene.frames) {
        return Err(format!("{}: a run stopped early", scene.name));
    }
    let known = |pass: &&String| {
        let passes = runs[0].frames[WARM_UP].passes.iter();
        passes.clone().any(|(name, _)| name == *pass)
    };
    if let Some(unknown) = scene.together.iter().find(|pass| !known(pass)) {
        return Err(format!(
            "{}: `together` names no pass: {unknown}",
            scene.name
        ));
    }
    // By name, in the order they were first seen.
    let mut samples: Vec<(String, Vec<f64>)> = Vec::new();
    for frame in WARM_UP..scene.frames {
        let frames: Vec<&Frame> = runs.iter().map(|run| &run.frames[frame]).collect();
        // Only a frame that drew the same things combines with the others.
        if !frames.iter().all(|f| f.draws_the_same_as(frames[0])) {
            return Err(format!("{}: the runs differ in frame {frame}", scene.name));
        }
        let measured: Vec<_> = frames
            .iter()
            .map(|frame| frame.values(&scene.together))
            .collect();
        for (index, (name, _)) in measured[0].iter().enumerate() {
            let times = measured.iter().map(|run| run[index].1).collect();
            let time = fastest(times);
            match samples.iter_mut().find(|(n, _)| n == name) {
                Some((_, samples)) => samples.push(time),
                None => samples.push((name.clone(), vec![time])),
            }
        }
    }
    let measured = samples.into_iter().map(|(name, samples)| Measured {
        name,
        p50: percentile(samples.clone(), 0.5),
        p99: percentile(samples, 0.99),
    });
    Ok(SceneReport {
        scene: scene.clone(),
        files,
        measured: measured.collect(),
    })
}

/// A number for the scene's preset, replay and camera path. The scene itself
/// and what it draws are the engine's business: a faster way to draw it must
/// still compare.
fn fingerprint(root: &Path, scene: &Scene) -> Result<String, String> {
    let preset = format!("presets/{}.ron", scene.preset);
    let files = [
        Some(&preset),
        scene.replay.as_ref(),
        scene.camera_path.as_ref(),
    ];
    // FNV-1a: std's hasher may change with the toolchain.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for file in files.into_iter().flatten().map(|file| root.join(file)) {
        let bytes = fs::read(&file).map_err(at(&file))?;
        // Git may check the file out with other line ends on Windows.
        for byte in bytes.into_iter().filter(|byte| *byte != b'\r') {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    Ok(format!("{hash:016x}"))
}

/// The mean of the [`FASTEST`] times.
fn fastest(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    times.truncate(FASTEST);
    times.iter().sum::<f64>() / times.len() as f64
}

/// How busy the NVIDIA GPU is in percent, the busiest of several; `None`
/// where that cannot be told.
fn gpu_load() -> Option<u32> {
    let query = [
        "--query-gpu=utilization.gpu",
        "--format=csv,noheader,nounits",
    ];
    let output = Command::new("nvidia-smi").args(query).output().ok()?;
    busiest(&String::from_utf8_lossy(&output.stdout))
}

/// The highest of the loads `nvidia-smi` lists, one GPU a line.
fn busiest(loads: &str) -> Option<u32> {
    loads.lines().filter_map(|l| l.trim().parse().ok()).max()
}

/// The smallest sample that at least `share` of them do not exceed.
fn percentile(mut samples: Vec<f64>, share: f64) -> f64 {
    samples.sort_by(f64::total_cmp);
    let rank = (samples.len() as f64 * share).ceil() as usize;
    samples[rank.clamp(1, samples.len()) - 1]
}

/// Why `report` cannot be compared with the baseline. `all`: it has every
/// scene there is.
fn comparable(report: &Report, baseline: Option<&Report>, all: bool) -> Result<(), String> {
    let Some(baseline) = baseline else {
        return Err(format!(
            "there is no {BASELINE}; `cargo xtask bench --bless` makes one"
        ));
    };
    if baseline.machine != report.machine {
        let Machine {
            device,
            driver,
            cpu,
        } = &baseline.machine;
        return Err(format!(
            "{BASELINE} was measured on {device}, {driver}, {cpu}"
        ));
    }
    if baseline.rule != report.rule {
        let Rule {
            runs,
            fastest,
            warm_up,
        } = baseline.rule;
        return Err(format!(
            "{BASELINE} holds the fastest {fastest} of {runs} runs, \
             without {warm_up} frames of warm-up"
        ));
    }
    for now in &report.scenes {
        let name = &now.scene.name;
        let Some(was) = baseline.scene(name) else {
            return Err(format!("{BASELINE} has no scene {name}"));
        };
        if was.scene != now.scene || was.files != now.files {
            return Err(format!("{name} is not the scene {BASELINE} measured"));
        }
        // What every frame has. Without it nothing would be compared.
        if ["cpu frame", "record", GPU]
            .iter()
            .any(|m| was.get(m).is_none())
        {
            return Err(format!("{BASELINE} has no times for {name}"));
        }
    }
    let gone = |was: &&SceneReport| report.scene(&was.scene.name).is_none();
    match baseline.scenes.iter().find(gone) {
        Some(was) if all => Err(format!(
            "{} is in {BASELINE} and not in {SCENES}",
            was.scene.name
        )),
        _ => Ok(()),
    }
}

impl Report {
    fn scene(&self, name: &str) -> Option<&SceneReport> {
        self.scenes.iter().find(|report| report.scene.name == name)
    }
}

impl SceneReport {
    fn get(&self, name: &str) -> Option<&Measured> {
        self.measured.iter().find(|m| m.name == name)
    }
}

/// How much more `now` is than `before`: 0.05 is 5% slower.
fn change(before: f64, now: f64) -> f64 {
    now / before - 1.0
}

/// Everything of `now` that is over its limit, as lines to print.
fn regressions(before: &SceneReport, now: &SceneReport) -> Vec<String> {
    let mut slower = Vec::new();
    let scene = &now.scene.name;
    for was in &before.measured {
        // A pass that is gone would otherwise take its limit with it.
        let Some(is) = now.get(&was.name) else {
            slower.push(format!("{scene} {}: no longer measured", was.name));
            continue;
        };
        for (what, was_ms, is_ms, limit) in [
            ("p50", was.p50, is.p50, P50_LIMIT),
            ("p99", was.p99, is.p99, P99_LIMIT),
        ] {
            if is_ms > was_ms * (1.0 + limit) && is_ms - was_ms >= NOISE_MS {
                slower.push(format!(
                    "{scene} {} {what}: {was_ms:.4} ms, now {is_ms:.4} ms ({:+.1}%, limit +{:.0}%)",
                    was.name,
                    100.0 * change(was_ms, is_ms),
                    100.0 * limit
                ));
            }
        }
    }
    slower
}

fn print_scene(scene: &SceneReport, before: Option<&SceneReport>, device: &str) {
    let Scene { name, preset, .. } = &scene.scene;
    println!("\n{name} ({preset} preset)");
    println!("  {:<24} {:>10} {:>10}", "ms", "p50", "p99");
    for now in &scene.measured {
        let was = before.and_then(|scene| scene.get(&now.name));
        let against = was.map_or(String::new(), |was| {
            let p50 = 100.0 * change(was.p50, now.p50);
            let p99 = 100.0 * change(was.p99, now.p99);
            format!("   {p50:+6.1}% {p99:+6.1}%")
        });
        println!(
            "  {:<24} {:>10.4} {:>10.4}{against}",
            now.name, now.p50, now.p99
        );
    }
    let budgeted = preset == "floor" && device.contains(BASELINE_GPU);
    if let Some(gpu) = scene.get(GPU).filter(|_| budgeted) {
        println!(
            "  GPU p99 is {:.0}% of the {FLOOR_MS} ms the floor preset has here (never a failure)",
            100.0 * gpu.p99 / FLOOR_MS
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(cpu_ms: f64, passes: &[(&str, f64)]) -> Frame {
        Frame {
            cpu_ms,
            record_ms: 0.5,
            passes: passes.iter().map(|(n, ms)| (n.to_string(), *ms)).collect(),
            counters: serde_json::json!({ "draw_calls": 3 }),
        }
    }

    fn run(frames: Vec<Frame>) -> Run {
        Run {
            device: "GPU".into(),
            driver: "1.0".into(),
            frames,
        }
    }

    fn scene(frames: usize) -> Scene {
        Scene {
            name: "demo".into(),
            scene: "scenes/demo.scene".into(),
            project: Project::This,
            by_name: false,
            preset: "floor".into(),
            frames,
            replay: None,
            camera_path: None,
            together: Vec::new(),
            args: Vec::new(),
        }
    }

    fn scene_report(measured: &[(&str, f64, f64)]) -> SceneReport {
        let measured = measured.iter().map(|(name, p50, p99)| Measured {
            name: name.to_string(),
            p50: *p50,
            p99: *p99,
        });
        SceneReport {
            scene: scene(WARM_UP + 4),
            files: "f".into(),
            measured: measured.collect(),
        }
    }

    #[test]
    fn the_scenes_in_the_repository_are_good() {
        let scenes = load_scenes(&root().join(SCENES)).expect("readable");
        let preset = |s: &Scene| root().join(format!("presets/{}.ron", s.preset));
        assert!(scenes.iter().all(|s| preset(s).is_file()));
        let one = select(scenes.clone(), &["crowd".to_string()]).expect("known");
        assert_eq!(one.len(), 1);
        let error = select(scenes, &["crowds".to_string()]).expect_err("refused");
        assert!(error.contains("crowds") && error.contains("greybox"));
    }

    #[test]
    fn the_test_scenes_are_measured_in_a_copy() {
        let out = crate::project::scratch("bench-tests");
        let folder = |scene, preset| Project::Tests.folder(scene, preset, &out).expect("copied");
        let (one, other) = (folder("one", "floor"), folder("other", "floor_67"));
        assert!(one.join("presets/floor.ron").is_file());
        assert!(other.join("presets/floor_67.ron").is_file());
        for folder in [one, other] {
            assert!(folder.join("content/scenes/closed_rooms.scene").is_file());
        }
        assert!(!root().join("tests/visual/project/presets").exists());
        let _ = fs::remove_dir_all(&out);
    }

    #[test]
    fn a_scene_without_a_baseline_waits_for_its_name() {
        let mut scenes = [scene(100), scene(100)];
        scenes[1].name = "new".into();
        scenes[1].by_name = true;
        let names = |asked: &[String]| -> Vec<String> {
            let selected = select(scenes.to_vec(), asked).expect("known");
            selected.into_iter().map(|scene| scene.name).collect()
        };
        assert_eq!(names(&[]), ["demo"]);
        assert_eq!(names(&["new".into()]), ["new"]);
    }

    #[test]
    fn the_baseline_in_the_repository_is_good() {
        let baseline = read_json::<Report>(&root().join(BASELINE));
        let baseline = baseline.expect("readable").expect("committed");
        assert!(baseline.machine.device.contains(BASELINE_GPU));
        assert_eq!(baseline.rule, RULE);
        assert_eq!(comparable(&baseline, Some(&baseline), true), Ok(()));
    }

    #[test]
    fn an_edited_camera_path_is_another_scene() {
        let root = crate::project::scratch("fingerprint");
        fs::create_dir_all(root.join("presets")).expect("a directory");
        let write = |name: &str, text: &str| fs::write(root.join(name), text).expect("writable");
        let mut scene = scene(100);
        scene.camera_path = Some("fly.ron".into());
        write("presets/floor.ron", "(a)");
        write("fly.ron", "(\n)\n");
        let of = |scene: &Scene| fingerprint(&root, scene).expect("readable");
        let before = of(&scene);
        write("fly.ron", "(\r\n)\r\n");
        assert_eq!(of(&scene), before);
        write("fly.ron", "(b)");
        assert_ne!(of(&scene), before);
        scene.replay = Some("missing.ron".into());
        assert!(fingerprint(&root, &scene).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_percentile_is_one_of_the_samples() {
        let samples: Vec<f64> = (1..=200).rev().map(f64::from).collect();
        assert_eq!(percentile(samples.clone(), 0.5), 100.0);
        assert_eq!(percentile(samples, 0.99), 198.0);
        assert_eq!(percentile(vec![7.0], 0.99), 7.0);
    }

    #[test]
    fn only_the_fastest_times_of_a_frame_count() {
        assert_eq!(fastest(vec![9.0, 1.0, 5.0, 3.0, 50.0]), 2.0);
        assert_eq!(fastest(vec![7.0]), 7.0);
    }

    #[test]
    fn the_busiest_gpu_counts() {
        assert_eq!(busiest("3\n 90\r\n"), Some(90));
        assert_eq!(busiest("[N/A]\n"), None);
        assert_eq!(busiest(""), None);
    }

    /// Frame 2 is slow in every run and stays. A stall that only some runs
    /// had does not count, and neither does anything of the warm-up.
    #[test]
    fn runs_combine_frame_by_frame() {
        let frames = |stalled: usize| {
            let cost = |index: usize| match index {
                _ if index == stalled || index == WARM_UP - 1 => 90.0,
                i if i == WARM_UP + 2 => 9.0,
                _ => 1.0,
            };
            let frame = |index| frame(cost(index), &[("geometry", 0.25), ("ui", 0.5)]);
            run((0..WARM_UP + 4).map(frame).collect())
        };
        let runs = [frames(0), frames(WARM_UP), frames(WARM_UP)];
        let runs = [&runs[..], &[frames(WARM_UP + 1), frames(WARM_UP + 1)]].concat();
        let report = summarize(&scene(WARM_UP + 4), "f".into(), &runs).expect("combines");
        assert_eq!(
            report,
            scene_report(&[
                ("cpu frame", 1.0, 9.0),
                ("record", 0.5, 0.5),
                ("gpu", 0.75, 0.75),
                ("gpu geometry", 0.25, 0.25),
                ("gpu ui", 0.5, 0.5),
            ])
        );
    }

    /// Not the sum of their percentiles.
    #[test]
    fn passes_can_be_reported_together() {
        let mut scene = scene(WARM_UP + 3);
        let run = |pairs: &[(f64, f64)]| Run {
            device: String::new(),
            driver: String::new(),
            frames: (0..scene.frames)
                .map(|i| {
                    let (a, b) = pairs[i.saturating_sub(WARM_UP)];
                    Frame {
                        cpu_ms: 0.0,
                        record_ms: 0.0,
                        passes: vec![("a".into(), a), ("b".into(), b), ("c".into(), 9.0)],
                        counters: serde_json::Value::Null,
                    }
                })
                .collect(),
        };
        let runs = [run(&[(0.25, 1.5), (0.75, 1.0), (0.25, 1.0)])];
        scene.together = vec!["a".into(), "b".into()];
        let report = summarize(&scene, String::new(), &runs).expect("a report");
        let p50 = |name| report.get(name).expect("measured").p50;
        assert_eq!(
            [p50("gpu a"), p50("gpu b"), p50("gpu a + b")],
            [0.25, 1.0, 1.75]
        );
        scene.together.push("d".into());
        assert!(summarize(&scene, String::new(), &runs).is_err());
    }

    #[test]
    fn runs_that_drew_different_frames_do_not_combine() {
        let steady = run(vec![frame(1.0, &[("geometry", 1.0)]); WARM_UP + 1]);
        let mut other_pass = steady.clone();
        other_pass.frames[WARM_UP].passes[0].0 = "shadow".into();
        let mut other_draws = steady.clone();
        other_draws.frames[WARM_UP].counters = serde_json::json!({ "draw_calls": 4 });
        for other in [other_pass, other_draws] {
            let runs = [steady.clone(), other];
            let error = summarize(&scene(WARM_UP + 1), "f".into(), &runs);
            assert!(error.expect_err("refused").contains("frame 60"));
        }
        let error = summarize(&scene(WARM_UP + 2), "f".into(), &[steady]).expect_err("refused");
        assert!(error.contains("stopped early"));
    }

    #[test]
    fn only_what_is_over_a_limit_fails() {
        let before = scene_report(&[("gpu", 1.0, 2.0), ("gpu bloom", 0.1, 0.1)]);
        let at_the_limits = scene_report(&[("gpu", 1.05, 2.2), ("gpu bloom", 0.05, 0.05)]);
        assert_eq!(regressions(&before, &at_the_limits), Vec::<String>::new());

        let small = scene_report(&[("gpu cull", 0.015, 0.015)]);
        let noise = scene_report(&[("gpu cull", 0.0199, 0.0199)]);
        assert_eq!(regressions(&small, &noise), Vec::<String>::new());
        let slower = scene_report(&[("gpu cull", 0.0201, 0.0201)]);
        assert_eq!(regressions(&small, &slower).len(), 2);

        // A new pass has nothing to compare with; the GPU's total has it.
        let slower = scene_report(&[("gpu", 1.06, 2.3), ("gpu fog", 0.1, 0.1)]);
        let lines = regressions(&before, &slower);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[0].contains("gpu p50") && lines[0].contains("+6.0%"));
        assert!(lines[1].contains("gpu p99") && lines[1].contains("+15.0%"));
        assert!(lines[2].contains("gpu bloom: no longer measured"));
    }

    #[test]
    fn only_the_same_machine_and_scenes_compare() {
        let report = |driver: &str, scenes: &[&str]| Report {
            machine: Machine {
                device: "RTX".into(),
                driver: driver.into(),
                cpu: "CPU".into(),
            },
            rule: RULE,
            scenes: scenes
                .iter()
                .map(|name| {
                    let always = [
                        ("cpu frame", 1.0, 1.0),
                        ("record", 1.0, 1.0),
                        (GPU, 1.0, 1.0),
                    ];
                    let mut report = scene_report(&always);
                    report.scene.name = name.to_string();
                    report
                })
                .collect(),
        };
        let baseline = report("621.47", &["a", "b"]);
        assert_eq!(
            comparable(&report("621.47", &["b"]), Some(&baseline), false),
            Ok(())
        );
        let why = |report| comparable(&report, Some(&baseline), true).expect_err("not comparable");
        assert!(why(report("630.00", &["a"])).contains("621.47"));
        assert!(why(report("621.47", &["c"])).contains("no scene c"));
        assert!(why(report("621.47", &["b"])).contains("a is in"));
        let mut lighter = baseline.clone();
        lighter.scenes[0].scene.args = vec!["--stress-anim".into(), "50".into()];
        assert!(why(lighter).contains("a is not the scene"));
        let mut other_files = baseline.clone();
        other_files.scenes[1].files = "g".into();
        assert!(why(other_files).contains("b is not the scene"));
        let mut other_rule = baseline.clone();
        other_rule.rule.fastest = 8;
        assert!(why(other_rule).contains("fastest 2 of 15"));
        let mut emptied = baseline.clone();
        emptied.scenes[0].measured.clear();
        let error = comparable(&baseline, Some(&emptied), true);
        assert!(
            error
                .expect_err("not comparable")
                .contains("no times for a")
        );
        let none = comparable(&baseline, None, true).expect_err("not comparable");
        assert!(none.contains("--bless"));
    }

    #[test]
    fn a_baseline_is_made_from_every_scene() {
        let parse = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            Options::parse(&args)
        };
        assert!(parse(&["--bless"]).is_ok_and(|o| o.bless));
        assert!(parse(&["--check", "crowd"]).is_ok_and(|o| o.check && o.names == ["crowd"]));
        assert!(parse(&["--bless", "crowd"]).is_err());
        assert!(parse(&["--bless", "--check"]).is_err());
        assert!(parse(&["--blessed"]).is_err());
    }
}
