//! Whether all that a large world has near the camera is in use, by what a frame draws and
//! not by what the streamer believes.

use super::ground::{cells_of, Piece};
use game_shared::collision::ChunkStore;
use game_shared::terrain::sector_of;
use game_shared::world_grid;
use game_shared::world_manifest::SectorEntry;
use glam::{IVec2, Vec3};
use serde::Serialize;
use std::collections::HashMap;

/// How many cells around that of the camera have to be there: 5 × 5 with it.
pub const DETAIL_RADIUS: i32 = 2;

/// Ground that a frame draws.
#[derive(Clone, Copy, Debug)]
pub struct DrawnGround {
    pub piece: Piece,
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
    /// Those of its sector.
    pub props: bool,
}

/// The cells within [`DETAIL_RADIUS`] that lack something, row by row. All of them count:
/// those behind the camera, and those that the world does not have, for the path that this is
/// for ([`flight`](super::flight)) stays away from its edges. `without_props` has sectors.
pub fn missing(
    camera: Vec3,
    drawn: &[DrawnGround],
    collision: &ChunkStore,
    without_props: &[IVec2],
) -> Vec<Missing> {
    let middle = world_grid::chunk_coord(camera);
    let row = -DETAIL_RADIUS..=DETAIL_RADIUS;
    let around = row
        .clone()
        .flat_map(|y| row.clone().map(move |x| IVec2::new(x, y)));
    let states = around.map(|at| middle + at).map(|cell| {
        let drawn = drawn.iter().find(|drawn| drawn.piece == Piece::Cell(cell));
        Missing {
            cell: cell.into(),
            ground: drawn.is_none(),
            textures: !drawn.is_some_and(|drawn| drawn.has_textures),
            collision: !collision.contains(cell),
            props: without_props.contains(&sector_of(cell)),
        }
    });
    states
        .filter(|it| it.ground || it.textures || it.collision || it.props)
        .collect()
}

/// Those of a world's sectors that a frame does not draw once, with their own mesh or with all of
/// their cells: they have a hole, or the same ground twice.
pub fn uncovered(drawn: &[DrawnGround], sectors: &[SectorEntry]) -> Vec<[i32; 2]> {
    let mut times: HashMap<Piece, usize> = HashMap::new();
    for ground in drawn {
        *times.entry(ground.piece).or_default() += 1;
    }
    let is_covered = |at: IVec2| {
        let drawn = |piece| times.get(&piece).copied().unwrap_or(0);
        let of_cells = match drawn(Piece::Sector(at)) {
            0 => 1,
            1 => 0,
            _ => return false,
        };
        cells_of(at).all(|cell| drawn(Piece::Cell(cell)) == of_cells)
    };
    let all = sectors.iter().map(|sector| sector.coord);
    all.filter(|at| !is_covered((*at).into())).collect()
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
            .map(|cell| DrawnGround {
                piece: Piece::Cell(cell),
                has_textures: true,
            })
            .collect();
        let collision = with_collision(cells());
        assert_eq!(missing(camera, &drawn, &collision, &[]), []);

        let lacks = |cell, [ground, textures, collision]: [bool; 3]| Missing {
            cell,
            ground,
            textures,
            collision,
            props: false,
        };
        drawn[7].has_textures = false;
        let gone = drawn.pop().expect("the last").piece;
        assert_eq!(gone, Piece::Cell(IVec2::new(2, 2)));
        let some = with_collision(cells().filter(|cell| *cell != IVec2::new(-2, -2)));
        let expected = [
            lacks([-2, -2], [false, false, true]),
            lacks([0, -1], [false, true, false]),
            lacks([2, 2], [true, true, false]),
        ];
        assert_eq!(missing(camera, &drawn, &some, &[]), expected);

        // One row farther on, five new ones come in.
        let next = camera + Vec3::X * 64.0;
        assert_eq!(missing(next, &drawn, &collision, &[]).len(), 5 + 2);
        assert_eq!(missing(camera, &[], &ChunkStore::new(), &[]).len(), 25);

        // Three by three cells of the first are near, and none of the other.
        let sectors = [IVec2::ZERO, IVec2::new(5, 0)];
        let lack = missing(camera, &drawn, &collision, &sectors);
        let lack: Vec<_> = lack
            .iter()
            .filter(|it| it.props)
            .map(|it| it.cell)
            .collect();
        let near = (0..3).flat_map(|y| (0..3).map(move |x| [x, y]));
        assert!(near.eq(lack));
    }

    #[test]
    fn a_sector_is_covered_by_itself_or_by_all_of_its_cells() {
        let sectors = [[0, 0], [1, 0]].map(|coord| SectorEntry {
            coord,
            heights: String::new(),
            props: None,
        });
        let ground = |piece| DrawnGround {
            piece,
            has_textures: true,
        };
        let whole = ground(Piece::Sector(IVec2::X));
        let mut drawn: Vec<_> = cells_of(IVec2::ZERO).map(Piece::Cell).map(ground).collect();
        assert_eq!(uncovered(&drawn, &sectors), [[1, 0]]);
        drawn.push(whole);
        assert_eq!(uncovered(&drawn, &sectors), [[0; 2]; 0]);
        drawn.push(ground(Piece::Sector(IVec2::ZERO)));
        assert_eq!(uncovered(&drawn, &sectors), [[0, 0]], "twice");
        drawn.pop();
        drawn.push(ground(Piece::Sector(IVec2::X)));
        assert_eq!(uncovered(&drawn, &sectors), [[1, 0]], "its own mesh twice");
        drawn.pop();
        drawn.push(ground(Piece::Cell(IVec2::ZERO)));
        assert_eq!(uncovered(&drawn, &sectors), [[0, 0]], "a cell twice");
        drawn.pop();
        drawn.remove(3);
        assert_eq!(uncovered(&drawn, &sectors), [[0, 0]], "a hole");
    }
}
