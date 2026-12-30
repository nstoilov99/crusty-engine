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

#[cfg(test)]
mod tests {
    use super::super::streamer::tests::world;
    use super::*;
    use game_shared::collision::format::{write_chunk, ChunkData, TriMeshSection};

    fn with_collision(cells: impl Iterator<Item = IVec2>) -> ChunkStore {
        let mut store = ChunkStore::new();
        for coord in cells {
            let chunk = ChunkData {
                coord,
                local_aabb: ([0.0; 3], [1.0; 3]),
                trimesh: Some(TriMeshSection {
                    vertices: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                    indices: vec![[0, 1, 2]],
                    triangle_ids: vec![1],
                    triangle_flags: vec![0],
                }),
                heights: None,
            };
            let bytes = write_chunk(&chunk, 0).expect("written");
            store.insert_chunk(&bytes).expect("read");
        }
        store
    }

    #[test]
    fn what_a_frame_lacks_is_named_by_its_cell() {
        let world = world(32);
        let cells = || (-2..=2).flat_map(|y| (-2..=2).map(move |x| IVec2::new(x, y)));
        let camera = Vec3::new(10.0, 10.0, 5.0);
        let mut drawn: Vec<_> = cells()
            .map(|cell| DrawnCell {
                cell,
                has_textures: true,
            })
            .collect();
        let collision = with_collision(cells());
        let missing = |camera, drawn: &[DrawnCell], collision: &ChunkStore| {
            super::missing(camera, &world, drawn, collision)
        };
        assert_eq!(missing(camera, &drawn, &collision), []);

        let lacks = |cell, [ground, textures, collision]: [bool; 3]| Missing {
            cell,
            ground,
            textures,
            collision,
        };
        drawn[7].has_textures = false;
        let gone = drawn.pop().expect("the last").cell;
        assert_eq!(gone, IVec2::new(2, 2));
        let some = with_collision(cells().filter(|cell| *cell != IVec2::new(-2, -2)));
        let expected = [
            lacks([-2, -2], [false, false, true]),
            lacks([0, -1], [false, true, false]),
            lacks([2, 2], [true, true, false]),
        ];
        assert_eq!(missing(camera, &drawn, &some), expected);

        // Nothing is asked for beyond the edge of the world, and all of a corner is.
        let corner = Vec3::new(-16.0 * 64.0 + 1.0, -16.0 * 64.0 + 1.0, 0.0);
        assert_eq!(missing(corner, &drawn, &collision).len(), 9);
        assert_eq!(missing(corner * 2.0, &drawn, &collision), []);
    }
}
