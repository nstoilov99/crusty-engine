//! World streaming (M4): zone & chunk lifecycle driven by the M3 world
//! manifest. See `docs/roadmap/COMPLETED.md` ▸ Task M4.

mod changes;
pub mod detail;
pub mod flight;
pub mod ground;
pub mod lifecycle;
pub mod near;
pub mod paint;
pub mod probes;
mod props;
pub mod sectors;
pub mod still;
pub mod streamer;

pub use lifecycle::{StreamingCtx, StreamingFrameOutput};
pub use sectors::StreamedGround;
pub use streamer::{
    diff_ops, load_world, Fault, LoadedWorld, Part, StreamOps, StreamingConfig, WorldLoadReport,
    WorldStreamer, ZoneChanged,
};
