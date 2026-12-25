//! Where a player is, as every client near them receives it 20 times a second.

use std::f32::consts::TAU;

use glam::Vec3;

use crate::world_grid::{cell_coord, cell_id_from_position, local_to_world, world_to_local};

/// Steps per meter. A cell of 64 m has exactly as many as a `u16` holds.
const STEPS: f32 = 1024.0;
/// Steps per turn.
const TURN: f32 = 65_536.0;

/// Position in steps of 1/1024 m, x and y from the corner of the interest cell.
/// Rounded down, so that a position never leaves its cell. This holds up to 8 km
/// from the origin, where an `f32` has no half steps left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackedPose {
    pub cell_id: u64,
    pub x: u16,
    pub y: u16,
    pub z: i32,
    pub yaw: u16,
}

impl PackedPose {
    pub fn pack(pos: Vec3, yaw: f32) -> Self {
        let cell_id = cell_id_from_position(pos.x, pos.y);
        // `as` clamps: just below a border the local position may round up to
        // the full 64 m.
        let steps = world_to_local(cell_coord(cell_id), pos) * STEPS;
        Self {
            cell_id,
            x: steps.x as u16,
            y: steps.y as u16,
            z: steps.z.floor() as i32,
            // Through i32, which wraps: a full turn is none.
            yaw: (yaw / TAU * TURN).round() as i32 as u16,
        }
    }

    /// The middle of the step, and the yaw within half a turn to each side.
    pub fn unpack(&self) -> (Vec3, f32) {
        let steps = Vec3::new(self.x.into(), self.y.into(), self.z as f32);
        let local = (steps + 0.5) / STEPS;
        let yaw = f32::from(self.yaw as i16) / TURN * TAU;
        (local_to_world(cell_coord(self.cell_id), local), yaw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    fn close(pos: Vec3) {
        let packed = PackedPose::pack(pos, 0.0);
        let (back, _) = packed.unpack();
        assert!(back.abs_diff_eq(pos, 0.001), "{pos} came back as {back}");
        let cell = cell_id_from_position(back.x, back.y);
        assert_eq!(cell, packed.cell_id, "{pos} left its cell");
    }

    #[test]
    fn a_position_survives_within_a_millimetre_and_in_its_cell() {
        for i in 0..5000 {
            let unit = |step: f64| (f64::from(i) * step).fract() as f32 * 2000.0 - 1000.0;
            close(Vec3::new(
                unit(0.754_877_67),
                unit(0.569_840_3),
                unit(0.618_034),
            ));
        }
        // At the borders, from both sides.
        for border in [-128.0f32, -64.0, 0.0, 64.0, 128.0] {
            for x in [border, border.next_up(), border.next_down()] {
                close(Vec3::new(x, -x, 0.0));
            }
        }
    }

    #[test]
    fn a_yaw_survives_a_full_turn() {
        for i in -100..=100 {
            let yaw = i as f32 / 100.0 * PI;
            let (_, back) = PackedPose::pack(Vec3::ZERO, yaw).unpack();
            let off = (back - yaw + PI).rem_euclid(TAU) - PI;
            assert!(off.abs() < 1e-4, "{yaw} came back as {back}");
        }
        let (_, back) = PackedPose::pack(Vec3::ZERO, TAU - 1e-6).unpack();
        assert_eq!(back, 0.0);
    }
}
