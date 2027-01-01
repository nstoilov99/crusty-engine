//! Which cells get fewer probes when there is no room for all.

use crate::{Apart, CELL};
use glam::{IVec2, Vec2};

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
