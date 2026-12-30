//! The ground of a cell: a grid of heights, and the triangles that follow from it.

use glam::IVec2;
use parry3d::bounding_volume::{Aabb, BoundingVolume};
use parry3d::math::Point;
use parry3d::shape::{Shape, Triangle};

use super::format::HeightSection;
use super::{TriangleFlags, TriangleId};
use crate::world_grid::CHUNK_SIZE;

/// The squares along one side of a cell.
pub const SQUARES: usize = 32;
/// The heights along one side of a cell, those of both edges included. Cells that lie side
/// by side repeat the ones of the edge between them, and each square is in one cell.
pub const HEIGHTS: usize = SQUARES + 1;
/// How far apart two heights are, in metres.
pub const SPACING: f32 = CHUNK_SIZE / SQUARES as f32;
/// Of a cell.
pub const TRIANGLES: usize = SQUARES * SQUARES * 2;

/// Which heights a triangle of a cell has, two for each square, row by row. A square is
/// cut from (x + 1, y) to (x, y + 1). The order of the corners matters: a cast can depend on
/// it in its last bit, and it says which side is the front.
pub fn corners(triangle: usize) -> [(usize, usize); 3] {
    let (square, half) = (triangle / 2, triangle % 2);
    let (x, y) = (square % SQUARES, square / SQUARES);
    match half {
        0 => [(x + 1, y), (x, y + 1), (x + 1, y + 1)],
        _ => [(x, y + 1), (x + 1, y), (x, y)],
    }
}

/// The id of a triangle of the ground: the cell, the square in it, and 1 for the half at
/// the square's own corner or 0 for the other, as `greybox_gen` has them. Those of a cell follow each other, row by
/// row. The two highest bits are zero, which no other kind has: 1 is for props and 2
/// for entities. The lowest id wins a tie, so the ground wins it.
pub fn ground_id(cell: IVec2, x: usize, y: usize, half: usize) -> TriangleId {
    debug_assert!(is_in_reach(cell) && x < SQUARES && y < SQUARES && half < 2);
    let place = |at: i32| (at - i32::from(i16::MIN)) as u64;
    let index = (y * SQUARES + x) * 2 + half;
    place(cell.x) << 46 | place(cell.y) << 30 | index as u64
}

/// That of a triangle of an entity, made of a hash.
pub fn entity_id(hash: u64) -> TriangleId {
    2 << 62 | hash >> 2
}

/// Whether [`ground_id`] has room for the place of the cell: 32,768 cells each way, which
/// is about 2,097 km.
pub fn is_in_reach(cell: IVec2) -> bool {
    [cell.x, cell.y].iter().all(|&at| i16::try_from(at).is_ok())
}

pub(super) struct Heights {
    first_id: TriangleId,
    flags: TriangleFlags,
    /// Row by row, X first.
    heights: Box<[f32; HEIGHTS * HEIGHTS]>,
}

impl Heights {
    pub fn new(cell: IVec2, section: HeightSection) -> Self {
        Self {
            first_id: ground_id(cell, 0, 0, 0),
            flags: section.flags,
            heights: section.heights,
        }
    }

    pub fn num_triangles(&self) -> usize {
        TRIANGLES
    }

    pub fn triangle(&self, i: usize) -> Triangle {
        let [a, b, c] = corners(i).map(|(x, y)| {
            let height = self.heights[y * HEIGHTS + x];
            Point::new(x as f32 * SPACING, y as f32 * SPACING, height)
        });
        Triangle::new(a, b, c)
    }

    pub fn local_aabb(&self) -> Aabb {
        let heights = self.heights.iter();
        let (low, high) = heights.fold((f32::MAX, f32::MIN), |(low, high), &height| {
            (low.min(height), high.max(height))
        });
        Aabb::new(
            Point::new(0.0, 0.0, low),
            Point::new(CHUNK_SIZE, CHUNK_SIZE, high),
        )
    }

    /// Calls `f` with each triangle whose own box touches `aabb`: the squares under it by
    /// their place in the grid.
    pub fn for_each_candidate(
        &self,
        aabb: &Aabb,
        mut f: impl FnMut(&Triangle, TriangleId, TriangleFlags),
    ) {
        let squares = |min: f32, max: f32| {
            let first = (min / SPACING - 1.0).ceil().max(0.0);
            let last = (max / SPACING).floor().min(SQUARES as f32 - 1.0);
            first as i32..last as i32 + 1
        };
        // Below the first square `last` is negative, and the range is empty.
        let columns = squares(aabb.mins.x, aabb.maxs.x);
        for y in squares(aabb.mins.y, aabb.maxs.y) {
            for x in columns.clone() {
                for half in 0..2 {
                    let i = (y as usize * SQUARES + x as usize) * 2 + half;
                    let triangle = self.triangle(i);
                    if triangle.compute_local_aabb().intersects(aabb) {
                        f(&triangle, self.first_id + i as u64, self.flags);
                    }
                }
            }
        }
    }

    pub fn heap_bytes(&self) -> usize {
        std::mem::size_of_val(&*self.heights)
    }
}
