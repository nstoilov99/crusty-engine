//! Visual scenarios: one headless run of the client each, listed in the
//! `.ron` files of `tests/visual/` (one file per track).

use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path};

use golden_image::Tolerance;
use serde::Deserialize;

use crate::at;
use crate::big_world::Small;

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    /// Also the name of its golden and output folders.
    pub name: String,
    /// Passed to `--scene`, so relative to `content/`.
    pub scene: String,
    /// Features `game_client` is built with; `["editor"]` runs the editor.
    #[serde(default)]
    pub features: Vec<String>,
    /// How many frames the run lasts.
    pub frames: u32,
    /// The frames that are captured and compared. A replay's `Capture`
    /// steps add theirs.
    #[serde(default)]
    pub capture: Vec<u32>,
    /// A replay file that drives the run (`--replay`), from the
    /// repository root.
    #[serde(default)]
    pub replay: Option<String>,
    /// The size to draw at. Either this or a preset, which has a size.
    #[serde(default)]
    pub size: Option<(u32, u32)>,
    /// A quality preset (`--preset`), by its name in `presets/`.
    #[serde(default)]
    pub preset: Option<String>,
    /// More arguments for the client, as they are. Not for what has a field
    /// here.
    #[serde(default)]
    pub args: Vec<String>,
    /// Images must match exactly unless this says otherwise.
    #[serde(default)]
    pub tolerance: Tolerance,
    /// The most each of these counters may be in a captured frame.
    /// `--bless` does not lift it.
    #[serde(default)]
    pub limits: BTreeMap<String, u64>,
    /// Another scenario whose golden images this one must draw. It has no
    /// golden of its own then, and its counters are only held to `limits`.
    #[serde(default)]
    pub golden_of: Option<String>,
    /// Another scenario whose golden images this one must look like, beside
    /// what it is compared with exactly. `--bless` does not lift it.
    #[serde(default)]
    pub similar_to: Option<Similar>,
    /// The game's own anti-aliasing. Without it a picture shows each pixel as it is drawn,
    /// and one frame is enough.
    #[serde(default)]
    pub anti_aliasing: bool,
    /// The scene is drawn at so many percent of the picture's size each way
    /// (`--render-scale`). Only with `anti_aliasing`.
    #[serde(default)]
    pub render_scale_percent: Option<u32>,
    /// A thing has crossed the picture before the captured frames, and nothing
    /// of it may be left. `--bless` does not lift it.
    #[serde(default)]
    pub trail: Option<Trail>,
    /// The files that the run writes, removes or adds, by their paths in the
    /// project, like `content/scenes/new.scene`; with `/` at the end, a folder of
    /// which it writes some. All of them, and no other. It works on a copy of
    /// the project then.
    #[serde(default)]
    pub writes: Vec<String>,
    /// The scene is that of `cargo xtask big-world`, in its small size.
    #[serde(default)]
    pub big_world: Option<Small>,
    /// The scene is of another project, in this folder: one that is made for a test
    /// would show in the game's content and in the editor. No replay runs there: what it
    /// writes is only looked for in the project of the game.
    #[serde(default)]
    pub project: Option<String>,
    /// The run has a game server of its own, that of the editor's Play settings, and
    /// afterwards its database gives these answers, in JSON, to these questions in SQL. Only
    /// with `verify --server`.
    #[serde(default)]
    pub server: BTreeMap<String, String>,
}

/// How much a scenario must look like another one.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Similar {
    pub scenario: String,
    /// The least [`golden_image::similarity`] of each captured frame.
    pub at_least: f64,
    /// Flat areas are alike in any case, so the edges have a limit of their own.
    #[serde(default)]
    pub edges: Option<Edges>,
}

/// The pixels that anti-aliasing changes, and those around them.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Edges {
    /// The scenario without anti-aliasing: they are where its golden differs
    /// from that of [`Similar::scenario`].
    pub without: String,
    /// More than that golden has itself, or the limit says nothing.
    pub at_least: f64,
}

/// Where a thing was, and what is there without it.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Trail {
    /// The thing crosses the picture of the same scene in the frames that this scenario
    /// captures, without anti-aliasing: all of them, from one before it to one after it.
    pub crossing: String,
    /// The same without the thing, in one frame.
    pub empty: String,
    /// What the frames must be where it was: the golden of the same frames without the thing.
    pub golden: String,
    pub tolerance: Tolerance,
}

/// The flags that [`Scenario::client_args`] sets.
const OWN_FLAGS: [&str; 10] = [
    "--headless",
    "--scene",
    "--frames",
    "--size",
    "--preset",
    "--capture-frames",
    "--capture",
    "--replay",
    "--no-anti-aliasing",
    "--render-scale",
];

/// The arguments of the client that change how an edge is drawn, and not what is there.
const ANTI_ALIASING: [&str; 1] = ["--supersample"];

impl Scenario {
    /// Whether both draw the same things at the same times from the same place: all but
    /// the scene.
    fn runs_like(&self, other: &Scenario) -> bool {
        let what = |s: &Scenario| {
            let mut args = s.args.clone();
            args.retain(|arg| !ANTI_ALIASING.contains(&arg.as_str()));
            (args, s.project.clone(), s.big_world, s.replay.clone())
        };
        what(self) == what(other)
    }

    /// Whether a packaged game can run it: it is without the editor, and of
    /// this project without the files of the harness.
    pub fn runs_packaged(&self) -> bool {
        let flags = |arg: &String| arg.split('=').next() == Some("--camera-path");
        let of_the_harness = self.args.iter().any(flags);
        self.features.is_empty()
            && self.preset.is_none()
            && self.replay.is_none()
            && self.writes.is_empty()
            && self.big_world.is_none()
            && self.project.is_none()
            && self.server.is_empty()
            && !of_the_harness
    }

    /// The client's arguments for this run, capturing into `out`.
    pub fn client_args(&self, out: &Path) -> Vec<String> {
        let frames: Vec<String> = self.capture.iter().map(u32::to_string).collect();
        let mut args: Vec<String> = ["--headless", "--scene", &self.scene, "--frames"]
            .map(String::from)
            .to_vec();
        args.push(self.frames.to_string());
        if let Some((width, height)) = self.size {
            args.push("--size".into());
            args.push(format!("{width}x{height}"));
        }
        if let Some(preset) = &self.preset {
            args.push("--preset".into());
            args.push(preset.clone());
        }
        if !frames.is_empty() {
            args.push("--capture-frames".into());
            args.push(frames.join(","));
        }
        args.push("--capture".into());
        args.push(out.to_string_lossy().into_owned());
        if let Some(replay) = &self.replay {
            args.push("--replay".into());
            args.push(replay.clone());
        }
        if !self.anti_aliasing {
            args.push("--no-anti-aliasing".into());
        }
        if let Some(percent) = self.render_scale_percent {
            args.push("--render-scale".into());
            args.push(percent.to_string());
        }
        args.extend(self.args.iter().cloned());
        args
    }
}

/// Every scenario of every `.ron` file in `dir`, in file then list order.
pub fn load_all(dir: &Path) -> Result<Vec<Scenario>, String> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map_err(at(dir))?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "ron"))
        .collect();
    files.sort();
    let mut scenarios = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).map_err(at(&file))?;
        scenarios.extend(parse(&text).map_err(at(&file))?);
    }
    validate(&scenarios)?;
    Ok(scenarios)
}

fn parse(text: &str) -> Result<Vec<Scenario>, String> {
    // `size: (960, 540)` instead of `size: Some((960, 540))`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    options.from_str(text).map_err(|e| e.to_string())
}

/// What a scenario has in common with one whose golden it is held to.
#[derive(Clone, Copy, PartialEq)]
enum Same {
    Size,
    /// And all but the scene and anti-aliasing.
    Run,
    /// And all but anti-aliasing.
    Scene,
}

fn validate(scenarios: &[Scenario]) -> Result<(), String> {
    let mut names = HashSet::new();
    for (index, scenario) in scenarios.iter().enumerate() {
        let name = &scenario.name;
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
        if name.is_empty() || !name.chars().all(plain) {
            return Err(format!(
                "scenario name {name:?} must be lowercase letters, digits and underscores"
            ));
        }
        if !names.insert(name) {
            return Err(format!("two scenarios are called {name}"));
        }
        // A replay's own steps may capture. Without one, `verify` fails the run.
        if scenario.capture.is_empty() && scenario.replay.is_none() {
            return Err(format!("scenario {name} captures no frame"));
        }
        if scenario.render_scale_percent.is_some() && !scenario.anti_aliasing {
            return Err(format!(
                "scenario {name} has a render_scale_percent, which needs anti_aliasing"
            ));
        }
        // Only what a replay does writes to the project.
        if !scenario.writes.is_empty() && scenario.replay.is_none() {
            return Err(format!(
                "scenario {name} writes, and has no replay to do so"
            ));
        }
        let places = [
            scenario.project.is_some(),
            scenario.big_world.is_some(),
            !scenario.writes.is_empty(),
        ];
        if places.iter().filter(|&&place| place).count() > 1 {
            return Err(format!("scenario {name} can run in one project only"));
        }
        if let Some(folder) = &scenario.project {
            let inside = |part| matches!(part, Component::Normal(_));
            if !Path::new(folder).components().all(inside) || scenario.replay.is_some() {
                return Err(format!(
                    "scenario {name} needs a project in the repository, and no replay in it"
                ));
            }
        }
        // It gives the files of its project to the server.
        if !scenario.server.is_empty() && scenario.writes.is_empty() {
            return Err(format!(
                "scenario {name} has a server, and writes nothing for it"
            ));
        }
        if scenario.size.is_some() == scenario.preset.is_some() {
            return Err(format!(
                "scenario {name} needs a size or a preset, and not both"
            ));
        }
        if scenario.preset.is_some() && scenario.features.iter().any(|f| f == "editor") {
            return Err(format!("scenario {name}: the editor takes no preset"));
        }
        let own = |arg: &&String| OWN_FLAGS.contains(&arg.split('=').next().unwrap_or_default());
        if let Some(arg) = scenario.args.iter().find(own) {
            return Err(format!("scenario {name}: {arg} has a field of its own"));
        }
        let connects = |arg: &String| arg.split('=').next() == Some("--connect");
        if !scenario.server.is_empty() && scenario.args.iter().any(connects) {
            return Err(format!(
                "scenario {name}: --connect names another server than its own"
            ));
        }
        let similar = scenario.similar_to.as_ref();
        let edges = similar.and_then(|similar| similar.edges.as_ref());
        let limits = similar.map(|similar| similar.at_least).into_iter();
        let mut limits = limits.chain(edges.map(|edges| edges.at_least));
        if !limits.all(|limit| (0.0..=1.0).contains(&limit)) {
            return Err(format!("scenario {name}: a similarity is from 0 to 1"));
        }
        let trail = scenario.trail.as_ref();
        // Whose goldens it needs, whether they have the same frames, and what else is the same.
        let others = [
            (scenario.golden_of.as_ref(), true, Same::Size),
            (similar.map(|s| &s.scenario), true, Same::Scene),
            (edges.map(|e| &e.without), true, Same::Scene),
            (trail.map(|t| &t.golden), true, Same::Run),
            (trail.map(|t| &t.crossing), false, Same::Scene),
            (trail.map(|t| &t.empty), false, Same::Run),
        ];
        for (other, same_frames, same) in others {
            let Some(other) = other else { continue };
            // Earlier in the list and with the same build it also runs
            // earlier, so `--bless` has written its golden by then.
            let runs_before = |s: &&Scenario| {
                s.name == *other && s.golden_of.is_none() && s.features == scenario.features
            };
            let Some(other) = scenarios[..index].iter().find(runs_before) else {
                return Err(format!(
                    "scenario {name} needs {other} before it, with the same features and a golden"
                ));
            };
            // Said here because only Linux compares the images. Which frames
            // a replay captures is not known yet.
            let missing = |frame| !other.capture.contains(frame) && other.replay.is_none();
            if (scenario.size, &scenario.preset) != (other.size, &other.preset)
                || same_frames && scenario.capture.iter().any(missing)
            {
                return Err(format!(
                    "scenario {name} needs the size or preset of {} and frames that it captures",
                    other.name
                ));
            }
            if same != Same::Size && !scenario.runs_like(other)
                || same == Same::Scene && scenario.scene != other.scene
            {
                return Err(format!(
                    "scenario {name} needs {} to differ from it in nothing but {}",
                    other.name,
                    match same {
                        Same::Scene => "anti-aliasing",
                        _ => "anti-aliasing and the scene",
                    }
                ));
            }
        }
        if let Some(trail) = trail {
            let crossing = scenarios.iter().find(|s| s.name == trail.crossing);
            let before = |crossing: &Scenario| {
                let next_to = |pair: &[u32]| pair[0].checked_add(1) == Some(pair[1]);
                crossing.replay.is_none()
                    && crossing.capture.windows(2).all(next_to)
                    && scenario.capture.iter().min() > crossing.capture.last()
            };
            if !crossing.is_some_and(before) {
                return Err(format!(
                    "scenario {name} needs {} to capture each frame of the crossing, by number, \
                     and has frames after its last",
                    trail.crossing
                ));
            }
        }
        let tolerances = [Some(scenario.tolerance), trail.map(|trail| trail.tolerance)];
        let shares = |t: &Tolerance| (0.0..1.0).contains(&t.fraction);
        if !tolerances.iter().flatten().all(shares) {
            return Err(format!(
                "scenario {name}: a tolerance fraction is a share of the pixels, from 0 up to 1"
            ));
        }
        if let Some(frame) = scenario.capture.iter().find(|&&f| f >= scenario.frames) {
            return Err(format!(
                "scenario {name} captures frame {frame} but runs only {} frames",
                scenario.frames
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = r#"[(
        name: "demo", scene: "scenes/demo.scene", frames: 30, capture: [0, 29], size: (960, 540),
    )]"#;

    #[test]
    fn a_scenario_defaults_to_the_standalone_build_and_an_exact_match() {
        let scenarios = parse(ONE).expect("parses");
        assert_eq!(scenarios.len(), 1);
        assert!(scenarios[0].features.is_empty());
        assert_eq!(scenarios[0].tolerance, Tolerance::EXACT);
    }

    #[test]
    fn features_and_tolerance_can_be_given() {
        let text = ONE.replace(
            "size:",
            r#"features: ["editor"], tolerance: (channel: 2, fraction: 0.001), size:"#,
        );
        let scenario = parse(&text).expect("parses").remove(0);
        assert_eq!(scenario.features, ["editor"]);
        assert_eq!(
            (scenario.tolerance.channel, scenario.tolerance.fraction),
            (2, 0.001)
        );
    }

    #[test]
    fn a_scenario_can_be_held_to_the_look_of_another() {
        let text = ONE.replace(
            "size:",
            r#"similar_to: (scenario: "reference", at_least: 0.95,
               edges: (without: "aliased", at_least: 0.9)), size:"#,
        );
        let scenario = parse(&text).expect("parses").remove(0);
        let mut reference = parse(ONE).expect("parses").remove(0);
        reference.name = "reference".into();
        assert_eq!(scenario.similar_to.as_ref().map(|s| s.at_least), Some(0.95));
        let mut aliased = reference.clone();
        aliased.name = "aliased".into();
        let all = [reference, aliased, scenario];
        assert_eq!(validate(&all), Ok(()));
        let refused = validate(&all[1..]).expect_err("no reference");
        assert!(refused.contains("needs reference"), "{refused}");
        let refused = validate(&[all[0].clone(), all[2].clone()]).expect_err("no aliased one");
        assert!(refused.contains("needs aliased"), "{refused}");

        // The reference is drawn in another way, and shows the same.
        let mut supersampled = all.clone();
        supersampled[0].args = vec!["--supersample".into()];
        assert_eq!(validate(&supersampled), Ok(()));
        let changes: [fn(&mut Scenario); 3] = [
            |other| other.args = vec!["--hour".into(), "21".into()],
            |other| other.scene = "scenes/main.scene".into(),
            |other| other.project = Some("tests/visual/project".into()),
        ];
        for (index, change) in [0, 1].into_iter().flat_map(|i| changes.map(|c| (i, c))) {
            let mut all = all.clone();
            change(&mut all[index]);
            let refused = validate(&all).expect_err("another picture");
            assert!(refused.contains("nothing but anti-aliasing"), "{refused}");
        }
    }

    #[test]
    fn a_trail_is_looked_for_where_other_scenarios_say() {
        let text = ONE.replace(
            "size:",
            r#"trail: (crossing: "crossing", empty: "empty", golden: "still",
               tolerance: (channel: 2, fraction: 0.0005)), size:"#,
        );
        let text = text.replace("capture: [0, 29]", "capture: [9, 29]");
        let scenario = parse(&text).expect("parses").remove(0);
        let other = |name: &str, capture: &[u32]| {
            let mut other = parse(ONE).expect("parses").remove(0);
            (other.name, other.capture) = (name.into(), capture.to_vec());
            other
        };
        let crossing = other("crossing", &[0, 1, 2]);
        let empty = other("empty", &[7]);
        let all = |still| [crossing.clone(), empty.clone(), still, scenario.clone()];
        assert_eq!(validate(&all(other("still", &[9, 29]))), Ok(()));
        let refused = validate(&all(other("still", &[9]))).expect_err("a frame less");
        assert!(refused.contains("frames that it captures"), "{refused}");

        let changed = |change: fn(&mut [Scenario; 4])| {
            let mut all = all(other("still", &[9, 29]));
            change(&mut all);
            validate(&all).expect_err("refused")
        };
        let early = changed(|all| all[0].capture = vec![8, 9]);
        assert!(early.contains("frames after its last"), "{early}");
        let gap = changed(|all| all[0].capture = vec![0, 2]);
        assert!(gap.contains("each frame of the crossing"), "{gap}");
        let elsewhere = changed(|all| all[0].scene = "scenes/main.scene".into());
        assert!(elsewhere.contains("nothing but"), "{elsewhere}");
        // The thing would not have come to the picture yet, or not have gone.
        for index in [0, 1, 2] {
            let mut all = all(other("still", &[9, 29]));
            all[index].args = vec!["--dt".into(), "0.001".into()];
            let slower = validate(&all).expect_err("another time");
            assert!(slower.contains("nothing but"), "{slower}");
        }
        // What is there without it is another scene.
        let mut without = all(other("still", &[9, 29]));
        without[1].scene = "scenes/main.scene".into();
        without[2].scene = "scenes/main.scene".into();
        assert_eq!(validate(&without), Ok(()));
        for fraction in [1.0, -0.1, f64::NAN, f64::INFINITY] {
            let mut all = all(other("still", &[9, 29]));
            all[3].trail.as_mut().expect("a trail").tolerance.fraction = fraction;
            let refused = validate(&all).expect_err("refused");
            assert!(refused.contains("share"), "{refused}");
        }
    }

    #[test]
    fn a_project_of_its_own_is_in_the_repository_and_has_no_replay() {
        let of = |folder: &str| {
            let mut scenario = parse(ONE).expect("parses").remove(0);
            scenario.project = Some(folder.into());
            scenario
        };
        assert_eq!(validate(&[of("tests/visual/project")]), Ok(()));
        let mut replayed = of("tests/visual/project");
        replayed.replay = Some("tests/visual/replays/demo.ron".into());
        for scenario in [of("../other"), of("/tmp/other"), replayed] {
            let refused = validate(&[scenario]).expect_err("refused");
            assert!(refused.contains("project in the repository"), "{refused}");
        }
    }

    #[test]
    fn a_misspelt_field_is_an_error() {
        assert!(parse(&ONE.replace("capture:", "captures:")).is_err());
    }

    #[test]
    fn the_client_is_asked_for_exactly_the_scenario() {
        let scenario = parse(ONE).expect("parses").remove(0);
        assert_eq!(
            scenario.client_args(Path::new("out/demo")).join(" "),
            "--headless --scene scenes/demo.scene --frames 30 --size 960x540 \
             --capture-frames 0,29 --capture out/demo --no-anti-aliasing"
        );
    }

    #[test]
    fn a_scenario_with_anti_aliasing_does_not_turn_it_off() {
        let text = ONE.replace("capture:", "anti_aliasing: true, capture:");
        let args = parse(&text).expect("parses")[0].client_args(Path::new("out"));
        assert!(!args.contains(&"--no-anti-aliasing".into()), "{args:?}");
    }

    #[test]
    fn a_smaller_scene_needs_anti_aliasing() {
        let text = ONE.replace("capture:", "render_scale_percent: 67, capture:");
        let alone = parse(&text).expect("parses");
        assert!(validate(&alone).is_err());
        let text = text.replace("capture:", "anti_aliasing: true, capture:");
        let scenarios = parse(&text).expect("parses");
        assert_eq!(validate(&scenarios), Ok(()));
        let args = scenarios[0].client_args(Path::new("out")).join(" ");
        assert!(args.ends_with("--capture out --render-scale 67"), "{args}");
    }

    #[test]
    fn a_preset_takes_the_place_of_the_size_and_arguments_come_last() {
        let text = ONE.replace(
            "size: (960, 540),",
            r#"preset: "floor", args: ["--dt", "0.5"], limits: {"triangles": 9},"#,
        );
        let scenarios = parse(&text).expect("parses");
        assert_eq!(validate(&scenarios), Ok(()));
        assert_eq!(scenarios[0].limits["triangles"], 9);
        assert_eq!(
            scenarios[0].client_args(Path::new("out/demo")).join(" "),
            "--headless --scene scenes/demo.scene --frames 30 --preset floor \
             --capture-frames 0,29 --capture out/demo --no-anti-aliasing --dt 0.5"
        );
    }

    #[test]
    fn a_replay_drives_the_run_and_may_do_all_the_capturing() {
        let text = ONE.replace(
            "capture: [0, 29],",
            r#"replay: Some("tests/visual/replays/demo.replay.ron"),"#,
        );
        let scenarios = parse(&text).expect("parses");
        assert_eq!(validate(&scenarios), Ok(()));
        assert_eq!(
            scenarios[0].client_args(Path::new("out/demo")).join(" "),
            "--headless --scene scenes/demo.scene --frames 30 --size 960x540 \
             --capture out/demo --replay tests/visual/replays/demo.replay.ron \
             --no-anti-aliasing"
        );
    }

    #[test]
    fn every_flag_a_scenario_sets_is_refused_as_an_argument() {
        let mut scenario = parse(ONE).expect("parses").remove(0);
        scenario.preset = Some("floor".into());
        scenario.replay = Some("demo.replay.ron".into());
        scenario.render_scale_percent = Some(67);
        let mut set = scenario.client_args(Path::new("out/demo"));
        set.retain(|arg| arg.starts_with("--"));
        set.sort();
        let mut refused = OWN_FLAGS;
        refused.sort();
        assert_eq!(set, refused);
    }

    #[test]
    fn bad_lists_are_refused() {
        let scenario = parse(ONE).expect("parses").remove(0);
        let with = |change: fn(&mut Scenario)| {
            let mut changed = scenario.clone();
            change(&mut changed);
            validate(&[scenario.clone(), changed]).expect_err("refused")
        };
        assert!(with(|_| ()).contains("two scenarios are called demo"));
        assert!(
            with(|s| (s.name, s.writes) = ("b".into(), vec!["project.ron".into()]))
                .contains("no replay")
        );
        assert!(with(|s| s.name = "Demo 2".into()).contains("lowercase"));
        assert!(with(|s| (s.name, s.capture) = ("b".into(), vec![])).contains("captures no frame"));
        assert!(
            with(|s| (s.name, s.project, s.big_world) =
                ("b".into(), Some("p".into()), Some(Small::Smooth)))
            .contains("one project only")
        );
        assert!(with(|s| (s.name, s.capture) = ("b".into(), vec![30])).contains("only 30 frames"));
        assert!(with(|s| (s.name, s.tolerance.fraction) = ("b".into(), 1.0)).contains("share"));
        assert!(with(|s| (s.name, s.size) = ("b".into(), None)).contains("a size or a preset"));
        assert!(
            with(|s| (s.name, s.preset) = ("b".into(), Some("floor".into()))).contains("not both")
        );
        assert!(
            with(|s| (s.name, s.golden_of) = ("b".into(), Some("c".into()))).contains("needs c")
        );
        for (scenario, at_least, expected) in [("c", 0.95, "needs c"), ("demo", 1.1, "0 to 1")] {
            let mut changed = parse(ONE).expect("parses").remove(0);
            changed.name = "b".into();
            changed.similar_to = Some(Similar {
                scenario: scenario.into(),
                at_least,
                edges: None,
            });
            let demo = parse(ONE).expect("parses").remove(0);
            let refused = validate(&[demo, changed]).expect_err("refused");
            assert!(refused.contains(expected), "{refused}");
        }
        for arg in ["--size", "--frames=9"] {
            let mut changed = scenario.clone();
            changed.args = vec![arg.into(), "1".into()];
            let refused = validate(&[changed]).expect_err("refused");
            assert!(refused.contains("field of its own"), "{refused}");
        }
        let mut changed = scenario.clone();
        changed.replay = Some("demo.replay.ron".into());
        changed.writes = vec!["project.ron".into()];
        changed.server = [("SELECT 1".into(), "[]".into())].into();
        assert_eq!(validate(&[changed.clone()]), Ok(()));
        changed.args = vec!["--connect".into(), "http://127.0.0.1:3100".into()];
        let refused = validate(&[changed]).expect_err("refused");
        assert!(refused.contains("another server"), "{refused}");
        // One that is compared with itself has no golden either.
        assert!(
            with(|s| (s.name, s.golden_of) = ("b".into(), Some("b".into()))).contains("needs b")
        );

        let mut other = scenario.clone();
        (other.name, other.golden_of) = ("b".into(), Some("demo".into()));
        assert_eq!(validate(&[scenario.clone(), other.clone()]), Ok(()));
        let refused = validate(&[other.clone(), scenario.clone()]).expect_err("too late");
        assert!(refused.contains("needs demo before it"), "{refused}");
        let mut editor = other.clone();
        editor.features = vec!["editor".into()];
        let refused = validate(&[scenario.clone(), editor.clone()]).expect_err("refused");
        assert!(refused.contains("same features"), "{refused}");
        (editor.size, editor.preset) = (None, Some("floor".into()));
        let refused = validate(&[editor]).expect_err("refused");
        assert!(refused.contains("no preset"), "{refused}");
        for (size, capture) in [((960, 541), vec![0]), ((960, 540), vec![1])] {
            (other.size, other.capture) = (Some(size), capture);
            let refused = validate(&[scenario.clone(), other.clone()]).expect_err("refused");
            assert!(refused.contains("size or preset of demo"), "{refused}");
        }
    }
}
