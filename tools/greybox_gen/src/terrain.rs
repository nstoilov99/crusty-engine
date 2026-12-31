//! The heights of the sectors. Each is that of its place on the grid of the whole world, so
//! two sectors have the same along the edge between them.

use std::collections::BTreeSet;

use game_shared::terrain::{sector_of, Sector, SCULPTED, SECTOR_HEIGHTS};
use glam::IVec2;

use crate::height::height_at;
use crate::params::{MAX_CELL, MIN_CELL};

/// The floor of the scenes that the editor makes, too.
const MATERIAL: &str = "materials/floor.material";

/// Those that have the world's cells, row by row.
pub fn sectors() -> Vec<IVec2> {
    let places: BTreeSet<i32> = (MIN_CELL..MAX_CELL)
        .map(|cell| sector_of(IVec2::splat(cell)).x)
        .collect();
    let rows = places
        .iter()
        .flat_map(|&y| places.iter().map(move |&x| (x, y)));
    rows.map(IVec2::from).collect()
}

/// Content-relative.
pub fn sector_path(at: IVec2) -> String {
    format!("terrain/greybox/{}_{}.heights", at.x, at.y)
}

/// Of the file that is there once somebody has changed the heights by hand.
pub fn sculpted_path() -> String {
    format!("terrain/greybox/{SCULPTED}")
}

pub fn sector(at: IVec2) -> Sector {
    let from = at * (SECTOR_HEIGHTS as i32 - 1);
    Sector::new(MATERIAL, |x, y| height_at(from.x + x, from.y + y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::terrain::Terrain;

    #[test]
    fn the_sectors_agree_and_have_every_cell() {
        let mut terrain = Terrain::default();
        for at in sectors() {
            terrain.insert(at, sector(at));
        }
        assert_eq!(sectors().len(), 4);
        assert_eq!(terrain.check_edges(), Ok(()));
        for (x, y) in [(MIN_CELL, MIN_CELL), (0, -1), (MAX_CELL - 1, MAX_CELL - 1)] {
            let cell = terrain.cell(IVec2::new(x, y)).expect("in a sector");
            assert_eq!(cell[0], height_at(x * 32, y * 32));
        }
    }
}
