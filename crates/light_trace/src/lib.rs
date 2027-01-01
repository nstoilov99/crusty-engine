//! Light among triangles, worked out on the CPU without the engine: what a ray meets, and
//! how much light arrives at a point after any number of bounces. It is what the light in the
//! game is measured against, so it takes no shortcut that the game takes.
//!
//! Lengths are in metres, Z is up, and light is linear. A triangle's front is the side from
//! which its corners go round clockwise, as in the engine's meshes.

mod points;
mod random;
mod trace;
mod tree;

pub use points::Point;
pub use trace::{luminance, Lamp, Light, Reference, Sun};
pub use tree::{Hit, Tree};

use glam::{DVec3, Vec3};

/// Something that stands still, or a part of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Triangle {
    pub corners: [Vec3; 3],
    /// The share of light that it sends back.
    pub color: Vec3,
}

impl Triangle {
    /// Out of the front, as long as twice the area. 0 for one without an area.
    fn across(&self) -> DVec3 {
        let [a, b, c] = self.corners.map(|it| it.as_dvec3());
        (c - a).cross(b - a)
    }
}
