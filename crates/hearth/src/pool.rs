//! What the GPU gets of a cell, and which cells get fewer probes when there is no room for all.

use crate::{Apart, Open, Probes, Seen, Sites, BLOCK, CELL, DIRECTIONS};
use glam::{IVec2, IVec3, Vec2};

/// A cell's probes as `hearth.glsl` reads them. Another one is made when anything in it changes:
/// who has an older one knows it by that.
#[derive(Clone, Debug, PartialEq)]
pub struct Packed {
    pub cell: IVec2,
    /// In blocks.
    pub lowest: i32,
    pub layers: u32,
    /// For each block, x first and z last, where its record is in these words, or 0, and then
    /// the records. The first word of each record is the number of its first probe in the cell.
    pub words: Vec<u32>,
    /// Of each probe, from the corner of the cell.
    pub places: Vec<IVec3>,
    /// As [`Probes::seen`], with [`Probes::seen_by`] over the colour.
    pub seen: Vec<[Seen; DIRECTIONS]>,
}

impl Packed {
    /// `all` gives the places of a cell's probes, and has those that `seen_by` was made with.
    pub fn new<'a>(
        probes: &'a Probes,
        open: &Open,
        seen_by: &[[u8; DIRECTIONS]],
        all: impl Fn(IVec2) -> Option<&'a Sites>,
    ) -> Self {
        let mut seen = probes.seen.clone();
        for (seen, by) in seen.iter_mut().zip(seen_by) {
            for (seen, by) in seen.iter_mut().zip(by) {
                seen[1] |= u32::from(*by) << 24;
            }
        }
        let (lowest, layers) = probes.sites.heights();
        Self {
            cell: probes.cell,
            lowest,
            layers,
            words: probes.sites.pack(open, |beside| all(probes.cell + beside)),
            places: probes.sites.places().to_vec(),
            seen,
        }
    }

    /// Where the records start in the words.
    pub fn records(&self) -> usize {
        (self.layers * (CELL / BLOCK).pow(2) as u32) as usize
    }
}

/// For each cell how far apart its probes are, as [`Apart::of`] has it, or farther where that
/// is more than `most` in all: the cell farthest from the camera gives first. `count` says how many a cell, by its place in the list, has then.
///
/// None has no probes as long as all have room with 4 m, which are some 400 cells of the flight in
/// a pool of 262,144. A streamed world has 49. In a larger scene without one the farthest have
/// the light of the sky alone, as what is not loaded has.
pub fn share_out(
    cells: &[IVec2],
    camera: Vec2,
    most: usize,
    mut count: impl FnMut(usize, Apart) -> usize,
) -> Vec<Option<Apart>> {
    let mut apart: Vec<_> = cells.iter().map(|it| Apart::of(*it, camera)).collect();
    let mut counts: Vec<_> = (0..cells.len()).map(|i| count(i, apart[i])).collect();
    let mut sum: usize = counts.iter().sum();
    let mut farthest: Vec<usize> = (0..cells.len()).collect();
    farthest.sort_by(|a, b| {
        let away = |i: usize| {
            let middle = (cells[i].as_vec2() + 0.5) * CELL as f32;
            middle.distance_squared(camera)
        };
        let key = |i: usize| cells[i].to_array();
        away(*b).total_cmp(&away(*a)).then(key(*a).cmp(&key(*b)))
    });
    for &i in &farthest {
        for wider in [Apart::Two, Apart::Four] {
            if sum > most && apart[i] < wider {
                apart[i] = wider;
                let before = std::mem::replace(&mut counts[i], count(i, wider));
                sum = sum - before + counts[i];
            }
        }
    }
    let mut shares: Vec<_> = apart.into_iter().map(Some).collect();
    for i in farthest {
        if sum > most {
            shares[i] = None;
            sum -= counts[i];
        }
    }
    shares
}
