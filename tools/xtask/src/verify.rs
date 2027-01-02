//! `cargo xtask verify`: runs every visual scenario headless and compares
//! what it captured with the goldens in `tests/visual/golden/`.
//!
//! Counters are compared exactly on every system. Images are compared on
//! Linux only, with Mesa's lavapipe: that is the reference platform, and its
//! version is recorded in `reference.json` beside the goldens.
//!
//! With `--packaged` it packages the game and runs it from there, in an empty
//! folder, against the same goldens.
//!
//! With `--server` it runs the scenarios that need a game server, and only those: CI has no
//! SpacetimeDB. `cargo xtask server-gate` begins with them.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

use golden_image::{
    Image, Mask, NoSimilarity, SizeMismatch, Tolerance, compare, compare_in, read_png,
    similarity_in, write_png,
};
use serde::{Deserialize, Serialize};

use crate::game_server::GameServer;
use crate::package::Packaged;
use crate::project::{
    Profile, build, changed_files, copy_project, cpu_model, project_files, read_json, root,
    target_dir, write_json,
};
use crate::scenario::{self, Scenario, Similar, Trail};
use crate::{at, big_world};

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
    /// Its own, or those of the scenario in `golden_of`, which are
    /// never written.
    golden: PathBuf,
    /// The folder of all goldens.
    all: PathBuf,
}

/// The images a capture is compared with.
struct Images<'a> {
    dir: &'a Path,
    tolerance: Tolerance,
    /// Whatever differs replaces them instead of failing.
    bless: bool,
}

/// What [`check`] does with a run.
#[derive(Clone, Copy)]
struct Mode {
    /// Whatever differs replaces its golden instead of failing.
    bless: bool,
    /// False off the reference platform, where only counters are compared.
    images: bool,
}

#[derive(Debug, Default, PartialEq)]
struct Options {
    bless: bool,
    packaged: bool,
    server: bool,
    names: Vec<String>,
}

impl Options {
    fn parse(args: &[String], reference_platform: bool) -> Result<Self, String> {
        let (flags, names): (Vec<_>, Vec<_>) =
            args.iter().cloned().partition(|a| a.starts_with('-'));
        let known = ["--bless", "--packaged", "--server"];
        if let Some(unknown) = flags.iter().find(|flag| !known.contains(&flag.as_str())) {
            return Err(format!("unknown option {unknown}\n{}", crate::USAGE));
        }
        let [bless, packaged, server] = known.map(|known| flags.iter().any(|flag| flag == known));
        if packaged && server {
            return Err("the scenarios with a server need the editor, which no package has".into());
        }
        if bless && packaged {
            return Err("goldens are blessed from the project, not from a package".into());
        }
        if bless && !reference_platform {
            return Err(
                "goldens are blessed on Linux with Mesa's lavapipe, the reference platform".into(),
            );
        }
        Ok(Self {
            bless,
            packaged,
            server,
            names,
        })
    }

    /// Whether it is about every scenario that has no server.
    fn is_whole(&self) -> bool {
        self.names.is_empty() && !self.server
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
            let named = self.names.contains(&scenario.name);
            if self.packaged && named && !scenario.runs_packaged() {
                return Err(format!(
                    "{} needs the editor or files of the harness: a package has neither",
                    scenario.name
                ));
            }
            let has_server = !scenario.server.is_empty();
            if named && has_server != self.server {
                return Err(match has_server {
                    true => format!("{} needs --server", scenario.name),
                    false => format!("{} has no server", scenario.name),
                });
            }
            if has_server != self.server {
                continue;
            }
            if named || self.names.is_empty() && (!self.packaged || scenario.runs_packaged()) {
                groups
                    .entry(scenario.features.clone())
                    .or_default()
                    .push(scenario);
            }
        }
        if groups.is_empty() {
            return Err("there is no scenario to run".into());
        }
        Ok(groups)
    }
}

/// The scenarios to run, by the features the client is built with.
type Groups = BTreeMap<Vec<String>, Vec<Scenario>>;

/// `Ok(false)` when a scenario failed; `Err` when nothing could be compared.
pub fn run(args: &[String]) -> Result<bool, String> {
    let options = Options::parse(args, REFERENCE_PLATFORM)?;
    let root = root();
    let scenarios = scenario::load_all(&root.join("tests/visual"))?;
    let golden_root = root.join("tests/visual/golden");
    let groups = options.select(scenarios)?;
    let reference_file = golden_root.join("reference.json");
    let mut recorded: Option<Reference> = read_json(&reference_file)?;
    let blessing_all = options.bless && options.is_whole();
    let mut out_root = target_dir(root)?.join("visual");
    if options.packaged {
        out_root.push("packaged");
    }
    if options.is_whole() {
        // A full run leaves nothing of an earlier one for CI to upload.
        let _ = fs::remove_dir_all(&out_root);
    }
    let _ = fs::remove_dir_all(out_root.join(SHADER_CACHE));

    let mut announced = false;
    // A new driver is recorded once every golden has been blessed on it.
    let mut new_reference: Option<Reference> = None;
    let (mut failed, mut total) = (0, 0);
    for (features, scenarios) in &groups {
        let packaged = match scenarios.first() {
            Some(first) if options.packaged => {
                let mut scenes = vec![first.scene.as_str()];
                for scenario in scenarios {
                    if !scenes.contains(&scenario.scene.as_str()) {
                        scenes.push(&scenario.scene);
                    }
                }
                Some(Packaged::make(&scenes)?)
            }
            _ => None,
        };
        // The client finds `content/` from the working directory.
        let (client, from) = match &packaged {
            Some(packaged) => (packaged.game(), packaged.empty_folder()),
            None => (build(root, features, Profile::Dev)?, root.to_path_buf()),
        };
        // The scene that the package starts with by itself.
        let own_scene = packaged.as_ref().and(scenarios.first()).map(|s| &s.scene);
        for scenario in scenarios {
            total += 1;
            println!("\n{}", scenario.name);
            let dirs = Dirs {
                out: out_root.join(&scenario.name),
                golden: golden_root.join(scenario.golden_of.as_ref().unwrap_or(&scenario.name)),
                all: golden_root.clone(),
            };
            // A replay can reach a Save: it must leave the project alone.
            let before = match &scenario.replay {
                Some(_) => Some(project_files(root)?),
                None => None,
            };
            let mut args = scenario.client_args(&dirs.out);
            if own_scene == Some(&scenario.scene) {
                let at = args.iter().position(|arg| arg == "--scene");
                at.map(|at| args.drain(at..at + 2));
            }
            let copy = (!scenario.writes.is_empty()).then(|| out_root.join("project-copy"));
            let mut before_in_copy = None;
            if let Some(copy) = &copy {
                copy_project(root, copy)?;
                before_in_copy = Some(project_files(copy)?);
                // The replay is not in it.
                if let Some(at) = args.iter().position(|arg| arg == "--replay") {
                    args[at + 1] = root.join(&args[at + 1]).to_string_lossy().into_owned();
                }
            }
            let world = scenario.big_world.map(big_world::small).transpose()?;
            let project = scenario.project.as_ref().map(|folder| root.join(folder));
            let own = copy.as_ref().or(world.as_ref()).or(project.as_ref());
            let from = own.unwrap_or(&from);
            let server = match scenario.server.is_empty() {
                true => None,
                false => Some(GameServer::start()?),
            };
            args.extend(server.iter().flat_map(GameServer::client_args));
            let leaves_nothing = copy.is_none() && server.is_none();
            let captured = capture(from, &client, &args, &dirs.out, leaves_nothing);
            let captured = match &server {
                Some(server) => captured.and_then(|capture| {
                    server.check(&scenario.server)?;
                    Ok(capture)
                }),
                None => captured,
            };
            let captured = match (&copy, &before_in_copy) {
                (Some(copy), Some(before)) => captured.and_then(|capture| {
                    let written = changed_files(before, &project_files(copy)?);
                    as_expected(&scenario.writes, &written).map(|()| capture)
                }),
                _ => captured,
            };
            let changed = match &before {
                Some(before) => changed_files(before, &project_files(root)?),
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
            // On every system the log says what drew. Only the reference
            // platform holds it to the recorded driver; on the Windows job
            // the install script is what makes it lavapipe.
            let Reference { device, driver } = &capture.reference;
            if !std::mem::replace(&mut announced, true) {
                println!("  on {device}, {driver}, {}", cpu_model());
            }
            if REFERENCE_PLATFORM
                && check_reference(recorded.as_ref(), &capture.reference, blessing_all)?
            {
                recorded = Some(capture.reference.clone());
                new_reference = recorded.clone();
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
            println!("next, for the scenarios with a server: cargo xtask verify --server --bless");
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

/// An error that names what a run wrote and should not have, or the reverse.
fn as_expected(expected: &[String], written: &[String]) -> Result<(), String> {
    let written: Vec<String> = written.iter().map(|file| file.replace('\\', "/")).collect();
    let is = |file: &str, name: &str| match name.ends_with('/') {
        true => file.starts_with(name),
        false => file == name,
    };
    let missing = |name: &&String| !written.iter().any(|file| is(file, name));
    if let Some(name) = expected.iter().find(missing) {
        return Err(format!("the run did not write {name}"));
    }
    let more = |file: &&String| !expected.iter().any(|name| is(file, name));
    let more: Vec<String> = written.iter().filter(more).cloned().collect();
    match more[..] {
        [] => Ok(()),
        _ => Err(format!("the run also wrote {}", more.join(", "))),
    }
}

/// Compares one finished run with its goldens and prints a line per check.
fn check(
    scenario: &Scenario,
    actual: &[FrameCounters],
    dirs: &Dirs,
    Mode { bless, images }: Mode,
) -> Result<bool, String> {
    if actual.is_empty() {
        println!("  FAILED  the run captured no frame");
        return Ok(false);
    }
    let mut over = over_the_limit(scenario, actual);
    over.extend(shadow_draws_over(actual));
    for line in &over {
        println!("  counters  FAILED  {line}");
    }
    let mut passed = over.is_empty();
    let own_golden = scenario.golden_of.is_none();
    let bless = bless && own_golden;
    if own_golden {
        passed &= check_counters(actual, dirs, bless, images)?;
    }

    if !images {
        for frame in actual {
            passed &= check_drawn(&frame.image, scenario, dirs)?;
        }
        return Ok(passed);
    }
    let golden = Images {
        dir: &dirs.golden,
        tolerance: scenario.tolerance,
        bless,
    };
    for frame in actual {
        passed &= check_frame(&frame.image, &dirs.out, &golden)?;
        let actual = &dirs.out.join(&frame.image);
        if let Some(similar) = &scenario.similar_to {
            passed &= report(actual, check_similar(actual, &dirs.all, similar));
        }
        if let Some(trail) = &scenario.trail {
            passed &= report(actual, check_trail(actual, &dirs.all, trail));
        }
    }
    if bless {
        remove_stale_frames(actual, &dirs.golden)?;
    } else if own_golden {
        for name in stale_frames(actual, &dirs.golden)? {
            println!("  {name}  FAILED  the golden has it, and it is not captured");
            passed = false;
        }
    }
    Ok(passed)
}

/// Compares the counters with the scenario's own golden.
/// `reference` is false off the reference platform.
fn check_counters(
    actual: &[FrameCounters],
    dirs: &Dirs,
    bless: bool,
    reference: bool,
) -> Result<bool, String> {
    if bless {
        fs::create_dir_all(&dirs.golden).map_err(at(&dirs.golden))?;
    }
    let counters_file = dirs.golden.join("counters.json");
    let expected: Option<Vec<FrameCounters>> = read_json(&counters_file)?;
    let differences = match &expected {
        Some(expected) => counter_differences(expected, actual, reference),
        None => vec![no_golden(&dirs.golden)],
    };
    if differences.is_empty() {
        println!("  counters  match");
    } else if bless {
        write_json(&counters_file, &actual)?;
        println!("  counters  BLESSED");
    } else {
        for line in differences {
            println!("  counters  FAILED  {line}");
        }
        return Ok(false);
    }
    Ok(true)
}

/// `dir` may be another scenario's folder, and `--bless` writes only there.
fn no_golden(dir: &Path) -> String {
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    format!("no golden yet; look at the capture, then run with --bless {name}")
}

/// A counter's value; of one that has a value for each cascade, the sum.
fn total(value: &serde_json::Value) -> Option<u64> {
    match value.as_array() {
        Some(cascades) => cascades.iter().map(total).sum(),
        None => value.as_u64(),
    }
}

/// One line per frame in which a cascade of the sun's shadow has more draws than the
/// opaque meshes. Both are one for each block that holds a mesh of the frame,
/// whatever the camera or the cascade sees of it.
fn shadow_draws_over(actual: &[FrameCounters]) -> Vec<String> {
    let mut lines = Vec::new();
    for FrameCounters {
        frame, counters, ..
    } in actual
    {
        let value = |name| counters.get(name).unwrap_or(&serde_json::Value::Null);
        let shadow = value("shadow_indirect_draws");
        let opaque = value("geometry_indirect_draws");
        let fits = |draws: &serde_json::Value| Some(draws.as_u64()? <= opaque.as_u64()?);
        let cascades = shadow.as_array().filter(|cascades| !cascades.is_empty());
        if !cascades.is_some_and(|all| all.iter().all(|draws| fits(draws) == Some(true))) {
            lines.push(format!(
                "frame {frame}: {shadow} shadow draws, one number for each cascade, \
                 and none may be above the {opaque} opaque ones"
            ));
        }
    }
    lines
}

/// One line per counter above the scenario's limit for it.
fn over_the_limit(scenario: &Scenario, actual: &[FrameCounters]) -> Vec<String> {
    let mut lines = Vec::new();
    for (name, limit) in &scenario.limits {
        for FrameCounters {
            frame, counters, ..
        } in actual
        {
            match counters.get(name).and_then(total) {
                Some(value) if value <= *limit => {}
                Some(value) => lines.push(format!(
                    "frame {frame}: {name} is {value}, the limit is {limit}"
                )),
                None => lines.push(format!("frame {frame}: {name} has a limit and is missing")),
            }
        }
    }
    lines
}

/// The names in `dir`, sorted; none when there is no such folder.
fn entries(dir: &Path) -> Result<Vec<String>, String> {
    let list = match fs::read_dir(dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        list => list.map_err(at(dir))?,
    };
    let mut names = Vec::new();
    for entry in list {
        let name = entry.map_err(at(dir))?.file_name();
        names.push(name.to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

/// The captured frames that `dir` has an image of.
fn frame_images(dir: &Path) -> Result<Vec<String>, String> {
    let mut names = entries(dir)?;
    names.retain(|name| name.starts_with("frame_"));
    Ok(names)
}

fn frame_number(image: &str) -> Option<u32> {
    let digits = image.strip_prefix("frame_")?.strip_suffix(".png")?;
    digits.parse().ok()
}

/// What can be said of a capture where there is no golden to compare it
/// with: it has the size the scenario asked for, and something is in it.
fn check_drawn(name: &str, scenario: &Scenario, dirs: &Dirs) -> Result<bool, String> {
    let path = dirs.out.join(name);
    let image = read_png(&path).map_err(at(&path))?;
    // A preset's size is not known here.
    let asked = scenario.size.map(|(width, height)| [width, height]);
    let (pixels, _) = image.rgba().as_chunks::<4>();
    let verdict = if let Some(asked) = asked.filter(|asked| *asked != image.size()) {
        format!("is {:?}, the scenario asks for {asked:?}", image.size())
    } else if pixels.iter().all(|pixel| Some(pixel) == pixels.first()) {
        "is one colour: nothing was drawn".to_string()
    } else {
        println!("  {name}  drawn; not compared on this system");
        return Ok(true);
    };
    println!("  {name}  FAILED  {verdict}\n    see {}", path.display());
    Ok(false)
}

/// Compares one captured frame in `out` with its golden of the same name. A
/// frame that differs gets `.expected.png` and `.diff.png` written beside it
/// (no difference image when the two are not the same size).
fn check_frame(name: &str, out: &Path, golden: &Images) -> Result<bool, String> {
    let Images {
        dir,
        tolerance,
        bless,
    } = *golden;
    let (actual_path, golden_path) = (out.join(name), dir.join(name));
    let actual = read_png(&actual_path).map_err(at(&actual_path))?;
    let golden = match read_png(&golden_path) {
        Ok(golden) => Some(golden),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(at(&golden_path)(e)),
    };
    let beside = |what: &str, image: &Image| {
        let path = actual_path.with_extension(format!("{what}.png"));
        write_png(&path, image).map_err(at(&path))
    };

    let (verdict, passed) = match &golden {
        None => (no_golden(dir), false),
        Some(golden) => match compare(&actual, golden, tolerance) {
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

/// Prints what was found of a capture, good or bad.
fn report(actual: &Path, verdict: Result<String, String>) -> bool {
    let name = actual.file_name().unwrap_or_default().to_string_lossy();
    match &verdict {
        Ok(found) => println!("  {name}  {found}"),
        Err(why) => println!("  {name}  FAILED  {why}\n    see {}", actual.display()),
    }
    verdict.is_ok()
}

/// How far from a pixel that anti-aliasing changes the similarity is still that of the
/// edge: as far as its window reaches.
const AROUND_EDGES: usize = 5;

/// Holds a captured frame to the look of another scenario's golden of it.
fn check_similar(actual: &Path, goldens: &Path, similar: &Similar) -> Result<String, String> {
    let name = actual.file_name().unwrap_or_default();
    let golden = |scenario: &str| read_golden(&goldens.join(scenario).join(name));
    let Similar {
        scenario,
        at_least,
        edges,
    } = similar;
    let image = read_png(actual).map_err(at(actual))?;
    let reference = golden(scenario)?;
    let mut parts = vec![("", Mask::all(reference.size()), *at_least)];
    if let Some(edges) = edges {
        let mut mask = Mask::none(reference.size());
        let without = golden(&edges.without)?;
        mask.add_differing(&without, &reference, SAME_LOOK)
            .map_err(|sizes| other_size(scenario, sizes))?;
        let mask = mask.widened(AROUND_EDGES);
        if let Ok(value) = similarity_in(&without, &reference, &mask)
            && value >= edges.at_least
        {
            return Err(format!(
                "{} has {value:.4} at the edges too, so at least {} says nothing",
                edges.without, edges.at_least
            ));
        }
        parts.push((" at the edges", mask, edges.at_least));
    }
    let (mut found, mut passed) = (Vec::new(), true);
    for (part, mask, at_least) in parts {
        match similarity_in(&image, &reference, &mask) {
            Ok(value) => {
                passed &= value >= at_least;
                found.push(format!("{value:.4}{part}, at least {at_least}"));
            }
            Err(NoSimilarity::Sizes(sizes)) => return Err(other_size(scenario, sizes)),
            Err(NoSimilarity::NoWindow) => {
                passed = false;
                found.push(format!("nothing to compare{part}"));
            }
        }
    }
    let found = format!("similarity with {scenario}: {}", found.join("; "));
    if passed { Ok(found) } else { Err(found) }
}

/// What a channel may be off in two pictures that show the same.
const SAME_LOOK: u8 = 2;
/// The resolve reads the pixels around the one that it writes.
const AROUND_A_THING: usize = 2;
/// A thing that covers less than this share of the picture is not in it as it should be.
const LEAST_COVERED: f64 = 0.01;

/// Whether anything is left where a thing has been.
fn check_trail(actual: &Path, goldens: &Path, trail: &Trail) -> Result<String, String> {
    let empty = goldens.join(&trail.empty);
    let [empty_frame] = &frame_images(&empty)?[..] else {
        return Err(format!("{} must have one frame", trail.empty));
    };
    let empty = read_golden(&empty.join(empty_frame))?;
    let mut covered = Mask::none(empty.size());
    let crossing = goldens.join(&trail.crossing);
    let frames = frame_images(&crossing)?;
    for (index, name) in frames.iter().enumerate() {
        let mut there = Mask::none(empty.size());
        let frame = read_golden(&crossing.join(name))?;
        there
            .add_differing(&frame, &empty, SAME_LOOK)
            .map_err(|sizes| other_size(&trail.empty, sizes))?;
        // A frame that is not there, or is an old one, would make the place too small or too large.
        if index > 0 && frame_number(name) != frame_number(&frames[index - 1]).map(|n| n + 1) {
            return Err(format!("{} lacks a frame before {name}", trail.crossing));
        }
        if (index == 0 || index + 1 == frames.len()) && there.count() > 0 {
            return Err(format!(
                "{name} of {} shows the thing: it must come and go",
                trail.crossing
            ));
        }
        covered.add(&there);
    }
    let covered = covered.widened(AROUND_A_THING);
    let [width, height] = empty.size().map(|side| side as usize);
    if (covered.count() as f64) < LEAST_COVERED * (width * height) as f64 {
        return Err(format!("nothing crosses {}", trail.crossing));
    }

    let image = read_png(actual).map_err(at(actual))?;
    let golden = goldens
        .join(&trail.golden)
        .join(actual.file_name().unwrap_or_default());
    let result = compare_in(&image, &read_golden(&golden)?, trail.tolerance, &covered)
        .map_err(|sizes| other_size(&trail.golden, sizes))?;
    let found = format!(
        "{} of the {} pixels where the thing was differ, largest difference {}",
        result.differing, result.total, result.max_delta
    );
    if result.passed() {
        return Ok(found);
    }
    let diff = actual.with_extension("trail.png");
    write_png(&diff, &result.diff).map_err(at(&diff))?;
    Err(found)
}

/// A golden of another scenario, which that one has blessed before.
fn read_golden(path: &Path) -> Result<Image, String> {
    read_png(path).map_err(at(path))
}

fn other_size(scenario: &str, SizeMismatch { actual, golden }: SizeMismatch) -> String {
    format!("is {actual:?}, {scenario} is {golden:?}")
}

/// Golden frames that the scenario no longer captures: they would never be compared
/// again, and [`check_trail`] would still go by them.
fn stale_frames(captured: &[FrameCounters], golden: &Path) -> Result<Vec<String>, String> {
    let mut names = frame_images(golden)?;
    names.retain(|name| !captured.iter().any(|f| f.image == *name));
    Ok(names)
}

fn remove_stale_frames(captured: &[FrameCounters], golden: &Path) -> Result<(), String> {
    for name in stale_frames(captured, golden)? {
        let path = golden.join(&name);
        fs::remove_file(&path).map_err(at(&path))?;
        println!("  {name}  removed, no longer captured");
    }
    Ok(())
}

/// The counters that the GPU works out. Each GPU rounds in its own way, so off the
/// reference platform only a scenario's `limits` hold them.
const FROM_THE_GPU: [&str; 1] = ["max_lights_in_cluster"];

/// One line per counter that is not what the golden says.
fn counter_differences(
    expected: &[FrameCounters],
    actual: &[FrameCounters],
    reference: bool,
) -> Vec<String> {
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
            if !reference && FROM_THE_GPU.contains(&name.as_str()) {
                continue;
            }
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

/// The client's exit code when its script stopped the run
/// (`game_client`'s `replay::ScriptFailed`).
const SCRIPT_FAILED: i32 = 3;

/// How the client begins a line about its check of the GPU's culling
/// (`rust_engine`'s `render_thread::FrameAck::check_culling`).
const CULLING: &str = "culling  ";

/// The driver that the goldens are made with. Another system draws with what it has.
pub fn use_lavapipe(command: &mut Command) {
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
}

/// Where lavapipe keeps what it compiled, beside the folders of the scenarios and for one run of
/// this. In the one of the user it takes what was compiled for another vector width for its own,
/// and then each start crashes.
const SHADER_CACHE: &str = "shader-cache";

/// How often a scenario starts at most while lavapipe [breaks its heap](broke_its_heap).
const STARTS: u32 = 3;

/// What glibc says when that happens, each a whole line.
const BROKEN_HEAP: [&str; 5] = [
    "corrupted double-linked list (not small)",
    "double free or corruption (!prev)",
    "double free or corruption (out)",
    "free(): corrupted unsorted chunks",
    "malloc(): invalid size (unsorted)",
];

/// If the run ended as with the known fault of lavapipe (CRU-255), what glibc said: a race in
/// Mesa, which the vector width of [`use_lavapipe`] sets off while shaders are compiled. Only
/// as long as the client has not made its folder `out`, for a picture or for what a script saw.
fn broke_its_heap<'a>(signal: Option<i32>, stderr: &'a str, out: &Path) -> Option<&'a str> {
    const SIGABRT: i32 = 6;
    let last = stderr.lines().rfind(|line| !line.trim().is_empty())?;
    let is_known = signal == Some(SIGABRT) && BROKEN_HEAP.contains(&last);
    let is_empty = matches!(out.try_exists(), Ok(false));
    (REFERENCE_PLATFORM && is_known && is_empty).then_some(last)
}

/// What ended a process that did not end by itself.
fn signal_of(status: &ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    return std::os::unix::process::ExitStatusExt::signal(status);
    #[cfg(not(unix))]
    {
        let _ = status;
        None
    }
}

/// Runs the client with these arguments, which have it capture into `out`. `leaves_nothing`:
/// a run that is stopped changes nothing that the next one could see.
fn capture(
    from: &Path,
    client: &Path,
    args: &[String],
    out: &Path,
    leaves_nothing: bool,
) -> Result<Capture, String> {
    match fs::remove_dir_all(out) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(at(out)(error)),
        _ => {}
    }
    let mut command = Command::new(client);
    command.current_dir(from).args(args);
    // What the editor runs of it is that of this checkout, also from the copy of a project.
    let project = root().join("Cargo.toml");
    command.env(
        "CARGO_ALIAS_XTASK",
        format!(
            "run --quiet --package xtask --manifest-path {} --",
            project.display()
        ),
    );
    use_lavapipe(&mut command);
    command.env("MESA_SHADER_CACHE_DIR", out.with_file_name(SHADER_CACHE));
    let mut starts = 1;
    let output = loop {
        let output = command.output().map_err(at(client))?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        let fault = broke_its_heap(signal_of(&output.status), &stderr, out);
        let Some(fault) = fault.filter(|_| leaves_nothing && starts < STARTS) else {
            break output;
        };
        println!("  started again, as lavapipe broke its heap (CRU-255): {fault}");
        starts += 1;
    };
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
    // What the GPU's culling got otherwise than the CPU's test.
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if line.starts_with(CULLING) {
            println!("  {line}");
        }
    }
    let file = out.join("counters.json");
    read_json(&file)?.ok_or_else(|| format!("the client wrote no {}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERIFY: Mode = Mode {
        bless: false,
        images: true,
    };

    /// The client is a script. `$2` counts its runs, and `$1` is the folder of the captures.
    #[cfg(target_os = "linux")]
    fn run_script(name: &str, script: &str, leaves_nothing: bool) -> (Result<(), String>, usize) {
        let dirs = dirs(name);
        let runs = dirs.out.with_extension("runs");
        let _ = fs::remove_file(&runs);
        let script = format!(
            r#"say() {{ echo "$1" >&2; }}
            run=$(($(cat "$2" 2>/dev/null | wc -l) + 1)); echo >> "$2"
            {script}
            mkdir -p "$1"
            echo '{{"device": "d", "driver": "v", "frames": []}}' > "$1/counters.json""#
        );
        let folders = [&dirs.out, &runs].map(|it| it.display().to_string());
        let args = ["-c", &script, "sh"].map(String::from);
        let args: Vec<_> = args.into_iter().chain(folders).collect();
        let (from, client) = (Path::new("/"), Path::new("/bin/sh"));
        let result = capture(from, client, &args, &dirs.out, leaves_nothing);
        let starts = fs::read_to_string(&runs).expect("it ran").lines().count();
        (result.map(|_| ()), starts)
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_scenario_starts_again_after_the_known_fault_of_the_driver() {
        let twice = "[ $run -gt 2 ] || { say 'double free or corruption (!prev)'; kill -ABRT $$; }";
        assert_eq!(run_script("starts_again", twice, true), (Ok(()), 3));
        // Not where the first run may have left something behind.
        let (result, starts) = run_script("starts_once", twice, false);
        assert!(result.is_err());
        assert_eq!(starts, 1);

        let always = "say 'malloc(): invalid size (unsorted)'; kill -ABRT $$";
        let (result, starts) = run_script("starts_no_more", always, true);
        assert!(result.expect_err("broken").contains("invalid size"));
        assert_eq!(starts, 3);

        // The second failure is another one, and that is what is said.
        let other = "[ $run = 1 ] || { say 'an assert failed'; exit 3; }
            say 'malloc(): invalid size (unsorted)'; kill -ABRT $$";
        let (result, starts) = run_script("fails_then", other, true);
        assert!(result.expect_err("failed").contains("an assert failed"));
        assert_eq!(starts, 2);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_scenario_that_fails_in_another_way_starts_once() {
        let known = "say 'malloc(): invalid size (unsorted)'";
        let scripts = [
            (
                "another_text",
                "say 'free(): invalid pointer'; kill -ABRT $$".to_string(),
            ),
            (
                "more_text",
                "say 'malloc(): invalid size (unsorted) x'; kill -ABRT $$".into(),
            ),
            (
                "not_last",
                format!("{known}; say 'it panicked'; kill -ABRT $$"),
            ),
            ("another_signal", format!("{known}; kill -SEGV $$")),
            ("by_itself", format!("{known}; exit 3")),
            (
                "a_picture",
                format!(r#"mkdir "$1"; echo > "$1/frame_00001.png"; {known}; kill -ABRT $$"#),
            ),
            (
                "its_ui",
                format!(r#"mkdir "$1"; echo > "$1/ui.json"; {known}; kill -ABRT $$"#),
            ),
        ];
        for (name, script) in scripts {
            let (result, starts) = run_script(name, &script, true);
            assert!(result.is_err(), "{name}");
            assert_eq!(starts, 1, "{name}");
        }
    }

    #[test]
    fn a_run_writes_what_its_scenario_names_and_no_more() {
        let named = strings(&["content/a.scene", "content/b.scene"]);
        assert_eq!(
            as_expected(&named, &strings(&["content/b.scene", r"content\a.scene"])),
            Ok(())
        );
        let folder = strings(&["content/c/"]);
        assert_eq!(
            as_expected(&folder, &strings(&["content/c/1", "content/c/2"])),
            Ok(())
        );
        assert!(as_expected(&folder, &[]).is_err());
        let missing = as_expected(&named, &named[..1]).expect_err("refused");
        assert!(
            missing.contains("did not write content/b.scene"),
            "{missing}"
        );
        let more = as_expected(&named[..1], &named).expect_err("refused");
        assert!(more.contains("also wrote content/b.scene"), "{more}");
    }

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
            size: Some((4, 2)),
            preset: None,
            args: Vec::new(),
            tolerance: Default::default(),
            limits: Default::default(),
            golden_of: None,
            similar_to: None,
            anti_aliasing: false,
            render_scale_percent: None,
            trail: None,
            writes: vec![],
            big_world: None,
            project: None,
            server: Default::default(),
        }
    }

    fn frame(frame: u32, counters: &[(&str, u64)]) -> FrameCounters {
        let counters = counters
            .iter()
            .map(|(name, value)| (name.to_string(), (*value).into()));
        // Every frame has these.
        let draws = [
            ("geometry_indirect_draws".into(), 1.into()),
            ("shadow_indirect_draws".into(), vec![1; 4].into()),
        ];
        FrameCounters {
            frame,
            image: format!("frame_{frame:05}.png"),
            counters: draws.into_iter().chain(counters).collect(),
        }
    }

    #[test]
    fn a_cascade_has_no_more_draws_than_the_opaque_meshes() {
        let drawn = |shadow: Option<serde_json::Value>| {
            let mut frame = frame(7, &[("geometry_indirect_draws", 2)]);
            let name = "shadow_indirect_draws";
            frame.counters.remove(name);
            frame.counters.extend(shadow.map(|s| (name.into(), s)));
            shadow_draws_over(&[frame]).len()
        };
        let list = |draws: [u32; 4]| Some(draws.into_iter().collect());
        assert_eq!(drawn(list([2, 2, 2, 2])), 0);
        assert_eq!(drawn(list([0, 0, 0, 0])), 0);
        assert_eq!(drawn(list([0, 0, 3, 0])), 1);
        assert_eq!(drawn(None), 1);
        assert_eq!(drawn(Some(1.into())), 1, "not a list");
        assert_eq!(drawn(Some(Vec::<u32>::new().into())), 1, "empty");
        assert_eq!(drawn(Some(vec!["1"].into())), 1, "not numbers");
    }

    /// A 4x2 image of one grey level.
    fn grey(level: u8) -> Image {
        Image::new([4, 2], [level, level, level, 255].repeat(8)).expect("4x2")
    }

    /// Empty output and golden folders for one test.
    fn dirs(test: &str) -> Dirs {
        let base = crate::project::scratch(test);
        let dirs = Dirs {
            out: base.join("out"),
            golden: base.join("golden"),
            all: base.join("all"),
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
                names: strings(&["greybox"]),
                ..Options::default()
            }
        );
        assert!(Options::parse(&strings(&["--blesss"]), true).is_err());
        for other in ["--bless", "--server"] {
            assert!(Options::parse(&strings(&[other, "--packaged"]), true).is_err());
        }
        let parse = |args: &[&str]| Options::parse(&strings(args), true).expect("parses");
        assert!(parse(&["--bless"]).is_whole());
        assert!(!parse(&["--bless", "--server"]).is_whole());
        assert!(!parse(&["--bless", "greybox"]).is_whole());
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
        let everything = Options::default();
        assert_eq!(
            names(&everything),
            [
                (vec![], strings(&["game_a", "game_b"])),
                (strings(&["editor"]), strings(&["editor_a", "editor_b"])),
            ]
        );
        let one = Options {
            names: strings(&["editor_b"]),
            ..Options::default()
        };
        assert_eq!(
            names(&one),
            [(strings(&["editor"]), strings(&["editor_b"]))]
        );
        let unknown = Options {
            names: strings(&["nope"]),
            ..Options::default()
        };
        assert!(
            unknown
                .select(all.clone())
                .expect_err("unknown")
                .contains("game_a, editor_b")
        );
    }

    /// Left out of a whole run, and an error when asked for by name: a green
    /// run must not mean that nothing ran.
    #[test]
    fn a_package_runs_what_needs_neither_the_editor_nor_the_harness() {
        let mut flight = scenario("flight", &[], &[0]);
        flight.args = strings(&["--camera-path", "a.ron"]);
        let mut preset = scenario("preset", &[], &[0]);
        preset.preset = Some("floor".into());
        let editor = scenario("editor", &["editor"], &[0]);
        let all = vec![editor, flight, preset, scenario("game", &[], &[0])];
        let select = |names: &[&str]| {
            Options {
                packaged: true,
                names: strings(names),
                ..Options::default()
            }
            .select(all.clone())
        };
        let groups = select(&[]).expect("selected");
        let names: Vec<_> = groups.values().flatten().map(|s| &s.name).collect();
        assert_eq!(names, ["game"]);
        for name in ["editor", "flight", "preset"] {
            assert!(select(&[name]).is_err(), "{name}");
        }
    }

    /// CI has no SpacetimeDB, so a run without `--server` says nothing of them.
    #[test]
    fn those_with_a_server_run_only_when_asked_for() {
        let mut demo = scenario("demo", &["editor"], &[0]);
        demo.server.insert("SELECT 1".into(), "[[1]]".into());
        let all = vec![demo, scenario("game", &[], &[0])];
        let select = |server: bool, names: &[&str]| {
            let names = strings(names);
            let options = Options {
                server,
                names,
                ..Options::default()
            };
            let groups = options.select(all.clone()).ok()?;
            let names = groups.into_values().flatten().map(|s| s.name);
            Some(names.collect::<Vec<_>>())
        };
        for server in [false, true] {
            let (own, other) = match server {
                true => ("demo", "game"),
                false => ("game", "demo"),
            };
            assert_eq!(select(server, &[]), Some(strings(&[own])));
            assert_eq!(select(server, &[own]), Some(strings(&[own])));
            assert_eq!(select(server, &[other]), None);
        }
    }

    #[test]
    fn a_changed_counter_is_named_with_its_frame() {
        let golden = [
            frame(0, &[("draw_calls", 6), ("triangles", 100)]),
            frame(60, &[("draw_calls", 6)]),
        ];
        let mut actual = golden.clone();
        assert!(counter_differences(&golden, &actual, true).is_empty());

        actual[1].counters.insert("draw_calls".into(), 7.into());
        actual[0].counters.remove("triangles");
        assert_eq!(
            counter_differences(&golden, &actual, true),
            [
                "frame 0: triangles is missing, expected 100",
                "frame 60: draw_calls is 7, expected 6"
            ]
        );
        assert_eq!(
            counter_differences(&golden, &actual[..1], true),
            ["frames [0] were captured, the golden has [0, 60]"]
        );

        let most = |lights| [frame(0, &[("max_lights_in_cluster", lights)])];
        assert_eq!(counter_differences(&most(61), &most(60), true).len(), 1);
        assert!(counter_differences(&most(61), &most(60), false).is_empty());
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
            "frames":[{"frame":3,"image":"frame_00003.png",
            "counters":{"draw_calls":6,"geometry_indirect_draws":1,
            "shadow_indirect_draws":[1,1,1,1]}}]}"#;
        let capture: Capture = serde_json::from_str(text).expect("parses");
        assert_eq!(capture.reference.driver, "Mesa 1");
        assert_eq!(capture.frames, [frame(3, &[("draw_calls", 6)])]);
        // The golden keeps the frame and its counters, and nothing of the machine.
        assert_eq!(
            serde_json::to_string(&capture.frames).expect("serialises"),
            concat!(
                r#"[{"frame":3,"counters":{"draw_calls":6,"geometry_indirect_draws":1,"#,
                r#""shadow_indirect_draws":[1,1,1,1]}}]"#
            )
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
        // One that is left by hand would still tell another scenario where a thing was.
        write_png(&dirs.golden.join("frame_00000.png"), &grey(10)).expect("stale golden");
        assert_eq!(check(&scenario, &counters, &dirs, VERIFY), Ok(false));
        let _ = fs::remove_dir_all(dirs.out.parent().expect("base"));
    }

    #[test]
    fn a_counter_above_its_limit_fails_with_and_without_bless() {
        let dirs = dirs("limit");
        let mut scenario = scenario("demo", &[], &[0]);
        scenario.limits = BTreeMap::from([("gpu_memory_bytes".into(), 100)]);
        write_png(&dirs.out.join("frame_00000.png"), &grey(50)).expect("capture");
        let bless = Mode {
            bless: true,
            ..VERIFY
        };
        let run = |counters: &[FrameCounters], mode| check(&scenario, counters, &dirs, mode);

        let at_the_limit = [frame(0, &[("gpu_memory_bytes", 100)])];
        assert_eq!(run(&at_the_limit, bless), Ok(true));
        assert_eq!(run(&at_the_limit, VERIFY), Ok(true));

        let above = [frame(0, &[("gpu_memory_bytes", 101)])];
        assert_eq!(run(&above, bless), Ok(false));
        // Its golden says 101 now, so only the limit is left to fail.
        assert_eq!(run(&above, VERIFY), Ok(false));

        // A counter that got another name must not lose its limit.
        assert_eq!(run(&[frame(0, &[("memory", 1)])], bless), Ok(false));
        assert_eq!(run(&[], bless), Ok(false));
        let _ = fs::remove_dir_all(dirs.out.parent().expect("base"));
    }

    /// Goldens of other scenarios: a picture of 40 x 30 for each name and frame.
    fn write_goldens(dirs: &Dirs, goldens: &[(&str, u32, Image)]) {
        for (name, frame, image) in goldens {
            let folder = dirs.all.join(name);
            fs::create_dir_all(&folder).expect("folder");
            write_png(&folder.join(format!("frame_{frame:05}.png")), image).expect("golden");
        }
    }

    /// 40 x 30, one grey level for each column.
    fn columns(level: impl Fn(u32) -> u8) -> Image {
        let pixels = (0..30).flat_map(|_| 0..40).map(level);
        let rgba = pixels.flat_map(|level| [level, level, level, 255]);
        Image::new([40, 30], rgba.collect()).expect("40x30")
    }

    #[test]
    fn a_frame_must_look_like_another_scenarios_and_bless_does_not_lift_it() {
        let dirs = dirs("similar");
        let mut scenario = scenario("near", &[], &[7]);
        let similar = Similar {
            scenario: "reference".into(),
            at_least: 0.9,
            edges: None,
        };
        scenario.similar_to = Some(similar.clone());
        let frame = [frame(7, &[])];
        let edge = |at: u32| columns(move |x| if x < at { 40 } else { 200 });
        let smooth = columns(|x| [40, 120, 200][(x as usize).clamp(19, 21) - 19]);
        let mut passes = |image: &Image, similar: &Similar| {
            write_png(&dirs.out.join(&frame[0].image), image).expect("written");
            scenario.similar_to = Some(similar.clone());
            let [blessed, verified] = [true, false].map(|bless| {
                let images = true;
                check(&scenario, &frame, &dirs, Mode { bless, images }).expect("checked")
            });
            assert_eq!(blessed, verified);
            verified
        };
        assert!(!passes(&smooth, &similar), "there is no reference");
        let goldens = [
            ("reference", 7, smooth.clone()),
            ("aliased", 7, edge(20)),
            ("nothing_smooth", 7, smooth.clone()),
        ];
        write_goldens(&dirs, &goldens);
        assert!(passes(&smooth, &similar));
        assert!(!passes(&columns(|_| 40), &similar));

        // The jagged one passes as a whole, for most of it is flat. Its edges tell.
        assert!(passes(&edge(20), &similar));
        let with_edges = |without: &str| Similar {
            edges: Some(scenario::Edges {
                without: without.into(),
                at_least: 0.95,
            }),
            ..similar.clone()
        };
        assert!(!passes(&edge(20), &with_edges("aliased")));
        assert!(passes(&smooth, &with_edges("aliased")));
        let mut low = with_edges("aliased");
        low.edges.as_mut().expect("edges").at_least = 0.1;
        assert!(!passes(&smooth, &low), "the jagged one would pass");
        assert!(!passes(&smooth, &with_edges("nothing_smooth")), "no edges");
        let _ = fs::remove_dir_all(dirs.out.parent().expect("base"));
    }

    #[test]
    fn what_a_thing_leaves_behind_fails_where_it_has_been() {
        let dirs = dirs("trail");
        let mut scenario = scenario("after", &[], &[9]);
        scenario.trail = Some(Trail {
            crossing: "crossing".into(),
            empty: "empty".into(),
            golden: "still".into(),
            tolerance: Tolerance {
                channel: 2,
                fraction: 0.0005,
            },
        });
        let frame = [frame(9, &[])];
        // Two columns wide, in columns 10 to 13 in the end.
        let thing = |at: u32| columns(move |x| if x / 2 == at / 2 { 200 } else { 50 });
        let mut goldens = vec![
            ("crossing", 3, thing(10)),
            ("crossing", 4, thing(12)),
            ("crossing", 2, columns(|_| 50)),
            ("crossing", 5, columns(|_| 50)),
            ("empty", 0, columns(|_| 50)),
            ("still", 9, columns(|_| 50)),
        ];
        write_goldens(&dirs, &goldens);
        let passes = |image: &Image| {
            write_png(&dirs.out.join(&frame[0].image), image).expect("written");
            let bless = Mode {
                bless: true,
                images: true,
            };
            check(&scenario, &frame, &dirs, bless).expect("checked")
        };
        assert!(passes(&columns(|_| 50)));
        // Three levels, in one column: too faint to see, and enough.
        assert!(!passes(&columns(|x| if x == 13 { 53 } else { 50 })));
        assert!(dirs.out.join("frame_00009.trail.png").exists());
        assert!(!passes(&columns(|x| if x == 15 { 53 } else { 50 })));
        // Where it has not been, that is not a trail.
        assert!(passes(&columns(|x| if x == 30 { 53 } else { 50 })));

        // One that stands still, or a frame that is missing, is not a crossing.
        let first = dirs.all.join("crossing/frame_00002.png");
        write_png(&first, &thing(10)).expect("written");
        assert!(!passes(&columns(|_| 50)));
        write_goldens(&dirs, &goldens);
        assert!(passes(&columns(|_| 50)));
        let middle = dirs.all.join("crossing/frame_00003.png");
        fs::remove_file(&middle).expect("removed");
        assert!(!passes(&columns(|_| 50)));

        // A thing that is never there cannot pass for one that leaves nothing.
        goldens[0].2 = columns(|_| 50);
        goldens[1].2 = columns(|_| 50);
        write_goldens(&dirs, &goldens);
        assert!(!passes(&columns(|_| 50)));
        let _ = fs::remove_dir_all(dirs.out.parent().expect("base"));
    }

    #[test]
    fn another_scenarios_golden_is_compared_and_never_written() {
        let dirs = dirs("other");
        let mut scenario = scenario("far", &[], &[0]);
        scenario.golden_of = Some("near".into());
        let golden = dirs.golden.join("frame_00000.png");
        write_png(&golden, &grey(50)).expect("golden");
        write_png(&dirs.golden.join("frame_00009.png"), &grey(50)).expect("another frame");
        let bless = Mode {
            bless: true,
            ..VERIFY
        };
        // Counters of its own, and no counters.json to hold them to.
        let counters = [frame(0, &[("draw_calls", 6)])];

        for (level, passes) in [(50, true), (51, false)] {
            write_png(&dirs.out.join("frame_00000.png"), &grey(level)).expect("capture");
            for mode in [VERIFY, bless] {
                assert_eq!(check(&scenario, &counters, &dirs, mode), Ok(passes));
            }
        }
        // Nothing captured is nothing compared.
        assert_eq!(check(&scenario, &[], &dirs, VERIFY), Ok(false));
        assert_eq!(read_png(&golden).ok(), Some(grey(50)));
        let left = entries(&dirs.golden).expect("a folder");
        assert_eq!(left, ["frame_00000.png", "frame_00009.png"]);
        let _ = fs::remove_dir_all(dirs.out.parent().expect("base"));
    }

    /// Off the reference platform the counters decide, and a capture only
    /// has to be a picture of the size the scenario asks for.
    #[test]
    fn where_images_are_not_compared_a_capture_must_still_be_drawn() {
        let dirs = dirs("drawn");
        let scenario = scenario("demo", &[], &[0]);
        let counters = [frame(0, &[("draw_calls", 6)])];
        write_json(&dirs.golden.join("counters.json"), &counters).expect("counters");
        let counters_only = Mode {
            bless: false,
            images: false,
        };
        let capture = dirs.out.join("frame_00000.png");

        // One colour all over, as a frame nothing was drawn in would be.
        write_png(&capture, &grey(50)).expect("capture");
        assert_eq!(check(&scenario, &counters, &dirs, counters_only), Ok(false));

        let mut pixels = [50, 50, 50, 255].repeat(8);
        pixels[0] = 200;
        write_png(&capture, &Image::new([4, 2], pixels).expect("4x2")).expect("capture");
        assert_eq!(check(&scenario, &counters, &dirs, counters_only), Ok(true));

        let mut wider = scenario.clone();
        wider.size = Some((8, 2));
        assert_eq!(check(&wider, &counters, &dirs, counters_only), Ok(false));
        (wider.size, wider.preset) = (None, Some("floor".into()));
        assert_eq!(check(&wider, &counters, &dirs, counters_only), Ok(true));

        fs::remove_file(&capture).expect("removable");
        assert!(check(&scenario, &counters, &dirs, counters_only).is_err());
        let _ = fs::remove_dir_all(dirs.out.parent().expect("base"));
    }
}
