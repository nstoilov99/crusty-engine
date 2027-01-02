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
//!
//! `--debug-view normal` shows one target of the renderer instead of the
//! picture (`DebugView::ALL` has the names).
//!
//! `--timings out.json` writes what every frame cost: main thread, render
//! thread, and the GPU time of each pass. `--preset floor` takes the size
//! and the renderer's settings from `presets/floor.ron`, and `--camera-path`
//! flies the camera (`crate::camera_path`). These three are for
//! `cargo xtask bench` and work in the standalone build only.

use crate::bench::arg_value;
use crate::replay::Replay;
use glam::{IVec2, Vec2};
use rust_engine::engine::core::SwapchainPresentModePreference;
use rust_engine::engine::rendering::capture::write_png;
use rust_engine::engine::rendering::common::{GpuAllocator, GpuContext};
use rust_engine::engine::rendering::frame_packet::FrameOutput;
use rust_engine::engine::rendering::gpu_timer::FrameTimings;
use rust_engine::engine::rendering::quality::QualityPreset;
use rust_engine::engine::rendering::render_thread::{OffscreenConfig, RenderOutput, RenderThread};
use rust_engine::engine::rendering::rendering_3d::{DebugView, RENDER_SCALE_PERCENT};
use rust_engine::engine::rendering::RenderCounters;
use rust_engine::engine::world::{detail::Missing, flight, Fault, Part};
use rust_engine::Renderer;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use winit::dpi::PhysicalSize;
use winit::window::Window;

/// Flags that mean nothing with a window.
const HEADLESS_ONLY: &[&str] = &[
    "--frames",
    "--dt",
    "--seed",
    "--size",
    "--capture",
    "--capture-frames",
    "--replay",
    "--dump-ui",
    "--debug-view",
    "--timings",
    "--preset",
    "--camera-path",
    "--flight",
    "--unchecked",
    "--late",
    "--slow",
    "--whole-ground",
    "--no-props",
    "--level",
    "--bench-world",
    "--bench-lights",
    "--every-light",
    "--supersample",
    NO_ANTI_ALIASING,
    RENDER_SCALE,
    NO_INDIRECT_LIGHT,
    "--hour",
    "--day-minutes",
    "--offset",
    SAMPLE_TABLES,
    AUTOSAVE,
];
/// Every so many seconds.
const AUTOSAVE: &str = "--autosave";
/// Whatever the preset says. Not for the game alone: the editor's view has it too.
const NO_ANTI_ALIASING: &str = "--no-anti-aliasing";
/// In percent, whatever the preset says. Of the editor's view too.
const RENDER_SCALE: &str = "--render-scale";
/// Whatever the preset says.
const NO_INDIRECT_LIGHT: &str = "--no-indirect-light";
const SAMPLE_TABLES: &str = "--sample-tables";

/// Flags the editor build refuses: its frame is the editor's, not the game's.
const STANDALONE_ONLY: &[&str] = &[
    "--timings",
    "--preset",
    "--camera-path",
    "--flight",
    "--unchecked",
    "--late",
    "--slow",
    "--whole-ground",
    "--no-props",
    "--level",
    "--bench-world",
    "--bench-lights",
    "--every-light",
    "--supersample",
    NO_INDIRECT_LIGHT,
    "--hour",
    "--day-minutes",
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
    /// `--replay`: the script that drives the run (`crate::replay`).
    pub replay: Option<PathBuf>,
    /// `--dump-ui`: where to write the last frame's UI tree as JSON.
    pub dump_ui: Option<PathBuf>,
    /// `--debug-view`: what the frames show.
    pub debug_view: DebugView,
    /// Names for captured frames, from the replay's `Capture` steps:
    /// frame 40 named `undone` is written as `frame_00040_undone.png`.
    pub capture_names: BTreeMap<u64, String>,
    /// `--timings`: where to write what each frame cost.
    pub timings: Option<PathBuf>,
    /// `--preset`: the size and the renderer's settings, by the preset's name.
    pub preset: Option<(String, QualityPreset)>,
    /// `--camera-path`: the keys the camera follows (`crate::camera_path`).
    #[cfg_attr(feature = "editor", expect(dead_code))]
    pub camera_path: Option<PathBuf>,
    /// `--flight`: the second of the fixed path over the big world that the run begins at
    /// (`rust_engine::engine::world::flight`). Every frame is checked then.
    pub flight: Option<f32>,
    /// `--unchecked`: no frame of it is, for a check takes longer than the frame.
    pub unchecked: bool,
    /// `--late`: what of that world is not there in time.
    #[cfg_attr(feature = "editor", expect(dead_code))]
    pub late: Option<Fault>,
    /// `--slow`: how many frames later it has what it loads.
    #[cfg_attr(feature = "editor", expect(dead_code))]
    pub slow: u32,
    /// `--whole-ground`: `WorldStreamer::whole_ground`.
    #[cfg_attr(feature = "editor", expect(dead_code))]
    pub whole_ground: bool,
    /// `--no-props`: `WorldStreamer::no_props`.
    #[cfg_attr(feature = "editor", expect(dead_code))]
    pub no_props: bool,
    /// `--level`: `DrawList::forced_level`.
    #[cfg_attr(feature = "editor", expect(dead_code))]
    pub level: Option<usize>,
    /// `--bench-world`: how many instances to spawn (`crate::bench_world`).
    #[cfg_attr(feature = "editor", expect(dead_code))]
    pub bench_world: usize,
    /// `--bench-lights`: how many lights to spawn over them.
    #[cfg_attr(feature = "editor", expect(dead_code))]
    pub bench_lights: usize,
    /// `--every-light`: `FramePacket::every_light`.
    #[cfg_attr(feature = "editor", expect(dead_code))]
    pub every_light: bool,
    /// `--supersample`: `OffscreenConfig::supersample`.
    pub supersample: bool,
    /// `--no-anti-aliasing`: `OffscreenConfig::no_anti_aliasing`.
    pub no_anti_aliasing: bool,
    /// `--render-scale`: `OffscreenConfig::render_scale_percent`.
    pub render_scale_percent: Option<u32>,
    /// `--no-indirect-light`: `PostProcessingSettings::indirect_light` is off.
    #[cfg_attr(feature = "editor", expect(dead_code))]
    pub no_indirect_light: bool,
    /// `--hour`: what the scene's `Sky` starts with.
    #[cfg_attr(feature = "editor", expect(dead_code))]
    pub hour: Option<f32>,
    /// `--day-minutes`: how long its day is, if the hour is given too.
    #[cfg_attr(feature = "editor", expect(dead_code))]
    pub day_minutes: Option<f32>,
    /// `--offset`: how far to move the scene, in metres along X and Y.
    pub offset: Vec2,
    /// `--sample-tables`: write the samples of the table editor.
    #[cfg_attr(not(feature = "editor"), expect(dead_code))]
    pub sample_tables: bool,
    /// `--autosave`: seconds between two copies of unsaved work, which a run without a window
    /// does not make by itself.
    #[cfg_attr(not(feature = "editor"), expect(dead_code))]
    pub autosave: Option<f32>,
}

fn is_given(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name) || arg_value(args, name).is_some()
}

/// `--validate`: turn on the Vulkan validation layer. Not headless-only, it
/// works with a window too, so both apps read the flag through here.
pub fn validate_requested(args: &[String]) -> bool {
    args.iter().any(|a| a == "--validate")
}

/// The size `--size` gives, or the preset, or neither.
fn frame_size(size: Option<String>, preset: Option<&QualityPreset>) -> Result<[u32; 2], String> {
    match (size, preset) {
        (Some(_), Some(_)) => Err("--size: the preset sets the size".into()),
        (Some(v), None) => v
            .split_once('x')
            .and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]))
            .filter(|[w, h]: &[u32; 2]| *w > 0 && *h > 0)
            .ok_or(format!("--size: expected WxH, got '{v}'")),
        (None, Some(preset)) => Ok(preset.size),
        (None, None) => Ok([1280, 720]),
    }
}

/// An error if `--scene` names a prefab, or, if it `must_exist`, no scene in the
/// content folder. Without the flag the editor opens the project's start-up
/// scene, and the game the one it was packaged for.
pub fn check_scene(args: &[String], must_exist: bool) -> Result<(), String> {
    match arg_value(args, "--scene") {
        Some(scene) if rust_engine::engine::scene::is_prefab(&scene) => {
            Err(format!("--scene: '{scene}' is a prefab, and no scene"))
        }
        _ if !must_exist => Ok(()),
        None if is_given(args, "--scene") => Err("--scene needs the path of a scene".into()),
        Some(scene) if !rust_engine::assets::asset_source::exists(&scene) => Err(format!(
            "--scene: '{scene}' is not in the content directory"
        )),
        _ => Ok(()),
    }
}

impl HeadlessOptions {
    /// `Ok(None)` without `--headless`; an error names the bad argument.
    pub fn from_args(args: &[String]) -> Result<Option<Self>, String> {
        if !args.iter().any(|a| a == "--headless") {
            // Silently ignoring `--frames 120` would open a window that
            // never closes, which is the opposite of what was asked.
            return match HEADLESS_ONLY.iter().find(|name| is_given(args, name)) {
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

        if cfg!(feature = "editor") {
            if let Some(name) = STANDALONE_ONLY.iter().find(|name| is_given(args, name)) {
                return Err(format!("{name} needs the standalone build"));
            }
        }
        let sample_tables = is_given(args, SAMPLE_TABLES);
        if sample_tables && !cfg!(feature = "editor") {
            return Err(format!("{SAMPLE_TABLES} needs the editor"));
        }
        let autosave = match arg_value(args, AUTOSAVE) {
            _ if !is_given(args, AUTOSAVE) => None,
            _ if !cfg!(feature = "editor") => return Err(format!("{AUTOSAVE} needs the editor")),
            Some(v) => Some(
                v.parse()
                    .ok()
                    .filter(|seconds| (0.0..f32::MAX).contains(seconds))
                    .ok_or(format!("{AUTOSAVE}: expected seconds, got '{v}'"))?,
            ),
            None => return Err(format!("{AUTOSAVE}: expected seconds")),
        };
        let preset = match arg_value(args, "--preset") {
            Some(name) => {
                let preset = QualityPreset::load(&name).map_err(|e| format!("--preset: {e}"))?;
                Some((name, preset))
            }
            None => None,
        };
        let size = frame_size(arg_value(args, "--size"), preset.as_ref().map(|(_, p)| p))?;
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
        let timings = arg_value(args, "--timings").map(PathBuf::from);
        if timings.is_some() && arg_value(args, "--dump-ui").is_some() {
            return Err("--timings: a timed run records no UI for --dump-ui".into());
        }
        let offset = match arg_value(args, "--offset") {
            Some(v) => v
                .split_once(',')
                .and_then(|(x, y)| Some(Vec2::new(x.parse().ok()?, y.parse().ok()?)))
                .filter(|v| v.is_finite())
                .ok_or(format!("--offset: expected x,y in metres, got '{v}'"))?,
            None => Vec2::ZERO,
        };
        let hour = match arg_value(args, "--hour") {
            Some(v) => Some(
                v.parse()
                    .ok()
                    .filter(|hour| (0.0..=24.0).contains(hour))
                    .ok_or(format!("--hour: expected 0 to 24, got '{v}'"))?,
            ),
            None if is_given(args, "--hour") => return Err("--hour: expected 0 to 24".into()),
            None => None,
        };
        let day_minutes = arg_value(args, "--day-minutes")
            .and_then(|v| v.parse().ok())
            .filter(|minutes: &f32| *minutes > 0.0 && minutes.is_finite());
        if is_given(args, "--day-minutes") && (day_minutes.is_none() || hour.is_none()) {
            return Err("--day-minutes: expected more than 0, and an --hour to start at".into());
        }
        let debug_view = match arg_value(args, "--debug-view") {
            Some(name) => name.parse().map_err(|e| format!("--debug-view: {e}"))?,
            None => DebugView::None,
        };
        let camera_path = arg_value(args, "--camera-path").map(PathBuf::from);
        let flight = match arg_value(args, "--flight") {
            Some(v) => {
                let seconds = v.parse().ok();
                let seconds = seconds.filter(|at| (0.0..=flight::SECONDS).contains(at));
                Some(seconds.ok_or(format!("--flight: no second of the path is '{v}'"))?)
            }
            None if is_given(args, "--flight") => return Err("--flight needs a second".into()),
            None => None,
        };
        if flight.is_some() && camera_path.is_some() {
            return Err("--flight is a camera path of its own".into());
        }
        if is_given(args, "--unchecked") && flight.is_none() {
            return Err("--unchecked needs a --flight".into());
        }
        let late = match arg_value(args, "--late") {
            Some(v) => Some(fault(&v).ok_or(format!(
                "--late: expected ground, textures, collision or props, a cell and for how many \
                 frames, like ground:3,-4:12 or ground:3,-4:never, got '{v}'"
            ))?),
            None => None,
        };
        let supersample = is_given(args, "--supersample");
        if supersample && timings.is_some() {
            return Err("--timings: a supersampled frame is drawn many times".into());
        }
        if supersample && debug_view != DebugView::None {
            return Err("--supersample: only of the picture, and of no --debug-view".into());
        }
        let render_scale_percent = match is_given(args, RENDER_SCALE) {
            true => Some(parsed(args, RENDER_SCALE, 0)?),
            false => None,
        };
        if render_scale_percent.is_some_and(|percent| !RENDER_SCALE_PERCENT.contains(&percent)) {
            return Err(format!("{RENDER_SCALE}: expected 50 to 100, in percent"));
        }
        let bench_world = parsed(args, "--bench-world", 0)?;
        let bench_lights = parsed(args, "--bench-lights", 0)?;
        if bench_lights > 0 && bench_world == 0 {
            return Err("--bench-lights needs --bench-world <n>".into());
        }
        Ok(Some(Self {
            size,
            frames,
            dt,
            seed: parsed(args, "--seed", 0)?,
            capture_dir,
            capture_frames,
            replay: arg_value(args, "--replay").map(PathBuf::from),
            dump_ui: arg_value(args, "--dump-ui").map(PathBuf::from),
            debug_view,
            capture_names: BTreeMap::new(),
            timings,
            preset,
            camera_path,
            flight,
            unchecked: is_given(args, "--unchecked"),
            late,
            slow: parsed(args, "--slow", 0)?,
            whole_ground: is_given(args, "--whole-ground"),
            no_props: is_given(args, "--no-props"),
            level: match is_given(args, "--level") {
                true => Some(parsed(args, "--level", 0)?),
                false => None,
            },
            bench_world,
            bench_lights,
            every_light: is_given(args, "--every-light"),
            supersample,
            no_anti_aliasing: is_given(args, NO_ANTI_ALIASING),
            render_scale_percent,
            no_indirect_light: is_given(args, NO_INDIRECT_LIGHT),
            hour,
            day_minutes,
            offset,
            sample_tables,
            autosave,
        }))
    }
}

fn fault(text: &str) -> Option<Fault> {
    let mut words = text.split(':');
    let part = match words.next()? {
        "ground" => Part::Ground,
        "textures" => Part::Textures,
        "collision" => Part::Collision,
        "props" => Part::Props,
        _ => return None,
    };
    let (x, y) = words.next()?.split_once(',')?;
    let cell = IVec2::new(x.parse().ok()?, y.parse().ok()?);
    let frames = match words.next()? {
        "never" => None,
        frames => Some(frames.parse().ok()?),
    };
    let fault = Fault { part, cell, frames };
    words.next().is_none().then_some(fault)
}

impl HeadlessOptions {
    /// Read `--replay` and add what it asks of the run: its `Capture`
    /// frames join the frames to capture, since those are fixed before the
    /// first frame is drawn.
    pub fn load_replay(&mut self) -> Result<Option<Replay>, String> {
        let Some(path) = &self.replay else {
            return Ok(None);
        };
        let replay = Replay::load(path, self.dt)?;
        if replay.frames_needed() > self.frames {
            return Err(format!(
                "--replay: the steps need {} frames (--frames {})",
                replay.frames_needed(),
                self.frames
            ));
        }
        if !replay.captures().is_empty() && self.capture_dir.is_none() {
            return Err("--replay: a Capture step needs --capture <dir>".into());
        }
        for (frame, name) in replay.captures() {
            if !self.capture_frames.contains(frame) {
                self.capture_frames.push(*frame);
            }
            self.capture_names.insert(*frame, name.clone());
        }
        Ok(Some(replay))
    }

    /// Where the UI tree goes when the run's script stops it: where
    /// `--dump-ui` asked for it, or else beside the captures.
    pub fn failure_dump(&self) -> Option<PathBuf> {
        let beside_captures = || Some(self.capture_dir.as_ref()?.join("ui.json"));
        self.dump_ui.clone().or_else(beside_captures)
    }

    fn offscreen(&self) -> OffscreenConfig {
        OffscreenConfig {
            size: self.size,
            capture_frames: self.capture_frames.clone(),
            supersample: self.supersample,
            no_anti_aliasing: self.no_anti_aliasing,
            render_scale_percent: self.render_scale_percent,
            timings: self.timings.is_some(),
        }
    }
}

/// Write `text` to `path`, making the folder it is in.
pub fn write_text(path: &std::path::Path, text: &str) -> Result<(), String> {
    let at = |e: std::io::Error| format!("{}: {e}", path.display());
    if let Some(folder) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder).map_err(at)?;
    }
    std::fs::write(path, text).map_err(at)
}

/// How the client was started: with a window, or headless. Becomes an
/// [`Output`] once the renderer exists.
pub enum Start<'a> {
    Window(Arc<Window>),
    Headless(&'a HeadlessOptions),
}

impl<'a> Start<'a> {
    pub fn headless(&self) -> Option<&'a HeadlessOptions> {
        match self {
            Start::Window(_) => None,
            Start::Headless(options) => Some(options),
        }
    }

    /// Size of the first frame in pixels.
    pub fn size(&self) -> [u32; 2] {
        match self {
            Start::Window(window) => {
                let size = window.inner_size();
                [size.width.max(1), size.height.max(1)]
            }
            Start::Headless(options) => options.size,
        }
    }

    /// The renderer for this output: with a swapchain on the window, or
    /// without one.
    pub fn renderer(
        &self,
        present: SwapchainPresentModePreference,
        validate: bool,
    ) -> Result<Renderer, Box<dyn std::error::Error>> {
        match self {
            Start::Window(window) => {
                Renderer::new_with_present_mode(window.clone(), present, validate)
            }
            Start::Headless(options) => Renderer::new_headless(options.size, validate),
        }
    }

    /// Where the render thread sends frames.
    pub fn render_output(&self, renderer: &Renderer) -> Result<RenderOutput, String> {
        match self {
            Start::Window(_) => renderer
                .swapchain_state
                .as_ref()
                .map(|state| RenderOutput::Swapchain(state.into()))
                .ok_or_else(|| "the windowed renderer has no swapchain".to_string()),
            Start::Headless(options) => Ok(RenderOutput::Offscreen(options.offscreen())),
        }
    }

    /// The run's output, once the device it renders on is known.
    pub fn into_output(self, renderer: &Renderer) -> Output {
        match self {
            Start::Window(window) => Output::Window(window),
            Start::Headless(options) => Output::Headless {
                size: options.size,
                capture: Box::new(CaptureSink::new(
                    options,
                    renderer.gpu.device.physical_device(),
                )),
                counters: RenderCounters::default(),
                timings: TimingSink::new(options, &renderer.gpu).map(Box::new),
                checks_all: options.flight.is_some() && !options.unchecked,
            },
        }
    }
}

/// Where the client's frames go.
pub enum Output {
    Window(Arc<Window>),
    /// No window: frames go to an offscreen target of `size`, in step with
    /// the render thread, and `capture` writes the requested ones to disk.
    Headless {
        size: [u32; 2],
        capture: Box<CaptureSink>,
        /// The counters of the frame that finished last, for a replay's
        /// `AssertCounter`.
        counters: RenderCounters,
        /// `--timings`.
        timings: Option<Box<TimingSink>>,
        /// `--flight`: every frame's culling is checked, not only those that are captured.
        checks_all: bool,
    },
}

impl Output {
    pub fn window(&self) -> Option<&Arc<Window>> {
        match self {
            Output::Window(window) => Some(window),
            Output::Headless { .. } => None,
        }
    }

    pub fn is_headless(&self) -> bool {
        matches!(self, Output::Headless { .. })
    }

    /// Size of a frame in pixels: the window's, or the target's.
    pub fn size(&self) -> PhysicalSize<u32> {
        match self {
            Output::Window(window) => window.inner_size(),
            Output::Headless { size, .. } => PhysicalSize::new(size[0], size[1]),
        }
    }

    /// The main thread starts a frame: from here its time counts.
    #[cfg(not(feature = "editor"))]
    pub fn begin_frame(&mut self) {
        if let Output::Headless {
            timings: Some(sink),
            ..
        } = self
        {
            sink.started = Instant::now();
        }
    }

    /// Whether the culling of `frame_number` is checked, as it is of one that is captured.
    pub fn checks(&self, frame_number: u64) -> bool {
        match self {
            Output::Window(_) => false,
            Output::Headless {
                capture,
                checks_all,
                ..
            } => *checks_all || capture.wanted.contains(&frame_number),
        }
    }

    /// Headless: block until the render thread has finished `frame_number`
    /// and write it if it was requested, so the next frame starts only once
    /// this one is on disk. With a window the render thread runs ahead. `seen` is for a
    /// flight.
    pub fn record_finished(
        &mut self,
        render_thread: &RenderThread,
        frame_number: u64,
        seen: Option<Seen>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        match self {
            Output::Window(_) => Ok(()),
            Output::Headless {
                capture,
                counters,
                timings,
                ..
            } => {
                let main_thread = timings.as_ref().map(|sink| sink.started.elapsed());
                let mut frame = render_thread.wait_frame_finished(frame_number)?;
                if let (Some(sink), Some(cpu)) = (timings, main_thread) {
                    let render = frame.timings.take();
                    sink.frames.push(TimedFrame {
                        cpu_ms: cpu.as_secs_f64() * 1e3,
                        render: render.ok_or("the render thread timed nothing")?,
                        counters: frame.counters.clone(),
                        drawn: std::mem::take(&mut frame.drawn_triangles),
                        seen,
                    });
                }
                *counters = frame.counters.clone();
                capture.record(frame_number, frame)
            }
        }
    }

    /// Headless: a counter of the frame that finished last, by its name in
    /// `counters.json`.
    pub fn counter(&self, name: &str) -> Option<u64> {
        match self {
            Output::Window(_) => None,
            Output::Headless { counters, .. } => counters.get(name),
        }
    }

    /// Headless: write `counters.json`. Fails when a requested frame never
    /// arrived.
    pub fn finish(&self) -> Result<(), Box<dyn std::error::Error>> {
        match self {
            Output::Window(_) => Ok(()),
            Output::Headless {
                capture, timings, ..
            } => {
                if let Some(sink) = timings {
                    sink.write()?;
                }
                capture.finish()
            }
        }
    }
}

/// Collects what each frame cost, and writes `--timings` at the end.
pub struct TimingSink {
    path: PathBuf,
    preset: Option<String>,
    run: Run,
    gpu_memory: Arc<GpuAllocator>,
    /// When the main thread began the frame it is working on.
    started: Instant,
    frames: Vec<TimedFrame>,
}

/// One frame in the `--timings` file.
#[derive(Serialize)]
struct TimedFrame {
    /// The main thread's work, up to handing the frame over.
    cpu_ms: f64,
    #[serde(flatten)]
    render: FrameTimings,
    /// What it drew: a frame compares only with one that drew the same.
    counters: RenderCounters,
    /// If it was checked: the triangles that the GPU drew for each view, the camera first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    drawn: Vec<u64>,
    #[serde(flatten)]
    seen: Option<Seen>,
}

/// What a frame of a flight over a large world was drawn from.
#[derive(Debug, Serialize, PartialEq)]
pub struct Seen {
    /// Where the camera was.
    pub camera: [f32; 3],
    /// What was not there around it.
    pub missing: Vec<Missing>,
    /// The sectors that were not drawn once.
    pub uncovered: Vec<[i32; 2]>,
    /// How many sectors were near and still had the coarse ground of those far away, or lacked
    /// their props.
    pub waiting: usize,
}

/// The `--timings` file, read by `cargo xtask bench`.
#[derive(Serialize)]
struct TimingsFile<'a> {
    #[serde(flatten)]
    run: &'a Run,
    preset: Option<&'a str>,
    /// The most memory that the process had at once.
    process_memory_bytes: u64,
    /// The most that the engine's buffers and images had at once.
    most_gpu_memory_bytes: u64,
    frames: &'a [TimedFrame],
}

impl TimingSink {
    fn new(options: &HeadlessOptions, gpu: &GpuContext) -> Option<Self> {
        Some(Self {
            path: options.timings.clone()?,
            preset: options.preset.as_ref().map(|(name, _)| name.clone()),
            run: Run::new(options, gpu.device.physical_device()),
            gpu_memory: gpu.memory_allocator.clone(),
            started: Instant::now(),
            frames: Vec::new(),
        })
    }

    fn write(&self) -> Result<(), Box<dyn std::error::Error>> {
        let file = TimingsFile {
            run: &self.run,
            preset: self.preset.as_deref(),
            process_memory_bytes: most_memory()?,
            most_gpu_memory_bytes: self.gpu_memory.most_bytes(),
            frames: &self.frames,
        };
        Ok(write_text(&self.path, &serde_json::to_string(&file)?)?)
    }
}

/// The most memory that this process had at once, in bytes, as the system reports it.
#[cfg(target_os = "linux")]
fn most_memory() -> Result<u64, String> {
    const FILE: &str = "/proc/self/status";
    let status = std::fs::read_to_string(FILE).map_err(|e| format!("{FILE}: {e}"))?;
    let line = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
    let kilobytes = line.and_then(|line| line.trim().strip_suffix(" kB")?.parse::<u64>().ok());
    Ok(kilobytes.ok_or(format!("{FILE} has no VmHWM"))? * 1024)
}

#[cfg(windows)]
fn most_memory() -> Result<u64, String> {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: it is plain numbers, for which zero is a value.
    let mut memory: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is that of this process, and `size` that of what is written to.
    let is_read = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut memory, size) };
    match is_read {
        0 => Err(format!("memory: {}", std::io::Error::last_os_error())),
        _ => Ok(memory.PeakWorkingSetSize as u64),
    }
}

/// Writes captured frames as they finish, then `counters.json`.
pub struct CaptureSink {
    dir: Option<PathBuf>,
    wanted: Vec<u64>,
    names: BTreeMap<u64, String>,
    run: Run,
    captured: Vec<Captured>,
}

/// The settings and device a run used: the head of `counters.json` and of
/// the `--timings` file.
#[derive(Serialize)]
struct Run {
    size: [u32; 2],
    dt: f32,
    seed: u64,
    device: String,
    driver: String,
}

impl Run {
    fn new(options: &HeadlessOptions, device: &vulkano::device::physical::PhysicalDevice) -> Self {
        let properties = device.properties();
        Self {
            size: options.size,
            dt: options.dt,
            seed: options.seed,
            device: properties.device_name.clone(),
            driver: properties.driver_info.clone().unwrap_or_default(),
        }
    }
}

/// One captured frame in `counters.json`.
#[derive(Serialize)]
struct Captured {
    frame: u64,
    image: String,
    counters: RenderCounters,
}

/// `counters.json`. serde keeps the field order, so two runs write the
/// same bytes, and a new counter appears without a change here.
#[derive(Serialize)]
struct CountersFile<'a> {
    #[serde(flatten)]
    run: &'a Run,
    frames: &'a [Captured],
}

/// `frame_00060.png`, or `frame_00060_selected.png` for a named capture.
/// Both start with `frame_`, which is how `verify` knows a golden frame.
fn frame_file(frame: u64, name: Option<&str>) -> String {
    match name {
        Some(name) => format!("frame_{frame:05}_{name}.png"),
        None => format!("frame_{frame:05}.png"),
    }
}

impl CaptureSink {
    pub fn new(
        options: &HeadlessOptions,
        device: &vulkano::device::physical::PhysicalDevice,
    ) -> Self {
        Self {
            dir: options.capture_dir.clone(),
            wanted: options.capture_frames.clone(),
            names: options.capture_names.clone(),
            run: Run::new(options, device),
            captured: Vec::new(),
        }
    }

    pub fn record(
        &mut self,
        frame_number: u64,
        frame: FrameOutput,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (Some(dir), Some(capture)) = (&self.dir, &frame.capture) else {
            return Ok(());
        };
        std::fs::create_dir_all(dir)?;
        let image = frame_file(
            frame_number,
            self.names.get(&frame_number).map(String::as_str),
        );
        write_png(&dir.join(&image), capture)?;
        self.captured.push(Captured {
            frame: frame_number,
            image,
            counters: frame.counters,
        });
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
            .find(|f| !self.captured.iter().any(|c| c.frame == **f))
        {
            return Err(format!("frame {missing} was not captured").into());
        }
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join("counters.json"), self.counters_json()?)?;
        Ok(())
    }

    fn counters_json(&self) -> Result<String, serde_json::Error> {
        let mut json = serde_json::to_string_pretty(&CountersFile {
            run: &self.run,
            frames: &self.captured,
        })?;
        json.push('\n');
        Ok(json)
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
    fn a_scene_has_to_be_named() {
        assert_eq!(check_scene(&args(&["game"]), true), Ok(()));
        assert!(check_scene(&args(&["game", "--scene"]), true).is_err());
        for must_exist in [true, false] {
            let args = args(&["game", "--scene", "prefabs/lamp.prefab"]);
            let prefab = check_scene(&args, must_exist);
            assert!(prefab.expect_err("no scene").contains("a prefab"));
        }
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
        assert!(defaults.replay.is_none() && defaults.dump_ui.is_none());
        assert_eq!(defaults.debug_view, DebugView::None);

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
            "--debug-view",
            "velocity",
        ]))
        .expect("parses")
        .expect("headless");
        assert_eq!(explicit.size, [320, 200]);
        assert_eq!(explicit.frames, 120);
        assert_eq!(explicit.dt, 0.02);
        assert_eq!(explicit.seed, 9);
        assert_eq!(explicit.capture_dir, Some(PathBuf::from("out")));
        assert_eq!(explicit.capture_frames, [0, 60, 119]);
        assert_eq!(explicit.debug_view, DebugView::Velocity);
    }

    #[test]
    fn validate_is_read_with_or_without_headless() {
        assert!(validate_requested(&args(&["game", "--validate"])));
        assert!(validate_requested(&args(&[
            "game",
            "--headless",
            "--validate"
        ])));
        assert!(!validate_requested(&args(&["game", "--headless"])));
    }

    #[test]
    fn a_stopped_script_leaves_its_tree_where_it_was_asked_for() {
        let options = |list: &[&str]| {
            let mut all = vec!["game", "--headless"];
            all.extend(list);
            HeadlessOptions::from_args(&args(&all))
                .expect("parses")
                .expect("headless")
        };
        assert_eq!(options(&[]).failure_dump(), None);
        assert_eq!(
            options(&["--capture", "out"]).failure_dump(),
            Some(PathBuf::from("out").join("ui.json"))
        );
        assert_eq!(
            options(&["--capture", "out", "--dump-ui", "tree.json"]).failure_dump(),
            Some(PathBuf::from("tree.json"))
        );
    }

    #[test]
    fn a_ui_dump_makes_the_folder_it_goes_in() {
        let folder = std::env::temp_dir().join(format!("crusty_ui_dump_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let file = folder.join("deep").join("ui.json");
        write_text(&file, "{}\n").expect("written");
        assert_eq!(std::fs::read_to_string(&file).ok().as_deref(), Some("{}\n"));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn bad_arguments_are_named() {
        for (bad, names) in [
            (vec!["--size", "320"], "--size"),
            (vec!["--size", "0x10"], "--size"),
            (vec!["--frames", "ten"], "--frames"),
            (vec!["--dt", "0"], "--dt"),
            (vec!["--debug-view", "lighting"], "velocity, occlusion"),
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

    #[cfg(not(feature = "editor"))]
    #[test]
    fn a_bench_run_names_its_files_and_its_preset_sets_the_size() {
        let options = HeadlessOptions::from_args(&args(&[
            "game",
            "--headless",
            "--timings",
            "out.json",
            "--camera-path",
            "fly.ron",
        ]))
        .expect("parses")
        .expect("headless");
        assert_eq!(options.timings, Some(PathBuf::from("out.json")));
        assert_eq!(options.camera_path, Some(PathBuf::from("fly.ron")));
        assert!(options.offscreen().timings);

        let preset = QualityPreset {
            size: [1920, 1080],
            post_processing: Default::default(),
            shadows: Default::default(),
        };
        assert_eq!(frame_size(None, Some(&preset)), Ok([1920, 1080]));
        let both = frame_size(Some("320x200".into()), Some(&preset));
        assert!(both.expect_err("rejected").contains("--size"));

        let list = ["game", "--headless", "--preset", "no_such"];
        let error = HeadlessOptions::from_args(&args(&list)).expect_err("rejected");
        assert!(
            error.contains("--preset") && error.contains("no_such.ron"),
            "{error}"
        );
    }

    #[cfg(feature = "editor")]
    #[test]
    fn the_editor_build_refuses_the_flags_of_a_bench_run() {
        for flag in STANDALONE_ONLY {
            let error = HeadlessOptions::from_args(&args(&["game", "--headless", flag, "x"]))
                .expect_err("rejected");
            assert!(
                error.contains(flag) && error.contains("standalone"),
                "{error}"
            );
        }
    }

    #[cfg(not(feature = "editor"))]
    #[test]
    fn a_scene_can_be_filled_and_moved() {
        let options = |list: &[&str]| {
            let list: Vec<&str> = ["game", "--headless"].iter().chain(list).copied().collect();
            HeadlessOptions::from_args(&args(&list)).map(|o| o.expect("headless"))
        };
        let given = options(&[
            "--bench-world",
            "10000",
            "--bench-lights",
            "1024",
            "--every-light",
            "--hour",
            "17.5",
            "--day-minutes",
            "0.5",
            "--offset",
            "4000,-8.5",
        ])
        .expect("parses");
        assert_eq!((given.bench_world, given.bench_lights), (10_000, 1024));
        assert!(given.every_light);
        assert_eq!((given.hour, given.day_minutes), (Some(17.5), Some(0.5)));
        assert!(!options(&[]).expect("parses").every_light);
        assert_eq!(given.offset, Vec2::new(4000.0, -8.5));
        for (bad, names) in [
            (vec!["--bench-world", "many"], "--bench-world"),
            (vec!["--bench-lights", "many"], "--bench-lights"),
            (vec!["--bench-lights", "8"], "--bench-world"),
            (vec!["--hour", "25"], "--hour"),
            (vec!["--hour", "noon"], "--hour"),
            (vec!["--hour"], "--hour"),
            (vec!["--day-minutes", "1"], "--hour"),
            (vec!["--hour", "1", "--day-minutes", "0"], "--day-minutes"),
            (vec!["--hour", "1", "--day-minutes", "inf"], "--day-minutes"),
            (vec!["--offset", "4000"], "--offset"),
            (vec!["--offset", "4000,inf"], "--offset"),
        ] {
            let error = options(&bad).expect_err("rejected");
            assert!(error.contains(names), "{error}");
        }
    }

    #[cfg(not(feature = "editor"))]
    #[test]
    fn a_flight_begins_at_a_second_and_can_lack_a_part_of_a_cell() {
        let options = |list: &[&str]| {
            let list: Vec<&str> = ["game", "--headless"].iter().chain(list).copied().collect();
            HeadlessOptions::from_args(&args(&list)).map(|o| o.expect("headless"))
        };
        let given = options(&["--flight", "61.5", "--late", "textures:3,-4:12"]).expect("parses");
        assert_eq!(given.flight, Some(61.5));
        let late = Fault {
            part: Part::Textures,
            cell: IVec2::new(3, -4),
            frames: Some(12),
        };
        assert_eq!((given.late, given.slow), (Some(late), 0));
        assert_eq!(options(&["--slow", "2"]).expect("parses").slow, 2);
        assert!(!given.unchecked);
        let given = options(&["--flight", "0", "--unchecked"]).expect("parses");
        assert!(given.unchecked);
        let never = options(&["--late", "ground:0,0:never"]).expect("parses");
        assert!(never.late.is_some_and(|late| late.frames.is_none()));
        for (bad, names) in [
            (vec!["--flight"], "--flight"),
            (vec!["--flight", "-1"], "--flight"),
            (vec!["--flight", "134"], "--flight"),
            (
                vec!["--flight", "0", "--camera-path", "fly.ron"],
                "--flight",
            ),
            (vec!["--unchecked"], "--flight"),
            (vec!["--late", "prop:3,-4:12"], "--late"),
            (vec!["--late", "ground:3:12"], "--late"),
            (vec!["--late", "ground:3,-4"], "--late"),
            (vec!["--late", "ground:3,-4:12:1"], "--late"),
        ] {
            let error = options(&bad).expect_err("rejected");
            assert!(error.contains(names), "{error}");
        }
    }

    #[test]
    fn headless_only_flags_need_the_flag() {
        let error =
            HeadlessOptions::from_args(&args(&["game", "--frames", "3"])).expect_err("rejected");
        assert!(error.contains("--frames") && error.contains("--headless"));
    }

    /// Every key `counters.json` writes can be asserted on by that name.
    /// (That `get` knows every counter is checked beside it, in the
    /// engine; this is about the names in the file.)
    #[test]
    fn every_counter_in_the_file_can_be_read_by_name() {
        let counters = RenderCounters {
            draw_calls: 1,
            triangles: 2,
            material_changes: 3,
            visible_entities: 4,
            geometry_indirect_draws: 6,
            shadow_indirect_draws: [8, 1, 0, 0],
            shadow_instances: [9, 0, 2, 0],
            shadow_triangles: [10, 0, 0, 3],
            visible_fingerprint: u64::MAX,
            gpu_memory_bytes: 5_000_000_000,
            has_last_frame: 11,
            lights: 12,
            lights_in_view: 13,
            max_lights_in_cluster: 14,
        };
        let serialized = serde_json::to_value(&counters).expect("serializes");
        let fields = serialized.as_object().expect("an object");
        assert_eq!(fields.len(), 14);
        for (name, value) in fields {
            let value = match value.as_array() {
                Some(cascades) => cascades.iter().map(|n| n.as_u64()).sum(),
                None => value.as_u64(),
            };
            assert_eq!(counters.get(name), value, "{name}");
        }
        assert_eq!(counters.get("lamps"), None);
    }

    #[test]
    fn counters_file_lists_the_run_then_frames_in_capture_order() {
        let sink = CaptureSink {
            dir: None,
            wanted: Vec::new(),
            names: BTreeMap::new(),
            run: Run {
                size: [320, 200],
                dt: 0.02,
                seed: 9,
                device: "llvmpipe (LLVM 20, 256 bits)".into(),
                driver: "Mesa 25.2.8".into(),
            },
            captured: vec![
                Captured {
                    frame: 0,
                    image: frame_file(0, None),
                    counters: RenderCounters {
                        draw_calls: 6,
                        triangles: 100,
                        material_changes: 3,
                        visible_entities: 16,
                        shadow_instances: [20, 21, 22, 23],
                        visible_fingerprint: u64::MAX,
                        gpu_memory_bytes: 5_000_000_000,
                        ..Default::default()
                    },
                },
                Captured {
                    frame: 7,
                    image: frame_file(7, Some("after_undo")),
                    counters: RenderCounters::default(),
                },
            ],
        };
        let json = sink.counters_json().expect("serializes");
        let expected = concat!(
            "{\n",
            "  \"size\": [\n    320,\n    200\n  ],\n",
            "  \"dt\": 0.02,\n",
            "  \"seed\": 9,\n",
            "  \"device\": \"llvmpipe (LLVM 20, 256 bits)\",\n",
            "  \"driver\": \"Mesa 25.2.8\",\n",
            "  \"frames\": [\n",
            "    {\n      \"frame\": 0,\n      \"image\": \"frame_00000.png\",\n",
            "      \"counters\": {\n        \"draw_calls\": 6,\n        \"triangles\": 100,\n",
            "        \"material_changes\": 3,\n        \"visible_entities\": 16,\n",
            "        \"geometry_indirect_draws\": 0,\n",
            "        \"shadow_indirect_draws\": [\n          0,\n          0,\n          0,\n          0\n        ],\n",
            "        \"shadow_instances\": [\n          20,\n          21,\n          22,\n          23\n        ],\n",
            "        \"shadow_triangles\": [\n          0,\n          0,\n          0,\n          0\n        ],\n",
            "        \"visible_fingerprint\": 18446744073709551615,\n",
            "        \"gpu_memory_bytes\": 5000000000,\n        \"has_last_frame\": 0,\n",
            "        \"lights\": 0,\n        \"lights_in_view\": 0,\n        \"max_lights_in_cluster\": 0\n      }\n    },\n",
            "    {\n      \"frame\": 7,\n      \"image\": \"frame_00007_after_undo.png\",\n",
            "      \"counters\": {\n        \"draw_calls\": 0,\n        \"triangles\": 0,\n",
            "        \"material_changes\": 0,\n        \"visible_entities\": 0,\n",
            "        \"geometry_indirect_draws\": 0,\n",
            "        \"shadow_indirect_draws\": [\n          0,\n          0,\n          0,\n          0\n        ],\n",
            "        \"shadow_instances\": [\n          0,\n          0,\n          0,\n          0\n        ],\n",
            "        \"shadow_triangles\": [\n          0,\n          0,\n          0,\n          0\n        ],\n",
            "        \"visible_fingerprint\": 0,\n",
            "        \"gpu_memory_bytes\": 0,\n        \"has_last_frame\": 0,\n",
            "        \"lights\": 0,\n        \"lights_in_view\": 0,\n        \"max_lights_in_cluster\": 0\n      }\n    }\n",
            "  ]\n",
            "}\n",
        );
        assert_eq!(json, expected);
    }
}
