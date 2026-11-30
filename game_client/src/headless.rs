//! `--headless`: run a fixed number of frames with no window and no
//! swapchain, on a fixed time step, and optionally write frames to disk.
//!
//! ```text
//! game --headless --scene scenes/locomotion_demo.scene --frames 120 \
//!      --capture out --capture-frames 0,60,119 [--size 1280x720] [--dt 0.0166667] [--seed 0]
//! ```
//!
//! `out/frame_00060.png` is frame 60. `out/counters.json` lists every
//! captured frame with its `RenderCounters`, under the settings and the
//! device the run used. Two runs with the same arguments on one machine
//! write the same bytes.

use crate::bench::arg_value;
use rust_engine::engine::rendering::capture::write_png;
use rust_engine::engine::rendering::frame_packet::FinishedFrame;
use rust_engine::engine::rendering::RenderCounters;
use std::path::PathBuf;

/// Flags that mean nothing with a window.
const HEADLESS_ONLY: &[&str] = &[
    "--frames",
    "--dt",
    "--seed",
    "--size",
    "--capture",
    "--capture-frames",
];

#[derive(Debug, Clone)]
pub struct HeadlessOptions {
    /// Size of the offscreen target in pixels.
    pub size: [u32; 2],
    pub frames: u64,
    /// Seconds every frame advances simulation and UI time by.
    pub dt: f32,
    pub seed: u64,
    pub capture_dir: Option<PathBuf>,
    pub capture_frames: Vec<u64>,
}

impl HeadlessOptions {
    /// `Ok(None)` without `--headless`; an error names the bad argument.
    pub fn from_args(args: &[String]) -> Result<Option<Self>, String> {
        if !args.iter().any(|a| a == "--headless") {
            // Silently ignoring `--frames 120` would open a window that
            // never closes, which is the opposite of what was asked.
            return match HEADLESS_ONLY
                .iter()
                .find(|name| arg_value(args, name).is_some())
            {
                Some(name) => Err(format!("{name} needs --headless")),
                None => Ok(None),
            };
        }
        fn parsed<T: std::str::FromStr>(
            args: &[String],
            name: &str,
            default: T,
        ) -> Result<T, String> {
            match arg_value(args, name) {
                Some(v) => v.parse().map_err(|_| format!("{name}: cannot read '{v}'")),
                None => Ok(default),
            }
        }

        let size = match arg_value(args, "--size") {
            Some(v) => v
                .split_once('x')
                .and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]))
                .filter(|[w, h]: &[u32; 2]| *w > 0 && *h > 0)
                .ok_or(format!("--size: expected WxH, got '{v}'"))?,
            None => [1280, 720],
        };
        let frames: u64 = parsed(args, "--frames", 1)?;
        let dt: f32 = parsed(args, "--dt", 1.0 / 60.0)?;
        if !(dt > 0.0 && dt.is_finite()) {
            return Err(format!("--dt: must be positive, got {dt}"));
        }
        let capture_dir = arg_value(args, "--capture").map(PathBuf::from);
        let capture_frames = match arg_value(args, "--capture-frames") {
            Some(v) => v
                .split(',')
                .map(|f| f.trim().parse::<u64>())
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| format!("--capture-frames: expected a,b,c, got '{v}'"))?,
            None => Vec::new(),
        };
        if capture_dir.is_none() && !capture_frames.is_empty() {
            return Err("--capture-frames needs --capture <dir>".into());
        }
        if let Some(late) = capture_frames.iter().find(|f| **f >= frames) {
            return Err(format!(
                "--capture-frames: frame {late} is never run (--frames {frames})"
            ));
        }
        Ok(Some(Self {
            size,
            frames,
            dt,
            seed: parsed(args, "--seed", 0)?,
            capture_dir,
            capture_frames,
        }))
    }
}

/// Writes captured frames as they finish, then `counters.json`.
pub struct CaptureSink {
    dir: Option<PathBuf>,
    wanted: Vec<u64>,
    /// The run's settings and device, as the head of `counters.json`.
    header: String,
    captured: Vec<(u64, RenderCounters)>,
}

fn frame_file(frame: u64) -> String {
    format!("frame_{frame:05}.png")
}

/// A JSON string literal. Device names are plain text, but they come from
/// a driver.
fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl CaptureSink {
    pub fn new(
        options: &HeadlessOptions,
        device: &vulkano::device::physical::PhysicalDevice,
    ) -> Self {
        let properties = device.properties();
        Self {
            dir: options.capture_dir.clone(),
            wanted: options.capture_frames.clone(),
            header: format!(
                "  \"size\": [{}, {}],\n  \"dt\": {},\n  \"seed\": {},\n  \"device\": {},\n  \"driver\": {},\n",
                options.size[0],
                options.size[1],
                options.dt,
                options.seed,
                json_string(&properties.device_name),
                json_string(properties.driver_info.as_deref().unwrap_or("")),
            ),
            captured: Vec::new(),
        }
    }

    pub fn record(&mut self, frame: FinishedFrame) -> Result<(), Box<dyn std::error::Error>> {
        let (Some(dir), Some(capture)) = (&self.dir, &frame.capture) else {
            return Ok(());
        };
        std::fs::create_dir_all(dir)?;
        write_png(&dir.join(frame_file(frame.frame_number)), capture)?;
        self.captured.push((frame.frame_number, frame.counters));
        Ok(())
    }

    /// Fails when a requested frame never arrived.
    pub fn finish(&self) -> Result<(), Box<dyn std::error::Error>> {
        let Some(dir) = &self.dir else {
            return Ok(());
        };
        if let Some(missing) = self
            .wanted
            .iter()
            .find(|f| !self.captured.iter().any(|(n, _)| n == *f))
        {
            return Err(format!("frame {missing} was not captured").into());
        }
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join("counters.json"), self.counters_json())?;
        Ok(())
    }

    /// Written by hand: a handful of numbers and two names do not need a
    /// JSON crate, and the field order stays fixed.
    fn counters_json(&self) -> String {
        let frames: Vec<String> = self
            .captured
            .iter()
            .map(|(frame, c)| {
                format!(
                    "    {{ \"frame\": {frame}, \"image\": \"{}\", \"counters\": {{ \
                     \"draw_calls\": {}, \"triangles\": {}, \"material_changes\": {}, \
                     \"visible_entities\": {}, \"gpu_memory_bytes\": {} }} }}",
                    frame_file(*frame),
                    c.draw_calls,
                    c.triangles,
                    c.material_changes,
                    c.visible_entities,
                    c.gpu_memory_bytes
                )
            })
            .collect();
        format!(
            "{{\n{}  \"frames\": [\n{}\n  ]\n}}\n",
            self.header,
            frames.join(",\n")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn without_the_flag_there_are_no_options() {
        assert!(
            HeadlessOptions::from_args(&args(&["game", "--scene", "scenes/main.scene"]))
                .expect("parses")
                .is_none()
        );
    }

    #[test]
    fn defaults_and_explicit_values() {
        let defaults = HeadlessOptions::from_args(&args(&["game", "--headless"]))
            .expect("parses")
            .expect("headless");
        assert_eq!(defaults.size, [1280, 720]);
        assert_eq!(defaults.frames, 1);
        assert_eq!(defaults.dt, 1.0 / 60.0);
        assert_eq!(defaults.seed, 0);
        assert!(defaults.capture_dir.is_none() && defaults.capture_frames.is_empty());

        let explicit = HeadlessOptions::from_args(&args(&[
            "game",
            "--headless",
            "--size=320x200",
            "--frames",
            "120",
            "--dt",
            "0.02",
            "--seed",
            "9",
            "--capture",
            "out",
            "--capture-frames",
            "0,60,119",
        ]))
        .expect("parses")
        .expect("headless");
        assert_eq!(explicit.size, [320, 200]);
        assert_eq!(explicit.frames, 120);
        assert_eq!(explicit.dt, 0.02);
        assert_eq!(explicit.seed, 9);
        assert_eq!(explicit.capture_dir, Some(PathBuf::from("out")));
        assert_eq!(explicit.capture_frames, [0, 60, 119]);
    }

    #[test]
    fn bad_arguments_are_named() {
        for (bad, names) in [
            (vec!["--size", "320"], "--size"),
            (vec!["--size", "0x10"], "--size"),
            (vec!["--frames", "ten"], "--frames"),
            (vec!["--dt", "0"], "--dt"),
            (vec!["--capture-frames", "0"], "--capture"),
            (
                vec!["--capture", "out", "--capture-frames", "1,x"],
                "--capture-frames",
            ),
            // Frame 5 does not exist in a 5-frame run.
            (
                vec!["--frames", "5", "--capture", "out", "--capture-frames", "5"],
                "--capture-frames",
            ),
        ] {
            let mut list = vec!["game", "--headless"];
            list.extend(bad);
            let error = HeadlessOptions::from_args(&args(&list)).expect_err("rejected");
            assert!(error.contains(names), "{error}");
        }
    }

    #[test]
    fn headless_only_flags_need_the_flag() {
        let error =
            HeadlessOptions::from_args(&args(&["game", "--frames", "3"])).expect_err("rejected");
        assert!(error.contains("--frames") && error.contains("--headless"));
    }

    #[test]
    fn counters_file_lists_frames_in_capture_order() {
        let sink = CaptureSink {
            dir: None,
            wanted: Vec::new(),
            header: "  \"seed\": 0,\n".into(),
            captured: vec![
                (
                    0,
                    RenderCounters {
                        draw_calls: 6,
                        triangles: 100,
                        material_changes: 3,
                        visible_entities: 16,
                        gpu_memory_bytes: 5_000_000_000,
                    },
                ),
                (7, RenderCounters::default()),
            ],
        };
        let expected = concat!(
            "{\n",
            "  \"seed\": 0,\n",
            "  \"frames\": [\n",
            "    { \"frame\": 0, \"image\": \"frame_00000.png\", \"counters\": { \"draw_calls\": 6, ",
            "\"triangles\": 100, \"material_changes\": 3, \"visible_entities\": 16, ",
            "\"gpu_memory_bytes\": 5000000000 } },\n",
            "    { \"frame\": 7, \"image\": \"frame_00007.png\", \"counters\": { \"draw_calls\": 0, ",
            "\"triangles\": 0, \"material_changes\": 0, \"visible_entities\": 0, ",
            "\"gpu_memory_bytes\": 0 } }\n",
            "  ]\n",
            "}\n",
        );
        assert_eq!(sink.counters_json(), expected);
    }

    #[test]
    fn json_strings_are_escaped() {
        assert_eq!(json_string("llvmpipe (LLVM 20)"), "\"llvmpipe (LLVM 20)\"");
        assert_eq!(json_string("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
    }
}
