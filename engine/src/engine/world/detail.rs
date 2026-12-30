//! Whether all that a large world has near the camera is in use, by what a frame draws and
//! not by what the streamer believes.

use game_shared::collision::ChunkStore;
use game_shared::world_grid;
use glam::{IVec2, Vec3};
use serde::Serialize;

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

/// The cells within [`DETAIL_RADIUS`] that lack something, row by row. All of them count:
/// those behind the camera, and those that the world does not have, for the path that this is
/// for ([`flight`](super::flight)) stays away from its edges.
pub fn missing(camera: Vec3, drawn: &[DrawnCell], collision: &ChunkStore) -> Vec<Missing> {
    let middle = world_grid::chunk_coord(camera);
    let row = -DETAIL_RADIUS..=DETAIL_RADIUS;
    let around = row
        .clone()
        .flat_map(|y| row.clone().map(move |x| IVec2::new(x, y)));
    let states = around.map(|at| middle + at).map(|cell| {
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
        let cells = || (-2..=2).flat_map(|y| (-2..=2).map(move |x| IVec2::new(x, y)));
        let camera = Vec3::new(10.0, 10.0, 5.0);
        let mut drawn: Vec<_> = cells()
            .map(|cell| DrawnCell {
                cell,
                has_textures: true,
            })
            .collect();
        let collision = with_collision(cells());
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

        // One row farther on, five new ones come in.
        let next = camera + Vec3::X * 64.0;
        assert_eq!(missing(next, &drawn, &collision).len(), 5 + 2);
        assert_eq!(missing(camera, &[], &ChunkStore::new()).len(), 25);
    }
}
