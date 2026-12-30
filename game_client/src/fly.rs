//! `--fly <file>`: the fixed path over the big world, in a window and by the clock.
//!
//! The camera waits at the start until all that belongs around it is there, and then for
//! nothing any more. At the end the run writes what each frame lacked and how long the main
//! thread streamed in it, and leaves. `cargo xtask fly` starts it and reads the file.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rust_engine::engine::world::detail::{Missing, DETAIL_RADIUS};
use rust_engine::engine::world::{flight, StreamingConfig};
use serde::Serialize;

use crate::bench::arg_value;
use crate::smoke::Rendered;

const FLAG: &str = "--fly";
/// The start is given up after this long.
const PATIENCE: Duration = Duration::from_secs(60);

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
    /// Of the path.
    second: f32,
    /// What the main thread spent on streaming, the materials of new cells included.
    streaming_ms: f32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    missing: Vec<Missing>,
}

pub struct Fly {
    file: PathBuf,
    made: Instant,
    /// When the camera left the start.
    left: Option<Instant>,
    /// Where on the path this frame is.
    second: f32,
    streaming: Duration,
    /// What the start still lacks.
    waits_for: Vec<Missing>,
    frames: Vec<Frame>,
}

impl Fly {
    pub fn from_args(args: &[String]) -> Option<Self> {
        Some(Self {
            file: arg_value(args, FLAG)?.into(),
            made: Instant::now(),
            left: None,
            second: 0.0,
            streaming: Duration::ZERO,
            waits_for: Vec::new(),
            frames: Vec::new(),
        })
    }

    /// The second of the path that the frame shows. It stays the same until the next one begins.
    pub fn second(&self) -> f32 {
        self.second
    }

    pub fn begin_frame(&mut self) {
        self.streaming = Duration::ZERO;
        let seconds = self.left.map_or(0.0, |left| left.elapsed().as_secs_f32());
        self.second = seconds.min(flight::SECONDS);
    }

    /// Something of this frame's streaming has just been done, since `start`.
    pub fn streamed(&mut self, start: Instant) {
        self.streaming += start.elapsed();
    }

    /// The frame was handed over, and lacked this.
    pub fn end_frame(&mut self, missing: Vec<Missing>) {
        if self.left.is_none() {
            if missing.is_empty() {
                self.left = Some(Instant::now());
            }
            self.waits_for = missing;
            return;
        }
        self.frames.push(Frame {
            second: self.second,
            streaming_ms: self.streaming.as_secs_f32() * 1000.0,
            missing,
        });
    }

    /// After each frame: whether the run is over. Its file is written then.
    pub fn is_over(&self, rendered: &Rendered) -> Result<bool, String> {
        if let Some(fault) = &rendered.fault {
            return Err(format!("{FLAG}: {fault}"));
        }
        if !rendered.alive {
            return Err(format!("{FLAG}: the render thread stopped"));
        }
        if self.left.is_none() && self.made.elapsed() > PATIENCE {
            let missing = &self.waits_for;
            return Err(format!("{FLAG}: the start still lacks {missing:?}"));
        }
        if self.second < flight::SECONDS || self.frames.is_empty() {
            return Ok(false);
        }
        let error = |e: String| format!("{}: {e}", self.file.display());
        let text = serde_json::json!({ "frames": self.frames }).to_string();
        std::fs::write(&self.file, text).map_err(|e| error(e.to_string()))?;
        println!("fly: {} frames", self.frames.len());
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split(' ').map(String::from).collect()
    }

    #[test]
    fn the_clock_starts_once_nothing_of_the_start_is_missing() {
        let mut fly = Fly::from_args(&args("game --fly out.json")).expect("asked for");
        let missing = || {
            vec![Missing {
                cell: [1, 2],
                ground: true,
                textures: true,
                collision: false,
            }]
        };
        for lacks in [missing(), missing(), Vec::new()] {
            fly.begin_frame();
            assert_eq!(fly.second(), 0.0);
            fly.end_frame(lacks);
        }
        assert_eq!(fly.frames, [], "the wait is no part of it");
        std::thread::sleep(Duration::from_millis(5));
        fly.begin_frame();
        assert!(fly.second() >= 0.005);
        fly.end_frame(missing());
        let [frame] = &fly.frames[..] else {
            panic!("{:?}", fly.frames);
        };
        assert_eq!((frame.second, &frame.missing), (fly.second(), &missing()));
        let alive = Rendered {
            alive: true,
            ..Default::default()
        };
        assert_eq!(fly.is_over(&alive), Ok(false));
        assert!(fly.is_over(&Rendered::default()).is_err());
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
