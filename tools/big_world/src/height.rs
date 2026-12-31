//! The ground: ridges 1,024 m apart with softer hills on them. Smooth enough that heights
//! 8 m apart are at most 0.26 m off, and yet 45° steep somewhere in every square kilometre.

use crate::random;
use game_shared::collision::heights::SQUARES;
use glam::IVec2;

/// The cells along one side of the whole world.
pub const CELLS: i32 = 128;
/// The squares of 2 m along one side of a sector.
pub use game_shared::terrain::SECTOR_SQUARES as SECTOR;
/// Those of half the world.
const HALF: i32 = CELLS / 2 * SQUARES as i32;

/// One, in the fixed point that all of this is counted in: it divides evenly into what an
/// `f32` holds.
pub(crate) const ONE: i64 = 1 << 16;
/// Of a ridge and the hollow beside it, in squares.
const RIDGE: i32 = 256;

/// In metres, at a place on the grid of 2 m. The world ends at `HALF` each way.
pub fn height(at: IVec2) -> f32 {
    let IVec2 { x, y } = at + HALF;
    // Up one side of a ridge and down the other, with its steepest part in the middle.
    let from_middle = x.rem_euclid(RIDGE) - RIDGE / 2;
    let slope = ONE - 2 * smooth(RIDGE / 2 - from_middle.abs(), RIDGE);
    // Hills, but none where the ridge alone is as steep as it may be.
    let flat = (0..6).fold(slope, |flat, _| flat * slope / ONE);
    let hills =
        80 * noise(x, y, 128) + 12 * noise(x + 43, y + 55, 64) + 4 * noise(x + 7, y + 11, 32);
    let height = slope * 2 * ONE / 960 - flat * hills / ONE;
    let is_down = (x.div_euclid(RIDGE) % 2 != 0) != (from_middle < 0);
    let height = if is_down { -height } else { height };
    height as f32 / ONE as f32
}

/// The same with bumps on it, 8 to 64 m apart and as steep. Coarse ground is metres off it.
pub fn rough(at: IVec2) -> f32 {
    let IVec2 { x, y } = at + HALF;
    let bumps: i64 = [4, 8, 16, 32]
        .map(|length| i64::from(length) * noise(x + length, y, length))
        .iter()
        .sum();
    height(at) + bumps as f32 * 0.25 / ONE as f32
}

/// The heights of a sector, for `game_shared::terrain::Sector::new`.
pub fn in_sector(height: fn(IVec2) -> f32, sector: IVec2) -> impl Fn(i32, i32) -> f32 {
    move |x, y| height(sector * SECTOR + IVec2::new(x, y))
}

/// From 0 to [`ONE`] on the way from 0 to `length`, flat and without a bend at both ends.
fn smooth(at: i32, length: i32) -> i64 {
    let (at, length) = (i64::from(at), i64::from(length));
    ONE * at.pow(3) * (10 * length * length - 15 * at * length + 6 * at * at) / length.pow(5)
}

/// From 0 to [`ONE`], with a value of its own every `period` squares and smooth between them.
pub(crate) fn noise(x: i32, y: i32, period: i32) -> i64 {
    let (column, row) = (x.div_euclid(period), y.div_euclid(period));
    let along = |at: i32| smooth(at.rem_euclid(period), period);
    let (along_x, along_y) = (along(x), along(y));
    let value = |x: i32, y: i32| i64::from(random(column + x, row + y, 0) >> 16);
    let mix = |a: i64, b: i64, along: i64| a + (b - a) * along / ONE;
    mix(
        mix(value(0, 0), value(1, 0), along_x),
        mix(value(0, 1), value(1, 1), along_x),
        along_y,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::collision::heights::{corners, ground_under, SPACING};
    use glam::Vec2;

    /// What the words of the gate ask of the ground, on every triangle of it.
    #[test]
    fn the_ground_is_high_and_steep_and_yet_smooth() {
        const SIDE: i32 = HALF * 2 + 1;
        let place = |i: i32| IVec2::new(i % SIDE, i / SIDE);
        let all: Vec<f32> = (0..SIDE * SIDE).map(|i| height(place(i) - HALF)).collect();
        let at = |x: i32, y: i32| all[(y * SIDE + x) as usize];

        let low = all.iter().copied().fold(f32::MAX, f32::min);
        let high = all.iter().copied().fold(f32::MIN, f32::max);
        assert!(high - low >= 200.0, "from {low} m to {high} m");

        // The rise over the 2 m of a square. 45° is the most, and is there in each square
        // kilometre, wherever that is cut out: in each of 32 × 32 blocks of 256 m.
        const BLOCK: i32 = 128;
        let blocks = (HALF * 2 / BLOCK) as usize;
        let mut is_steep = vec![false; blocks * blocks];
        for i in 0..(HALF * 2).pow(2) {
            let (x, y) = (i % (HALF * 2), i / (HALF * 2));
            for half in 0..2 {
                let [a, b, c] = corners(half).map(|(dx, dy)| at(x + dx as i32, y + dy as i32));
                // The two that lie beside the corner with the right angle.
                let steepness = (c - a).powi(2) + (c - b).powi(2);
                assert!(steepness <= 4.0, "{steepness} at {x}, {y}");
                let block = (y / BLOCK) as usize * blocks + (x / BLOCK) as usize;
                is_steep[block] |= steepness == 4.0;
            }
        }
        let steep = is_steep.iter().filter(|it| **it).count();
        println!(
            "{low} to {high} m, 45 degrees in {steep} of {} blocks",
            is_steep.len()
        );
        // A square of 1,000 m holds 2 × 2 whole blocks at the least.
        for y in 0..blocks - 1 {
            for x in 0..blocks - 1 {
                let found = [0, 1, blocks, blocks + 1].map(|i| is_steep[y * blocks + x + i]);
                assert!(found.contains(&true), "none is steep around block {x}, {y}");
            }
        }

        // Every fourth height alone, cut into triangles in the same way: the largest
        // difference is at one of the heights that were left out.
        let mut worst = 0.0f32;
        for i in 0..SIDE * SIDE {
            let IVec2 { x, y } = place(i);
            // On the last edge the triangles beyond it count nothing.
            let far = |it: IVec2| Some(at((it.x * 4).min(SIDE - 1), (it.y * 4).min(SIDE - 1)));
            let under = Vec2::new(x as f32, y as f32) / 4.0 * SPACING;
            let coarse = ground_under(under, far).expect("in the world");
            worst = worst.max((coarse - at(x, y)).abs());
        }
        println!("8 m apart: {worst} m off at most");
        assert!(worst <= 0.27, "{worst} m");
    }
}
