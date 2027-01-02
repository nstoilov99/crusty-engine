//! Hearth, the indirect light: where its probes stand, and what each of them sees. ADR 0009
//! has the reasons.
//!
//! All of it is worked out cell by cell on the CPU, from what stands still and is drawn. The
//! same cell in the same surroundings gives the same bytes, on every machine: nothing here
//! calls a function that the system's library has its own way with, as a sine is.
//!
//! Lengths are in metres, Z is up. The front of a triangle is the side from which its corners
//! go round clockwise, as in the engine's meshes.

mod capture;
mod places;
mod pool;
mod scene;
mod tree;

pub use capture::{directions, nearest, Probes, Seen, DIRECTIONS, FAR, NEAREST, SKY};
pub use places::{Apart, Block, Open, Sites, BLOCK, RECORD};
pub use pool::{share_out, Packed};
pub use scene::{cell_of, Hit, Kind, Near, Part, Scene, CELL};

pub use light_trace::Triangle;

#[cfg(test)]
mod tests;
