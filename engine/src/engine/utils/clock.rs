//! The run's frame clock: the source of the simulation step
//! (`GameLoop::tick` returns [`frame_step`]) and of every UI and editor
//! timer (toast expiry, save indicators, hover delays, preview playback).
//!
//! Normally it is the wall clock, and `frame_step` is `None`. A headless
//! run switches it to frame time ([`use_frame_time`]) and moves it by the
//! fixed step once per frame ([`advance`]); from then on ECS `Time`,
//! physics, animation and the UI all advance by that step, so a run is the
//! same every time. Changing `advance` or `use_frame_time` changes what
//! every headless run simulates.
//!
//! Not for measuring how long work took (profiling, budgets, benchmarks):
//! those want real time and keep `Instant::now()`.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

static FRAME_TIME: AtomicBool = AtomicBool::new(false);
static FRAME_NANOS: AtomicU64 = AtomicU64::new(0);
static FRAME_STEP_BITS: AtomicU32 = AtomicU32::new(0);
static START: OnceLock<Instant> = OnceLock::new();

/// Switch to frame time for the rest of the process.
pub fn use_frame_time() {
    START.get_or_init(Instant::now);
    FRAME_TIME.store(true, Ordering::Relaxed);
}

/// Move frame time forward by one frame of `dt` seconds.
pub fn advance(dt: f32) {
    FRAME_STEP_BITS.store(dt.to_bits(), Ordering::Relaxed);
    FRAME_NANOS.fetch_add(
        Duration::from_secs_f32(dt).as_nanos() as u64,
        Ordering::Relaxed,
    );
}

/// The current frame's step in seconds, exactly as given to [`advance`];
/// `None` on the wall clock. `GameLoop` returns it as the frame delta, so
/// simulation and editor timers are stepped from one place.
pub fn frame_step() -> Option<f32> {
    FRAME_TIME
        .load(Ordering::Relaxed)
        .then(|| f32::from_bits(FRAME_STEP_BITS.load(Ordering::Relaxed)))
}

pub fn now() -> Instant {
    match (FRAME_TIME.load(Ordering::Relaxed), START.get()) {
        (true, Some(start)) => *start + Duration::from_nanos(FRAME_NANOS.load(Ordering::Relaxed)),
        _ => Instant::now(),
    }
}

/// The time of day to show. On frame time every run begins at the same noon, so that its
/// pictures are the same.
#[cfg(feature = "editor")]
pub fn local_time() -> chrono::DateTime<chrono::Local> {
    use chrono::{Local, TimeZone};
    let start = Local.with_ymd_and_hms(2026, 1, 1, 12, 0, 0).earliest();
    match start.filter(|_| FRAME_TIME.load(Ordering::Relaxed)) {
        Some(noon) => noon + Duration::from_nanos(FRAME_NANOS.load(Ordering::Relaxed)),
        None => Local::now(),
    }
}

/// Time since `earlier` on this clock; use it instead of `earlier.elapsed()`.
pub fn elapsed(earlier: Instant) -> Duration {
    now().saturating_duration_since(earlier)
}
