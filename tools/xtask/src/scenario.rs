//! Visual scenarios: one headless run of the client each, listed in the
//! `.ron` files of `tests/visual/` (one file per track).

use std::collections::HashSet;
use std::path::Path;

use serde::Deserialize;

use crate::at;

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
    /// The frames that are captured and compared.
    pub capture: Vec<u32>,
    pub size: (u32, u32),
    /// Images must match exactly unless this says otherwise.
    #[serde(default)]
    pub tolerance: Tolerance,
}

/// See [`golden_image::Tolerance`].
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Tolerance {
    pub channel: u8,
    pub fraction: f64,
}

impl From<Tolerance> for golden_image::Tolerance {
    fn from(tolerance: Tolerance) -> Self {
        Self {
            channel: tolerance.channel,
            fraction: tolerance.fraction,
        }
    }
}

impl Scenario {
    /// The client's arguments for this run, capturing into `out`.
    pub fn client_args(&self, out: &Path) -> Vec<String> {
        let frames: Vec<String> = self.capture.iter().map(u32::to_string).collect();
        let mut args: Vec<String> = ["--headless", "--scene", &self.scene, "--frames"]
            .map(String::from)
            .to_vec();
        args.push(self.frames.to_string());
        args.push("--size".into());
        args.push(format!("{}x{}", self.size.0, self.size.1));
        args.push("--capture-frames".into());
        args.push(frames.join(","));
        args.push("--capture".into());
        args.push(out.to_string_lossy().into_owned());
        args
    }

    pub fn frame_file(frame: u32) -> String {
        format!("frame_{frame:05}.png")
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
    ron::from_str(text).map_err(|e| e.to_string())
}

fn validate(scenarios: &[Scenario]) -> Result<(), String> {
    let mut names = HashSet::new();
    for scenario in scenarios {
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
        if scenario.capture.is_empty() {
            return Err(format!("scenario {name} captures no frame"));
        }
        if !(0.0..1.0).contains(&scenario.tolerance.fraction) {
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
        assert_eq!(
            golden_image::Tolerance::from(scenarios[0].tolerance),
            golden_image::Tolerance::EXACT
        );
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
    fn a_misspelt_field_is_an_error() {
        assert!(parse(&ONE.replace("capture:", "captures:")).is_err());
    }

    #[test]
    fn the_client_is_asked_for_exactly_the_scenario() {
        let scenario = parse(ONE).expect("parses").remove(0);
        assert_eq!(
            scenario.client_args(Path::new("out/demo")).join(" "),
            "--headless --scene scenes/demo.scene --frames 30 --size 960x540 \
             --capture-frames 0,29 --capture out/demo"
        );
        assert_eq!(Scenario::frame_file(29), "frame_00029.png");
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
        assert!(with(|s| s.name = "Demo 2".into()).contains("lowercase"));
        assert!(with(|s| (s.name, s.capture) = ("b".into(), vec![])).contains("captures no frame"));
        assert!(with(|s| (s.name, s.capture) = ("b".into(), vec![30])).contains("only 30 frames"));
        assert!(with(|s| (s.name, s.tolerance.fraction) = ("b".into(), 1.0)).contains("share"));
        assert_eq!(validate(&[scenario]), Ok(()));
    }
}
