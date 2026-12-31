//! `--fly <file>`: the fixed path over the big world, in a window and by the clock.
//!
//! The camera waits at the start until all that belongs around it is there, and then for
//! nothing any more. At the end the run writes what each frame lacked and how long the main
//! thread streamed in it, and leaves. `cargo xtask fly` starts it and reads the file.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rust_engine::engine::world::detail::DETAIL_RADIUS;
use rust_engine::engine::world::{flight, StreamingConfig};
use serde::Serialize;
use winit::dpi::PhysicalSize;

use crate::bench::arg_value;
use crate::headless::Seen;
use crate::smoke::Rendered;

const FLAG: &str = "--fly";
/// The start is given up after this long.
const PATIENCE: Duration = Duration::from_secs(60);
/// The window of the gate, whatever the scale of the desktop.
pub const SIZE: PhysicalSize<u32> = PhysicalSize::new(1920, 1080);

/// A cell is asked for one ring before it may be missing.
pub fn streaming() -> StreamingConfig {
    StreamingConfig {
        r_load: DETAIL_RADIUS + 1,
        r_unload: DETAIL_RADIUS + 2,
        ..Default::default()
    }
}

/// Whether `args` ask for it. It goes with no other kind of run.
pub fn requested(args: &[String]) -> Result<bool, String> {
    let is_given = |flag: &str| args.iter().any(|arg| arg.split('=').next() == Some(flag));
    if !is_given(FLAG) {
        return Ok(false);
    }
    if arg_value(args, FLAG).is_none() {
        return Err(format!("{FLAG} needs the file to write"));
    }
    let others = ["--headless", "--smoke", "--connect", "--bench-secs"];
    match others.into_iter().find(|other| is_given(other)) {
        Some(other) => Err(format!("{FLAG} does not go with {other}")),
        None => Ok(true),
    }
}

/// One frame in the file.
#[derive(Debug, Serialize, PartialEq)]
struct Frame {
    /// Since the camera left the start, also beyond the end of the path.
    second: f32,
    /// What the main thread spent on streaming, the materials of new cells included.
    streaming_ms: f32,
    #[serde(flatten)]
    seen: Seen,
}

pub struct Fly {
    file: PathBuf,
    made: Instant,
    /// When the camera left the start.
    left: Option<Instant>,
    /// Since then, for this frame.
    second: f32,
    streaming: Duration,
    /// What the start still lacks.
    waits_for: Option<Seen>,
    frames: Vec<Frame>,
    /// How many were handed over, those of the wait too.
    sent: u64,
    /// The first thing that went wrong.
    failure: Option<String>,
}

impl Fly {
    pub fn from_args(args: &[String]) -> Option<Self> {
        Some(Self {
            file: arg_value(args, FLAG)?.into(),
            made: Instant::now(),
            left: None,
            second: 0.0,
            streaming: Duration::ZERO,
            waits_for: None,
            frames: Vec::new(),
            sent: 0,
            failure: None,
        })
    }

    /// The second of the path that the frame shows. It stays the same until the next one begins.
    pub fn second(&self) -> f32 {
        self.second.min(flight::SECONDS)
    }

    pub fn begin_frame(&mut self) {
        self.streaming = Duration::ZERO;
        self.second = self.left.map_or(0.0, |left| left.elapsed().as_secs_f32());
    }

    /// Something of this frame's streaming has just been done, since `start`.
    pub fn streamed(&mut self, start: Instant) {
        self.streaming += start.elapsed();
    }

    /// The frame was handed over.
    pub fn end_frame(&mut self, seen: Seen) {
        self.sent += 1;
        if self.left.is_none() {
            if seen.missing.is_empty() && seen.waiting == 0 {
                self.left = Some(Instant::now());
            }
            self.waits_for = Some(seen);
            return;
        }
        self.frames.push(Frame {
            second: self.second,
            streaming_ms: self.streaming.as_secs_f32() * 1000.0,
            seen,
        });
    }

    fn is_at_the_end(&self) -> bool {
        let last = self.frames.last();
        last.is_some_and(|frame| frame.second >= flight::SECONDS)
    }

    /// After each frame, with what became of it and the size of the window: whether to leave.
    pub fn step(
        &mut self,
        frame: Result<(), String>,
        window: PhysicalSize<u32>,
        rendered: &Rendered,
    ) -> bool {
        let failure = frame.err().or_else(|| rendered.fault.clone()).or_else(|| {
            let PhysicalSize { width, height } = window;
            let waits_long = self.left.is_none() && self.made.elapsed() > PATIENCE;
            if !rendered.alive {
                Some("the render thread stopped".into())
            } else if window != SIZE {
                Some(format!(
                    "the window has {width} x {height} pixels and not {} x {}",
                    SIZE.width, SIZE.height
                ))
            } else {
                waits_long.then(|| format!("the start still lacks {:?}", self.waits_for))
            }
        });
        self.failure = self.failure.take().or(failure);
        self.failure.is_some() || self.is_at_the_end()
    }

    /// Once the render thread has ended, with all that it did: writes the file, or says why
    /// this was no flight.
    pub fn finish(&self, rendered: &Rendered) -> Result<(), String> {
        let shown = rendered.presented;
        let failure = self.failure.clone().or_else(|| rendered.fault.clone());
        let failure = failure.or_else(|| {
            if !self.is_at_the_end() {
                Some("the window was closed before the end of the path".into())
            } else {
                let sent = self.sent;
                (shown < sent).then(|| format!("only {shown} of {sent} frames were shown"))
            }
        });
        if let Some(why) = failure {
            return Err(format!("{FLAG}: {why}"));
        }
        let error = |e: String| format!("{}: {e}", self.file.display());
        let text = serde_json::json!({ "frames": self.frames }).to_string();
        std::fs::write(&self.file, text).map_err(|e| error(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_engine::engine::world::detail::Missing;

    fn args(text: &str) -> Vec<String> {
        text.split(' ').map(String::from).collect()
    }

    fn seen(missing: &[Missing]) -> Seen {
        Seen {
            camera: [1.0, 2.0, 3.0],
            missing: missing.to_vec(),
            uncovered: Vec::new(),
            waiting: 0,
        }
    }

    /// A render thread that has shown so many frames.
    fn shown(presented: u64) -> Rendered {
        Rendered {
            presented,
            alive: true,
            fault: None,
        }
    }

    const MISSING: Missing = Missing {
        cell: [1, 2],
        ground: true,
        textures: true,
        collision: false,
        props: false,
    };

    #[test]
    fn the_clock_starts_once_nothing_of_the_start_is_missing() {
        let mut fly = Fly::from_args(&args("game --fly out.json")).expect("asked for");
        for (lacks, waiting) in [(&[MISSING][..], 1), (&[], 1), (&[], 0)] {
            fly.begin_frame();
            assert_eq!(fly.second(), 0.0);
            fly.end_frame(Seen {
                waiting,
                ..seen(lacks)
            });
        }
        assert_eq!(fly.frames, [], "the wait is no part of it");
        std::thread::sleep(Duration::from_millis(5));
        fly.begin_frame();
        assert!(fly.second() >= 0.005);
        fly.end_frame(seen(&[MISSING]));
        let [frame] = &fly.frames[..] else {
            panic!("{:?}", fly.frames);
        };
        assert_eq!(
            (frame.second, &frame.seen.missing[..]),
            (fly.second(), &[MISSING][..])
        );
    }

    /// One that has just handed over its last frame.
    fn at_the_end(folder: &std::path::Path) -> Fly {
        let file = folder.join("flight.json");
        let mut fly = Fly::from_args(&["--fly".into(), file.display().to_string()]);
        let fly = fly.as_mut().expect("asked for");
        fly.end_frame(seen(&[]));
        assert!(!fly.step(Ok(()), SIZE, &shown(1)));
        fly.second = flight::SECONDS + 0.5;
        assert_eq!(fly.second(), flight::SECONDS);
        fly.end_frame(seen(&[]));
        std::mem::replace(fly, Fly::from_args(&args("game --fly none")).expect("one"))
    }

    #[test]
    fn a_flight_that_was_not_wholly_shown_writes_nothing() {
        let name = format!("crusty_flight_{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).expect("a folder");
        let file = folder.join("flight.json");
        let ends = |change: &dyn Fn(&mut Fly), rendered: Rendered| {
            let mut fly = at_the_end(&folder);
            change(&mut fly);
            let error = fly.finish(&rendered).expect_err("no flight");
            assert!(!file.exists());
            error
        };
        assert!(ends(&|_| {}, shown(1)).contains("only 1 of 2 frames"));
        let faulty = Rendered {
            fault: Some("lost".into()),
            ..shown(2)
        };
        assert!(ends(&|_| {}, faulty.clone()).contains("lost"));
        let closed = ends(&|fly| fly.frames[0].second = 130.0, shown(2));
        assert!(closed.contains("closed before the end"));
        let stops = [
            (Err("no frame".to_string()), SIZE, shown(2), "no frame"),
            (Ok(()), PhysicalSize::new(0, 0), shown(2), "0 x 0 pixels"),
            (Ok(()), SIZE, Rendered::default(), "stopped"),
            (Ok(()), SIZE, faulty, "lost"),
        ];
        for (frame, window, rendered, why) in stops {
            let stop = |fly: &mut Fly| assert!(fly.step(frame.clone(), window, &rendered));
            assert!(ends(&stop, shown(2)).contains(why));
        }

        let mut fly = at_the_end(&folder);
        assert!(fly.step(Ok(()), SIZE, &shown(1)), "it is over");
        assert_eq!(fly.finish(&shown(2)), Ok(()));
        assert!(file.exists());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn it_needs_a_file_and_is_the_only_kind_of_run() {
        assert_eq!(requested(&args("game --scene a.scene")), Ok(false));
        assert_eq!(requested(&args("game --fly out.json")), Ok(true));
        assert!(requested(&args("game --fly")).is_err());
        for other in ["--headless", "--smoke", "--connect=a", "--bench-secs 3"] {
            assert!(requested(&args(&format!("game --fly out.json {other}"))).is_err());
        }
    }
}
