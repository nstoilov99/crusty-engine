//! Whether all that a large world has near the camera is in use, by what a frame draws and
//! not by what the streamer believes.

use game_shared::collision::ChunkStore;
use game_shared::world_grid;
use glam::{IVec2, Vec3};
use serde::Serialize;

use super::streamer::LoadedWorld;

/// How many cells around that of the camera have to be there: 5 × 5 with it.
pub const DETAIL_RADIUS: i32 = 2;

/// A cell whose ground a frame draws.
#[derive(Clone, Copy, Debug)]
pub struct DrawnCell {
    pub cell: IVec2,
    /// With all textures of its material.
    pub has_textures: bool,
}

/// What of a cell near the camera is not in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Missing {
    pub cell: [i32; 2],
    pub ground: bool,
    pub textures: bool,
    pub collision: bool,
}

/// The cells within [`DETAIL_RADIUS`] that lack something, row by row. Those behind the
/// camera count, and those that the world does not have do not.
pub fn missing(
    camera: Vec3,
    world: &LoadedWorld,
    drawn: &[DrawnCell],
    collision: &ChunkStore,
) -> Vec<Missing> {
    let middle = world_grid::chunk_coord(camera);
    let row = -DETAIL_RADIUS..=DETAIL_RADIUS;
    let around = row
        .clone()
        .flat_map(|y| row.clone().map(move |x| IVec2::new(x, y)));
    let cells = around
        .map(|at| middle + at)
        .filter(|cell| world.cell(*cell).is_some());
    let states = cells.map(|cell| {
        let drawn = drawn.iter().find(|drawn| drawn.cell == cell);
        Missing {
            cell: cell.into(),
            ground: drawn.is_none(),
            textures: !drawn.is_some_and(|drawn| drawn.has_textures),
            collision: !collision.contains(cell),
        }
    });
    states
        .filter(|state| state.ground || state.textures || state.collision)
        .collect()
}
