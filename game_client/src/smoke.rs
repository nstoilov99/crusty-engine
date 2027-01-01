//! `--smoke`: a windowed run that ends itself.
//!
//! A window never closes and never fails by itself, so nothing that runs
//! unattended could tell whether the window path still works. With
//! `--smoke` the client draws [`FRAMES`] frames in a real window, asks the
//! window for another size on the way, and leaves. The exit code is the
//! verdict: `cargo xtask smoke` runs it for the game, for a streamed
//! world and for the editor.
//!
//! It passes when all of this holds at the end:
//!
//! - the app started and all its frames ran;
//! - the render thread is alive and reported no failure
//!   (`RenderHealth`: most of its failures reach nobody otherwise);
//! - the window took another size, a swapchain of that size was made for
//!   it, and frames were presented to that swapchain;
//! - when the game shows a streamed world, cells of it were unloaded and
//!   others loaded after that, and the streamer had nothing to warn of. The
//!   run moves the places the world is streamed for, not the camera. With
//!   `--smoke-stream` it has to show one.
//!
//! With `--validate`, a validation error fails the run as any other run
//! (`main`).
//!
//! The run uses the real clock: that is the path under test. It ignores the
//! user files, so nothing is written on exit and the window is asked for
//! its default size on every machine (a small screen may give it less, and
//! the present mode is the default one, not a saved choice). It connects to
//! no server and does not take the mouse.

use glam::{IVec2, Vec3};
use rust_engine::engine::rendering::render_thread::RenderThread;
use std::collections::HashSet;
use winit::window::Window;

/// How many frames the run submits before it leaves.
pub const FRAMES: u64 = 120;

/// The frame after which the window is asked for another size.
const RESIZE_AT: u64 = 60;

/// How much smaller the window is asked to become, in pixels. Smaller, not
/// larger: a window may not grow past the screen it is on.
/// By an odd number, as a player may.
const SHRINK: [u32; 2] = [161, 91];

/// At how many percent of the window's size the scene is drawn, one after the other and
/// again. The window changes its size at the first of them.
const RENDER_SCALES: [u32; 3] = [67, 50, 100];
const FRAMES_OF_A_SCALE: u64 = 20;

/// How far a run through a streamed world gets before it turns back, in metres:
/// the sectors behind it show the coarse ground of far away then, and their cells
/// are loaded again on the way back.
const TRAVEL: f32 = 1_000.0;

pub fn requested(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "--smoke")
}

/// The flags of the other kinds of run. A smoke run is in a window, on its
/// own, for a fixed number of frames.
const OTHER_RUNS: [&str; 4] = ["--headless", "--connect", "--replay", "--bench-secs"];

/// Refuse what would make the run something other than what it says: a
/// scene that is not there (a window falls back to a test world), and the
/// flags of the other kinds of run.
pub fn check_args(args: &[String]) -> Result<(), String> {
    for other in OTHER_RUNS {
        // `--flag value` and `--flag=value`, as `bench::arg_value` reads them.
        let given = |arg: &String| {
            arg.strip_prefix(other)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
        };
        if args.iter().any(given) {
            return Err(format!("--smoke does not go with {other}"));
        }
    }
    Ok(())
}

/// What the render thread has done so far.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rendered {
    /// Frames handed to the swapchain.
    pub presented: u64,
    /// The first failure it reported.
    pub fault: Option<String>,
    /// False once the thread has ended.
    pub alive: bool,
}

impl Rendered {
    pub fn of(thread: Option<&RenderThread>) -> Self {
        match thread {
            Some(thread) => Self {
                presented: thread.health().frames_presented(),
                fault: thread.health().first_fault(),
                alive: thread.alive(),
            },
            None => Self::default(),
        }
    }
}

/// What the event loop does after a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Continue,
    /// Ask the window for this inner size.
    Resize([u32; 2]),
    /// Leave the event loop; [`Smoke::verdict`] says how it went.
    Leave,
}

/// One smoke run: where it is, and what went wrong so far.
#[derive(Debug, Default)]
pub struct Smoke {
    frame: u64,
    /// `--smoke-stream`: the run has to show a streamed world.
    streams: bool,
    /// The window's size when it was asked for another.
    before: Option<[u32; 2]>,
    /// The last swapchain made after that.
    swapchain: Option<NewSwapchain>,
    /// The cells of a streamed world, once one is loaded.
    world: Option<Cells>,
    /// The first thing that went wrong.
    failure: Option<String>,
}

#[derive(Debug, Default)]
struct Cells {
    resident: HashSet<IVec2>,
    loads: usize,
    unloads: usize,
    /// Loads after the first unload: they can get a freed place.
    reloads: usize,
}

/// A swapchain the render thread made after the window was asked to resize.
#[derive(Debug, Clone, Copy)]
struct NewSwapchain {
    size: [u32; 2],
    /// How many frames had been presented when the run first saw it.
    presented_before: Option<u64>,
}

impl Smoke {
    /// The run `args` ask for: `None` without `--smoke`.
    pub fn from_args(args: &[String]) -> Option<Self> {
        requested(args).then(|| Self {
            streams: args.iter().any(|arg| arg == "--smoke-stream"),
            ..Self::default()
        })
    }

    /// Something went wrong: the run leaves after this frame and fails
    /// with `why`. Only the first failure is kept; the rest follow from it.
    pub fn fail(&mut self, why: impl Into<String>) {
        self.failure.get_or_insert_with(|| why.into());
    }

    /// The render thread made a new swapchain of `size`.
    pub fn swapchain_recreated(&mut self, size: [u32; 2]) {
        if self.before.is_some() {
            self.swapchain = Some(NewSwapchain {
                size,
                presented_before: None,
            });
        }
    }

    /// `PostProcessingSettings::render_scale_percent` of this frame.
    pub fn render_scale_percent(&self) -> u32 {
        RENDER_SCALES[(self.frame / FRAMES_OF_A_SCALE) as usize % RENDER_SCALES.len()]
    }

    /// How far from the camera a world is to be streamed this frame. It goes
    /// out and comes back, so meshes are uploaded and freed while frames are
    /// drawn.
    #[cfg_attr(feature = "editor", allow(dead_code))] // only the game streams its smoke run
    pub fn travel(&self) -> Vec3 {
        let half = FRAMES as f32 / 2.0;
        let out = 1.0 - (self.frame as f32 - half).abs() / half;
        Vec3::X * TRAVEL * out
    }

    /// The cells of a streamed world that show their ground now.
    #[cfg_attr(feature = "editor", allow(dead_code))] // only the game streams its smoke run
    pub fn streamed(&mut self, resident: HashSet<IVec2>) {
        let cells = self.world.get_or_insert_with(Cells::default);
        let loaded = resident.difference(&cells.resident).count();
        cells.loads += loaded;
        if cells.unloads > 0 {
            cells.reloads += loaded;
        }
        cells.unloads += cells.resident.difference(&resident).count();
        cells.resident = resident;
    }

    /// A frame was submitted with the window at `window` pixels.
    pub fn after_frame(&mut self, window: [u32; 2], rendered: &Rendered) -> Next {
        self.frame += 1;
        if let Some(fault) = &rendered.fault {
            self.fail(fault.clone());
        } else if !rendered.alive {
            self.fail("the render thread stopped");
        }
        if let Some(swapchain) = &mut self.swapchain {
            swapchain.presented_before.get_or_insert(rendered.presented);
        }
        if self.failure.is_some() || self.frame >= FRAMES {
            return Next::Leave;
        }
        if self.frame == RESIZE_AT {
            self.before = Some(window);
            let smaller = |size: u32, by: u32| size.saturating_sub(by).max(1);
            return Next::Resize([smaller(window[0], SHRINK[0]), smaller(window[1], SHRINK[1])]);
        }
        Next::Continue
    }

    /// How the run went, once the event loop has ended with the window at
    /// `window` pixels: what it did, or what went wrong.
    pub fn verdict(&self, window: [u32; 2], rendered: &Rendered) -> Result<String, String> {
        // The render thread may still have had frames to draw when the run
        // left the loop: what it says now counts too.
        if let Some(why) = self.failure.as_ref().or(rendered.fault.as_ref()) {
            return Err(format!("smoke: frame {}: {why}", self.frame));
        }
        if self.frame < FRAMES {
            return Err(format!(
                "smoke: the window closed after {} of {FRAMES} frames",
                self.frame
            ));
        }
        let size = |[w, h]: [u32; 2]| format!("{w}x{h}");
        let before = self.before.unwrap_or(window);
        if window == before {
            return Err(format!(
                "smoke: the window was asked for another size at frame {RESIZE_AT} \
                 and stayed {}",
                size(window)
            ));
        }
        let swapchain = self.swapchain.ok_or_else(|| {
            format!(
                "smoke: the window went from {} to {} and no swapchain was made for it",
                size(before),
                size(window)
            )
        })?;
        if swapchain.size != window {
            return Err(format!(
                "smoke: the window is {} and the swapchain {}",
                size(window),
                size(swapchain.size)
            ));
        }
        let seen_at = swapchain.presented_before.unwrap_or(rendered.presented);
        let since = rendered.presented.saturating_sub(seen_at);
        if since == 0 {
            return Err(format!(
                "smoke: a swapchain of {} was made and no frame was presented to it",
                size(swapchain.size)
            ));
        }
        let streamed = match &self.world {
            None if self.streams => {
                return Err("smoke: no world was loaded to stream".into());
            }
            None => String::new(),
            Some(Cells { reloads: 0, .. }) => {
                return Err("smoke: no cell of the world went out and another in".into());
            }
            Some(cells) => format!(
                "; {} cells were streamed in and {} out",
                cells.loads, cells.unloads
            ),
        };
        Ok(format!(
            "smoke: {FRAMES} frames; the window went from {} to {}, the swapchain followed \
             and {since} frames were presented to it{streamed}",
            size(before),
            size(window)
        ))
    }

    /// After a frame of a windowed run, which rendered or failed with
    /// `frame`'s error: count it, and ask `window` for its new size when it
    /// is time. True when the run is over and the event loop should end.
    pub fn step(
        &mut self,
        window: &Window,
        frame: Result<(), String>,
        thread: Option<&RenderThread>,
    ) -> bool {
        if let Err(why) = frame {
            self.fail(format!("the frame did not render: {why}"));
        }
        match self.after_frame(size_of(window), &Rendered::of(thread)) {
            Next::Continue => false,
            Next::Resize([width, height]) => {
                // The answer comes as a `Resized` event, which the app
                // handles as it handles a person dragging the window's edge.
                let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(width, height));
                false
            }
            Next::Leave => true,
        }
    }

    /// The [`verdict`](Self::verdict) for `window` as it is now, once the
    /// event loop has ended.
    ///
    /// It stops the render thread first. The last frames the run submitted
    /// are still queued or being drawn when the loop ends, and the thread
    /// finishes them before it stops: what they did is part of the verdict.
    pub fn finish(
        &self,
        window: &Window,
        thread: Option<&mut RenderThread>,
    ) -> Result<String, String> {
        let rendered = match thread {
            Some(thread) => {
                thread.shutdown();
                Rendered::of(Some(thread))
            }
            None => Rendered::default(),
        };
        self.verdict(size_of(window), &rendered)
    }
}

/// The window's inner size in pixels.
fn size_of(window: &Window) -> [u32; 2] {
    let size = window.inner_size();
    [size.width, size.height]
}

/// How a windowed run went, once its event loop has ended: the process's
/// result. `start_failure` is why the window or the app could not be made;
/// `verdict` is that of the app's smoke run ([`Smoke::finish`]), when it
/// started with `--smoke`.
pub fn outcome(
    start_failure: Option<&str>,
    requested: bool,
    verdict: Option<Result<String, String>>,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(why) = start_failure {
        return Err(why.into());
    }
    match verdict {
        Some(verdict) => {
            println!("{}", verdict?);
            Ok(())
        }
        None if requested => Err("smoke: the app never started".into()),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: [u32; 2] = [1280, 720];
    const SMALLER: [u32; 2] = [1119, 629];

    /// A healthy render thread that has presented `presented` frames.
    fn rendered(presented: u64) -> Rendered {
        Rendered {
            presented,
            fault: None,
            alive: true,
        }
    }

    /// A run to its end. The window takes the size it is asked for when
    /// `resizes`, a swapchain is made at `swapchain` if any, and frames
    /// keep being presented while `presents`.
    fn run(resizes: bool, swapchain: Option<[u32; 2]>, presents: bool) -> Result<String, String> {
        let mut smoke = Smoke::default();
        let mut window = START;
        let mut presented = 0;
        loop {
            match smoke.after_frame(window, &rendered(presented)) {
                Next::Continue => {}
                Next::Resize(asked) => {
                    assert_eq!(asked, SMALLER);
                    if resizes {
                        window = asked;
                    }
                    if let Some(size) = swapchain {
                        smoke.swapchain_recreated(size);
                    }
                }
                Next::Leave => return smoke.verdict(window, &rendered(presented)),
            }
            if presents || smoke.before.is_none() {
                presented += 1;
            }
        }
    }

    /// A run whose world has `cells(frame)` loaded.
    fn run_through(cells: fn(u64) -> HashSet<IVec2>) -> Result<String, String> {
        let mut smoke = Smoke::default();
        let mut window = START;
        loop {
            smoke.streamed(cells(smoke.frame));
            match smoke.after_frame(window, &rendered(smoke.frame)) {
                Next::Continue => {}
                Next::Resize(asked) => {
                    window = asked;
                    smoke.swapchain_recreated(asked);
                }
                Next::Leave => return smoke.verdict(window, &rendered(FRAMES)),
            }
        }
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| arg.to_string()).collect()
    }

    /// Through a run that resizes and ends well, with the window as it is then.
    fn to_the_end(smoke: &mut Smoke) -> [u32; 2] {
        let mut window = START;
        loop {
            match smoke.after_frame(window, &rendered(smoke.frame)) {
                Next::Resize(asked) => {
                    window = asked;
                    smoke.swapchain_recreated(asked);
                }
                Next::Leave => return window,
                Next::Continue => {}
            }
        }
    }

    #[test]
    fn the_flag_is_read() {
        assert!(requested(&args(&["game", "--smoke", "--validate"])));
        assert!(!requested(&args(&[
            "game",
            "--scene",
            "scenes/smoke.scene"
        ])));
        let plain = Smoke::from_args(&args(&["game", "--smoke"])).expect("a run");
        assert!(!plain.streams);
        assert!(Smoke::from_args(&args(&["game", "--smoke-stream"])).is_none());
    }

    #[test]
    fn the_window_changes_its_size_while_the_scene_is_smaller() {
        let at = |frame| {
            let smoke = Smoke {
                frame,
                ..Smoke::default()
            };
            smoke.render_scale_percent()
        };
        let scales: Vec<u32> = (0..FRAMES).step_by(20).map(at).collect();
        assert_eq!(scales, [67, 50, 100, 67, 50, 100]);
        assert_eq!((at(RESIZE_AT - 1), at(RESIZE_AT)), (100, 67));
    }

    #[test]
    fn a_run_that_has_to_stream_fails_without_a_world() {
        let mut smoke =
            Smoke::from_args(&args(&["game", "--smoke", "--smoke-stream"])).expect("a run");
        assert!(smoke.streams);
        let window = to_the_end(&mut smoke);
        let error = smoke
            .verdict(window, &rendered(FRAMES))
            .expect_err("no world");
        assert!(error.contains("no world"), "{error}");
    }

    #[test]
    fn the_flags_of_other_runs_are_refused() {
        assert_eq!(
            check_args(&args(&["game", "--smoke", "--validate"])),
            Ok(())
        );
        for other in OTHER_RUNS {
            let error = check_args(&args(&["game", "--smoke", other])).expect_err(other);
            assert!(error.contains(other), "{error}");
        }
        let error = check_args(&args(&["game", "--smoke", "--bench-secs=5"]));
        assert!(error.is_err(), "the other spelling");
        // A flag that only starts the same way is another flag.
        assert_eq!(
            check_args(&args(&["game", "--smoke", "--replay-speed"])),
            Ok(())
        );
    }

    #[test]
    fn a_run_whose_swapchain_follows_the_window_passes() {
        let done = run(true, Some(SMALLER), true).expect("passes");
        assert!(done.contains("from 1280x720 to 1119x629"), "{done}");
        assert!(done.contains("frames were presented to it"), "{done}");
    }

    #[test]
    fn a_world_has_to_lose_a_cell_and_get_one() {
        // One cell stays, another comes, goes at frame 20 and is back at 30.
        let done = run_through(|frame| {
            let mut cells = HashSet::from([IVec2::ZERO]);
            cells.extend((!(20..30).contains(&frame)).then_some(IVec2::X));
            cells
        })
        .expect("passes");
        assert!(
            done.ends_with("; 3 cells were streamed in and 1 out"),
            "{done}"
        );
        let still = run_through(|_| HashSet::from([IVec2::ZERO]));
        assert!(still.expect_err("nothing goes").contains("no cell"));
        let emptied =
            run_through(|frame| (frame < 20).then_some(IVec2::ZERO).into_iter().collect());
        assert!(emptied.expect_err("nothing comes").contains("no cell"));
    }

    /// Far enough that the cells around the start go, and back again.
    #[test]
    fn the_travel_goes_out_and_comes_back() {
        let at = |frame| {
            Smoke {
                frame,
                ..Default::default()
            }
            .travel()
        };
        assert_eq!(at(0), Vec3::ZERO);
        assert_eq!(at(FRAMES / 2), Vec3::X * TRAVEL);
        assert_eq!(at(FRAMES), Vec3::ZERO);
    }

    #[test]
    fn a_window_that_keeps_its_size_fails() {
        let error = run(false, None, true).expect_err("no resize");
        assert!(error.contains("stayed 1280x720"), "{error}");
    }

    #[test]
    fn a_swapchain_that_does_not_follow_fails() {
        let error = run(true, None, true).expect_err("no swapchain");
        assert!(error.contains("no swapchain was made"), "{error}");
        let error = run(true, Some(START), true).expect_err("old size");
        assert!(
            error.contains("the window is 1119x629 and the swapchain 1280x720"),
            "{error}"
        );
    }

    /// A new swapchain that nothing is drawn to is no better than none.
    #[test]
    fn a_swapchain_nothing_is_presented_to_fails() {
        let error = run(true, Some(SMALLER), false).expect_err("no frames");
        assert!(error.contains("no frame was presented to it"), "{error}");
    }

    /// A swapchain made before the window was asked is not the answer.
    #[test]
    fn only_a_swapchain_made_after_the_request_counts() {
        let mut smoke = Smoke::default();
        smoke.swapchain_recreated(SMALLER);
        let mut window = START;
        loop {
            match smoke.after_frame(window, &rendered(1)) {
                Next::Resize(asked) => window = asked,
                Next::Leave => break,
                Next::Continue => {}
            }
        }
        assert!(smoke.verdict(window, &rendered(1)).is_err());
    }

    #[test]
    fn a_failure_ends_the_run_and_is_the_verdict() {
        let mut smoke = Smoke::default();
        assert_eq!(smoke.after_frame(START, &rendered(1)), Next::Continue);
        smoke.fail("the frame did not render: out of memory");
        smoke.fail("a later one");
        assert_eq!(smoke.after_frame(START, &rendered(1)), Next::Leave);
        assert_eq!(
            smoke.verdict(START, &rendered(1)),
            Err("smoke: frame 2: the frame did not render: out of memory".into())
        );
    }

    /// What the render thread says of itself ends the run too.
    #[test]
    fn a_render_thread_that_fails_or_stops_ends_the_run() {
        let failed = Rendered {
            fault: Some("render_thread: present error: DeviceLost".into()),
            ..rendered(3)
        };
        let mut smoke = Smoke::default();
        assert_eq!(smoke.after_frame(START, &failed), Next::Leave);
        let error = smoke.verdict(START, &failed).expect_err("failed");
        assert!(error.ends_with("present error: DeviceLost"), "{error}");

        let stopped = Rendered {
            alive: false,
            ..rendered(3)
        };
        let mut smoke = Smoke::default();
        assert_eq!(smoke.after_frame(START, &stopped), Next::Leave);
        let error = smoke.verdict(START, &stopped).expect_err("stopped");
        assert!(error.ends_with("the render thread stopped"), "{error}");
    }

    /// The last frames are still being drawn when the run leaves the loop.
    #[test]
    fn a_failure_after_the_last_frame_fails_the_run() {
        let mut smoke = Smoke::default();
        let window = to_the_end(&mut smoke);
        assert!(smoke.verdict(window, &rendered(FRAMES)).is_ok());
        let late = Rendered {
            fault: Some("render_thread: present error: DeviceLost".into()),
            ..rendered(FRAMES)
        };
        let error = smoke.verdict(window, &late).expect_err("late");
        assert!(error.ends_with("present error: DeviceLost"), "{error}");
    }

    #[test]
    fn a_window_closed_early_fails() {
        let mut smoke = Smoke::default();
        smoke.after_frame(START, &rendered(1));
        let error = smoke.verdict(START, &rendered(1)).expect_err("closed");
        assert!(error.contains("closed after 1 of 120 frames"), "{error}");
    }
}
