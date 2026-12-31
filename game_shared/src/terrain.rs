//! The ground of a streamed world, as heights: one file for each sector of 4 × 4 cells
//! (ADR 0007). The cook makes the collision of the cells from them, and the client their
//! meshes, so both have the same triangles.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glam::{DVec2, DVec3, IVec2, Vec2};

use crate::collision::heights::{ground_under, HEIGHTS, SPACING, SQUARES};
use crate::world_manifest::SectorEntry;

/// The cells along one side of a sector.
pub const SECTOR_CELLS: i32 = 4;
/// The squares along one side of a sector.
pub const SECTOR_SQUARES: i32 = SECTOR_CELLS * SQUARES as i32;
/// The heights along one side of a sector, those of both edges included: sectors that lie
/// side by side repeat the ones of the edge between them.
pub const SECTOR_HEIGHTS: usize = SECTOR_SQUARES as usize + 1;

const MAGIC: [u8; 4] = *b"RHGT";
/// What a sector gets beside its heights comes with a version of its own.
const VERSION: u32 = 1;

/// In meters, up and down. More is a mistake, and far more has no normal and no middle.
pub const HIGHEST: f32 = 16_384.0;

/// An empty file of this name beside the heights says that somebody has changed them by hand.
/// Then no generator writes over them.
pub const SCULPTED: &str = "sculpted";

/// The heights of a cell, both edges included: row by row, X first.
pub type CellHeights = Box<[f32; HEIGHTS * HEIGHTS]>;

/// The sector that a cell is in.
pub fn sector_of(cell: IVec2) -> IVec2 {
    cell.div_euclid(IVec2::splat(SECTOR_CELLS))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sector {
    /// The path of the material that all of it is drawn with. Empty for none.
    material: String,
    /// [`SECTOR_HEIGHTS`] rows of as many, X first. Zero has two forms, and here only the
    /// common one: two sectors that share a height have the same bits.
    heights: Vec<f32>,
}

impl Sector {
    /// `height` gives the one at a place in the sector, from 0 to 128 each way.
    pub fn new(material: &str, mut height: impl FnMut(i32, i32) -> f32) -> Self {
        let row = 0..=SECTOR_SQUARES;
        let places = row.clone().flat_map(|y| row.clone().map(move |x| (x, y)));
        Self {
            material: material.to_string(),
            heights: places.map(|(x, y)| height(x, y) + 0.0).collect(),
        }
    }

    pub fn material(&self) -> &str {
        &self.material
    }

    pub fn with_material(mut self, material: &str) -> Self {
        self.material = material.to_string();
        self
    }

    /// [`SECTOR_HEIGHTS`] rows of as many, X first.
    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    /// Little-endian: `RHGT`, the version, how many bytes the path of the material has,
    /// that path, and the heights.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + self.material.len() + self.heights.len() * 4);
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(&(self.material.len() as u32).to_le_bytes());
        out.extend_from_slice(self.material.as_bytes());
        let heights = self.heights.iter();
        out.extend(heights.flat_map(|height| height.to_le_bytes()));
        out
    }

    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        const SHORT: &str = "it ends too early";
        let number = |bytes: &[u8; 4]| u32::from_le_bytes(*bytes);
        let (magic, rest) = bytes.split_first_chunk::<4>().ok_or(SHORT)?;
        if *magic != MAGIC {
            return Err("it is no file of heights".into());
        }
        let (version, rest) = rest.split_first_chunk().ok_or(SHORT)?;
        if number(version) != VERSION {
            let version = number(version);
            return Err(format!("version {version} is not {VERSION}"));
        }
        let (length, rest) = rest.split_first_chunk().ok_or(SHORT)?;
        let (material, rest) = rest
            .split_at_checked(number(length) as usize)
            .ok_or(SHORT)?;
        let material = std::str::from_utf8(material).map_err(|e| format!("its material: {e}"))?;
        let (heights, left) = rest.as_chunks::<4>();
        if heights.len() != SECTOR_HEIGHTS * SECTOR_HEIGHTS || !left.is_empty() {
            let (count, wanted) = (rest.len(), SECTOR_HEIGHTS * SECTOR_HEIGHTS * 4);
            return Err(format!("{count} bytes of heights and not {wanted}"));
        }
        let heights = heights.iter().map(|it| f32::from_le_bytes(*it) + 0.0);
        let heights: Vec<f32> = heights.collect();
        let is_good = |height: &f32| height.abs() <= HIGHEST;
        if let Some(at) = heights.iter().position(|height| !is_good(height)) {
            let (x, y, height) = (at % SECTOR_HEIGHTS, at / SECTOR_HEIGHTS, heights[at]);
            return Err(format!(
                "the height at {x}, {y} is {height} and not from -{HIGHEST} to {HIGHEST}"
            ));
        }
        Ok(Self {
            material: material.to_string(),
            heights,
        })
    }

    /// At a place in the sector, from 0 to 128 each way.
    pub fn height(&self, at: IVec2) -> f32 {
        self.heights[Self::index(at)]
    }

    fn index(at: IVec2) -> usize {
        at.y as usize * SECTOR_HEIGHTS + at.x as usize
    }
}

/// All sectors of a world. A place on its grid is a whole number each way, one for each
/// [`SPACING`](crate::collision::heights::SPACING), from the origin of the world.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Terrain {
    /// By row and column. A copy of the world shares them until one of the two changes.
    sectors: BTreeMap<(i32, i32), Arc<Sector>>,
}

impl Terrain {
    /// The sectors that a manifest lists, as `read` gives their files, and why others are
    /// not there.
    pub fn read(
        sectors: &[SectorEntry],
        mut read: impl FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> (Self, Vec<String>) {
        let (mut terrain, mut missing) = (Self::default(), Vec::new());
        for SectorEntry { coord, heights, .. } in sectors {
            let sector = read(heights)
                .and_then(|bytes| Sector::read(&bytes).map_err(|e| format!("{heights}: {e}")));
            match sector {
                Ok(sector) => terrain.insert((*coord).into(), sector),
                Err(e) => missing.push(e),
            }
        }
        (terrain, missing)
    }

    pub fn insert(&mut self, at: IVec2, sector: Sector) {
        self.sectors.insert((at.y, at.x), Arc::new(sector));
    }

    pub fn remove(&mut self, at: IVec2) {
        self.sectors.remove(&(at.y, at.x));
    }

    pub fn sector(&self, at: IVec2) -> Option<&Sector> {
        self.sectors.get(&(at.y, at.x)).map(Arc::as_ref)
    }

    /// All that are there, row by row.
    pub fn sectors(&self) -> impl Iterator<Item = (IVec2, &Sector)> {
        let all = self.sectors.iter();
        all.map(|(&(y, x), sector)| (IVec2::new(x, y), sector.as_ref()))
    }

    /// The height at a place on the grid, from whichever sector has it.
    pub fn height(&self, at: IVec2) -> Option<f32> {
        self.heights(at).next()
    }

    /// That of each sector that has the place.
    fn heights(&self, at: IVec2) -> impl Iterator<Item = f32> + '_ {
        holders(at, SECTOR_SQUARES).filter_map(|(sector, place)| {
            let found = self.sector(sector)?;
            Some(found.height(place))
        })
    }

    /// How high the ground is at a place in metres.
    pub fn ground_at(&self, place: Vec2) -> Option<f32> {
        ground_under(place, |at| self.height(at))
    }

    /// Where a line that comes from above goes into the ground, both in metres.
    pub fn first_hit(&self, from: DVec3, to: DVec3) -> Option<DVec3> {
        let way = to - from;
        let size = f64::from(SPACING);
        // The ground is flat between the edges of its triangles: rows, columns and diagonals.
        let across = [DVec2::X, DVec2::Y, DVec2::ONE].map(|edges| {
            let (start, speed) = (from.truncate().dot(edges), way.truncate().dot(edges));
            let first = match speed > 0.0 {
                true => (start / size).floor() + 1.0,
                false => (start / size).ceil() - 1.0,
            };
            // The parts of the way at which it comes over the next one, and over each after it.
            ((first * size - start) / speed, size / speed.abs())
        });
        let mut next = across.map(|(first, _)| if first.is_finite() { first } else { 2.0 });
        let above = |part: f64| {
            let at = from + way * part;
            let ground = self.ground_at(at.truncate().as_vec2())?;
            Some(at.z - f64::from(ground))
        };
        let (mut last, mut before) = (0.0, None);
        let mut part = 0.0;
        loop {
            let now = above(part);
            // At the edge of the world an end can belong to the square beside it.
            let ends = before.zip(now).or_else(|| {
                let third = (part - last) / 3.0;
                let (one, two) = (above(last + third)?, above(part - third)?);
                Some((2.0 * one - two, 2.0 * two - one))
            });
            if let Some((over, under)) = ends.filter(|(over, under)| *over >= 0.0 && *under < 0.0) {
                let part = last + (part - last) * over / (over - under);
                return Some(from + way * part);
            }
            (last, before) = (part, now);
            if part >= 1.0 {
                return None;
            }
            part = next.into_iter().fold(1.0, f64::min);
            for (next, (_, step)) in next.iter_mut().zip(across) {
                if *next <= part {
                    *next += step;
                }
            }
        }
    }

    /// In every sector that has the place, so that no crack comes of it. A height that no
    /// file can have is a mistake of the caller.
    pub fn set(&mut self, at: IVec2, height: f32) {
        debug_assert!(height.abs() <= HIGHEST, "{height} at {at}");
        for (sector, place) in holders(at, SECTOR_SQUARES) {
            if let Some(sector) = self.sectors.get_mut(&(sector.y, sector.x)) {
                // Whoever shares the sector goes on doing so if nothing changes.
                if sector.height(place) != height {
                    Arc::make_mut(sector).heights[Sector::index(place)] = height + 0.0;
                }
            }
        }
    }

    /// The sectors that are not those of `before`. Some may have the same heights.
    pub fn sectors_since<'a>(
        &'a self,
        before: &'a Self,
    ) -> impl Iterator<Item = (IVec2, &'a Sector)> {
        let new = self.sectors.iter().filter(|(at, sector)| {
            let old = before.sectors.get(at);
            !old.is_some_and(|old| Arc::ptr_eq(old, sector))
        });
        new.map(|(&(y, x), sector)| (IVec2::new(x, y), sector.as_ref()))
    }

    /// The same without those that have the same heights and material.
    pub fn others_than<'a>(
        &'a self,
        before: &'a Self,
    ) -> impl Iterator<Item = (IVec2, &'a Sector)> {
        let new = self.sectors_since(before);
        new.filter(|(at, sector)| before.sector(*at) != Some(sector))
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.sectors.len() == other.sectors.len() && self.others_than(other).next().is_none()
    }

    /// Has the sectors that are the same in `other` together with it, as a copy of it would.
    pub fn share(&mut self, other: &Self) {
        for (at, sector) in &mut self.sectors {
            let own = |it: &&Arc<Sector>| !Arc::ptr_eq(it, sector) && *it == sector;
            if let Some(same) = other.sectors.get(at).filter(own) {
                *sector = same.clone();
            }
        }
    }

    /// The same sectors with the heights that those have in `other`, as far as it has them.
    pub fn with_heights_of(&self, other: &Self) -> Self {
        let with = |at, own: &Arc<Sector>| match other.sectors.get(at) {
            None => own.clone(),
            Some(new) if new.material == own.material => new.clone(),
            Some(new) => Arc::new(Sector::clone(new).with_material(&own.material)),
        };
        let sectors = self.sectors.iter().map(|(at, own)| (*at, with(at, own)));
        Self {
            sectors: sectors.collect(),
        }
    }

    /// What is another height than in `before`, which has the same sectors.
    pub fn changes_since(&self, before: &Self) -> HeightChange {
        let mut places = Vec::new();
        for (sector_at, sector) in self.sectors_since(before) {
            let Some(old) = before.sector(sector_at) else {
                continue;
            };
            let from = sector_at * SECTOR_SQUARES;
            for (i, (old, new)) in old.heights.iter().zip(&sector.heights).enumerate() {
                if old != new {
                    let at = IVec2::new((i % SECTOR_HEIGHTS) as i32, (i / SECTOR_HEIGHTS) as i32);
                    places.push((from + at, (*old, *new)));
                }
            }
        }
        // Sectors that share a place have the same height there.
        places.sort_by_key(|(at, _)| (at.y, at.x));
        places.dedup_by_key(|(at, _)| *at);
        HeightChange(places)
    }

    /// The heights of a cell, if its sector is there.
    pub fn cell(&self, cell: IVec2) -> Option<CellHeights> {
        let sector = self.sector(sector_of(cell))?;
        let from = cell.rem_euclid(IVec2::splat(SECTOR_CELLS)) * SQUARES as i32;
        let mut heights = Box::new([0.0; HEIGHTS * HEIGHTS]);
        for (i, height) in heights.iter_mut().enumerate() {
            let at = IVec2::new((i % HEIGHTS) as i32, (i / HEIGHTS) as i32);
            *height = sector.height(from + at);
        }
        Some(heights)
    }

    /// An error if two sectors have another height at a place that both have: there would be
    /// a crack in the ground, or a step that nobody sees.
    pub fn check_edges(&self) -> Result<(), String> {
        let sectors = self.sectors().map(|(at, _)| at);
        let height = |sector, place| self.sector(sector).map(|it| it.height(place));
        match differing_edge(sectors, SECTOR_SQUARES, height) {
            None => Ok(()),
            Some(it) => Err(format!(
                "sector {} is {} m high at {} of the grid, and sector {} {} m",
                it.sector, it.here, it.at, it.other, it.there
            )),
        }
    }
}

/// A place that two sectors have, each with something else.
pub(crate) struct Differing<T> {
    pub sector: IVec2,
    pub here: T,
    pub other: IVec2,
    pub there: T,
    /// On the grid of the world.
    pub at: IVec2,
}

/// The first of these sectors, each `size` places long, that has something else on an edge than
/// one beside it. `value` gives what a sector has at a place in it, and `None` if it is not there.
pub(crate) fn differing_edge<T: PartialEq>(
    sectors: impl IntoIterator<Item = IVec2>,
    size: i32,
    value: impl Fn(IVec2, IVec2) -> Option<T>,
) -> Option<Differing<T>> {
    for sector in sectors {
        // Those that lie diagonally share a corner, also where the two others are missing.
        for step in [(1, 0), (0, 1), (1, 1), (-1, 1)].map(IVec2::from) {
            let other = sector + step;
            let last = if step.x == 0 || step.y == 0 { size } else { 0 };
            for i in 0..=last {
                // Where the edge is in each of the two.
                let place = |step: i32| match step {
                    0 => (i, i),
                    1 => (size, 0),
                    _ => (0, size),
                };
                let ((x, other_x), (y, other_y)) = (place(step.x), place(step.y));
                let Some(there) = value(other, IVec2::new(other_x, other_y)) else {
                    break;
                };
                let here = value(sector, IVec2::new(x, y))?;
                if here != there {
                    let at = sector * size + IVec2::new(x, y);
                    return Some(Differing {
                        sector,
                        here,
                        other,
                        there,
                        at,
                    });
                }
            }
        }
    }
    None
}

/// Of squares of ground that are `size` places long and begin at a multiple of it: those that
/// have this place, and where it is in each. On an edge, the ones before it have it too.
pub(crate) fn holders(at: IVec2, size: i32) -> impl Iterator<Item = (IVec2, IVec2)> {
    let own = at.div_euclid(IVec2::splat(size));
    let before = |place: i32| i32::from(place.rem_euclid(size) == 0);
    let (x, y) = (before(at.x), before(at.y));
    let all = (0..=y).flat_map(move |y| (0..=x).map(move |x| own - IVec2::new(x, y)));
    all.map(move |it| (it, at - it * size))
}

/// Heights that became others: a stroke of the brush, to undo it and to do it again.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct HeightChange(
    /// Row by row, each place of the grid with its height before and after.
    Vec<(IVec2, (f32, f32))>,
);

impl HeightChange {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn places(&self) -> impl Iterator<Item = IVec2> + '_ {
        self.0.iter().map(|(at, _)| *at)
    }

    /// Leaves out the places that something else has changed since, and says whether there
    /// was none.
    pub fn apply(&self, terrain: &mut Terrain) -> bool {
        self.set(terrain, |(_, new)| new)
    }

    /// The same.
    pub fn revert(&self, terrain: &mut Terrain) -> bool {
        self.set(terrain, |(old, _)| old)
    }

    fn set(&self, terrain: &mut Terrain, wanted: impl Fn((f32, f32)) -> f32) -> bool {
        let mut is_all = true;
        for (at, both) in &self.0 {
            // Another program can have changed one of the sectors that share a height.
            let is_known = |height: f32| height == both.0 || height == both.1;
            let is_there = terrain.height(*at).is_some();
            match is_there && terrain.heights(*at).all(is_known) {
                true => terrain.set(*at, wanted(*both)),
                false => is_all = false,
            }
        }
        is_all
    }

    /// The cells of these sectors that have one of the places, row by row: those whose
    /// collision changes.
    pub fn cells(&self, terrain: &Terrain) -> Vec<IVec2> {
        let cells = self.places().flat_map(|at| holders(at, SQUARES as i32));
        let cells: BTreeSet<_> = cells.map(|(cell, _)| (cell.y, cell.x)).collect();
        let cells = cells.into_iter().map(|(y, x)| IVec2::new(x, y));
        cells
            .filter(|cell| terrain.sector(sector_of(*cell)).is_some())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn height_at(x: i32, y: i32) -> f32 {
        (x * 3 - y * 7) as f32 * 0.1
    }

    fn sector(at: IVec2) -> Sector {
        let from = at * SECTOR_SQUARES;
        Sector::new("a.material", |x, y| height_at(from.x + x, from.y + y))
    }

    fn terrain(sectors: &[(i32, i32)]) -> Terrain {
        let mut terrain = Terrain::default();
        for at in sectors.iter().copied().map(IVec2::from) {
            terrain.insert(at, sector(at));
        }
        terrain
    }

    #[test]
    fn an_undo_looks_at_each_sector_that_has_the_height() {
        let before = terrain(&[(0, 0), (1, 0)]);
        let mut after = before.clone();
        let edge = IVec2::new(SECTOR_SQUARES, 5);
        after.set(edge, 900.0);
        let change = after.changes_since(&before);
        let mut other = after.clone();
        // Another program wrote one of the two.
        let first = Sector::new("a.material", |_, _| 7.0);
        other.insert(IVec2::ZERO, first.clone());
        assert!(!change.revert(&mut other));
        assert_eq!(other.sector(IVec2::ZERO), Some(&first));
        assert!(change.revert(&mut after));
        assert!(after.is_same(&before));
    }

    #[test]
    fn heights_are_taken_for_the_same_sectors_with_their_materials() {
        let own = terrain(&[(0, 0), (1, 0)]);
        let mut other = Terrain::default();
        for at in [IVec2::ZERO, IVec2::Y] {
            other.insert(at, Sector::new("b.material", |_, _| 7.0));
        }
        let taken = own.with_heights_of(&other);
        let first = Sector::new("a.material", |_, _| 7.0);
        assert_eq!(taken.sector(IVec2::ZERO), Some(&first));
        assert_eq!(taken.sector(IVec2::X), own.sector(IVec2::X));
        assert_eq!(taken.sectors().count(), 2);
    }

    #[test]
    fn a_line_from_above_goes_into_the_ground_where_it_is() {
        // Hills of 10 m, over the edge of two sectors.
        let hills = |x: i32, y: i32| ((x * 7 + y * 3).rem_euclid(11)) as f32;
        let mut ground = Terrain::default();
        for at in [IVec2::NEG_X, IVec2::ZERO] {
            let from = at * SECTOR_SQUARES;
            ground.insert(at, Sector::new("", |x, y| hills(from.x + x, from.y + y)));
        }
        let eyes = [(-200.3, 7.1, 60.0), (90.0, 90.0, 12.0), (0.0, 128.0, 300.0)];
        let towards = [(130.7, 33.3), (-155.0, 201.5), (90.0, 90.0), (0.0, 128.0)];
        for from in eyes.map(DVec3::from) {
            for to in towards.map(DVec2::from) {
                let to = to.extend(-20.0);
                let hit = ground.first_hit(from, to).expect("it is above all of it");
                let above = |at: DVec3| {
                    at.z - f64::from(ground.ground_at(at.truncate().as_vec2()).expect("there"))
                };
                assert!(above(hit).abs() < 1e-3, "{from} to {to}: {hit}");
                // Nothing was in its way.
                for i in 0..2_000 {
                    let at = from.lerp(hit, f64::from(i) / 2_000.0);
                    assert!(above(at) > -1e-3, "{from} to {to}: {at}");
                }
            }
        }
        // To the sky, too short, and beside the world.
        let from = DVec3::new(10.0, 10.0, 50.0);
        for to in [(10.0, 10.0, 90.0), (10.0, 10.0, 20.0), (10.0, -900.0, 40.0)] {
            assert_eq!(ground.first_hit(from, to.into()), None);
        }
        assert_eq!(ground.first_hit(from, from), None);
        // In the last triangles before its edges.
        let mut one = Terrain::default();
        one.insert(IVec2::ZERO, Sector::new("", |_, _| 0.0));
        for (from, to, x) in [
            ((254.0, 1.0, 1.5), (258.0, 1.0, -2.5), 255.5),
            ((2.0, 1.0, 1.5), (-2.0, 1.0, -2.5), 0.5),
            ((-2.0, 1.0, 2.5), (2.0, 1.0, -1.5), 0.5),
            ((258.0, 1.0, 2.5), (254.0, 1.0, -1.5), 255.5),
        ] {
            let hit = one.first_hit(from.into(), to.into());
            let is_there = |hit: DVec3| hit.distance(DVec3::new(x, 1.0, 0.0)) < 1e-6;
            assert!(hit.is_some_and(is_there), "{from:?} to {to:?}: {hit:?}");
        }
        // Over its last corner, where both ends of the way in the triangle are on an edge.
        let corner = one.first_hit((254.0, 257.0, 1.5).into(), (257.0, 254.0, -1.5).into());
        let is_there = |hit: DVec3| hit.distance(DVec3::new(255.5, 255.5, 0.0)) < 1e-6;
        assert!(corner.is_some_and(is_there), "{corner:?}");
        // From outside of it.
        assert!(ground
            .first_hit(DVec3::new(-900.0, 50.0, 200.0), DVec3::new(0.0, 50.0, -5.0))
            .is_some());
    }

    #[test]
    fn a_sector_reads_as_it_was_written() {
        let bytes = sector(IVec2::NEG_ONE).to_bytes();
        let read = Sector::read(&bytes).expect("a sector");
        assert_eq!(read, sector(IVec2::NEG_ONE));
        assert_eq!(read.material(), "a.material");
        for end in [0, 3, 7, 11, 15, bytes.len() - 1] {
            assert!(Sector::read(&bytes[..end]).is_err(), "{end}");
        }
        assert!(Sector::read(&[&bytes[..], &[0; 4]].concat()).is_err());
        let other = |at: usize, with: [u8; 4]| {
            let mut other = bytes.clone();
            other[at..at + 4].copy_from_slice(&with);
            Sector::read(&other).expect_err("broken")
        };
        assert!(other(0, *b"RCOL").contains("no file of heights"));
        assert!(other(4, [2, 0, 0, 0]).contains("version 2"));
        assert!(other(8, [255; 4]).contains("too early"));
        assert!(other(12, [255; 4]).contains("material"));
        let nan = other(bytes.len() - 4, f32::NAN.to_le_bytes());
        assert!(nan.contains("at 128, 128"), "{nan}");
        let high = other(bytes.len() - 4, 20_000_f32.to_le_bytes());
        assert!(high.contains("at 128, 128"), "{high}");
    }

    #[test]
    fn a_cell_has_the_heights_of_its_place() {
        let terrain = terrain(&[(-1, -1), (0, 0)]);
        for cell in [(-4, -4), (-1, -3), (0, 0), (2, 3)].map(IVec2::from) {
            let heights = terrain.cell(cell).expect("its sector is there");
            let from = cell * SQUARES as i32;
            for (i, height) in heights.iter().enumerate() {
                let (x, y) = ((i % HEIGHTS) as i32, (i / HEIGHTS) as i32);
                assert_eq!(*height, height_at(from.x + x, from.y + y), "{cell} {x} {y}");
            }
        }
        for cell in [(0, -1), (4, 0), (-5, -1)].map(IVec2::from) {
            assert!(terrain.cell(cell).is_none(), "{cell}");
        }
    }

    #[test]
    fn a_height_on_an_edge_is_there_with_either_sector() {
        let terrain = terrain(&[(0, 0), (1, 1)]);
        let height = |x, y| terrain.height(IVec2::new(x, y));
        let edges = [
            (0, 0),
            (128, 5),
            (128, 128),
            (5, 128),
            (256, 256),
            (130, 128),
        ];
        for (x, y) in edges {
            assert_eq!(height(x, y), Some(height_at(x, y)), "{x} {y}");
        }
        for (x, y) in [(-1, 0), (129, 5), (5, 129), (257, 200)] {
            assert_eq!(height(x, y), None, "{x} {y}");
        }
    }

    #[test]
    fn worlds_share_the_sectors_that_are_the_same() {
        let read = terrain(&[(0, 0), (1, 0)]);
        let mut own = terrain(&[(0, 0), (1, 0)]);
        assert_eq!(own.sectors_since(&read).count(), 2);
        assert_eq!(own.others_than(&read).count(), 0);
        own.share(&read);
        assert_eq!(own.sectors_since(&read).count(), 0);

        let edge = IVec2::new(128, 5);
        own.set(edge, own.height(edge).expect("there"));
        assert_eq!(own.sectors_since(&read).count(), 0, "it is what it was");
        own.set(IVec2::splat(5), 7.0);
        let others: Vec<_> = own.others_than(&read).map(|(at, _)| at).collect();
        assert_eq!(others, [IVec2::ZERO]);
        own.share(&read);
        assert_eq!(own.height(IVec2::splat(5)), Some(7.0));
    }

    #[test]
    fn sectors_that_disagree_are_found() {
        let all = [(0, 0), (1, 0), (0, 1), (1, 1)];
        assert_eq!(terrain(&all).check_edges(), Ok(()));
        // Which sectors are there, one place in the last, and whether another has it.
        let cases: [(&[_], _, _); 7] = [
            (&[(1, 0), (0, 0)], (128, 40), true),
            (&[(0, 1), (0, 0)], (40, 128), true),
            (&[(0, 0), (1, 1)], (0, 0), true),
            (&[(1, 0), (0, 1)], (128, 0), true),
            (&[(0, 0), (1, 0)], (128, 40), false),
            (&[(0, 0), (1, 0)], (1, 40), false),
            (&all, (0, 0), true),
        ];
        for (sectors, changed, is_shared) in cases {
            let mut terrain = terrain(sectors);
            let last = IVec2::from(sectors[sectors.len() - 1]);
            let from = last * SECTOR_SQUARES;
            let raised = Sector::new("", |x, y| {
                height_at(from.x + x, from.y + y) + f32::from((x, y) == changed)
            });
            terrain.insert(last, raised);
            let checked = terrain.check_edges();
            assert_eq!(checked.is_err(), is_shared, "{sectors:?}: {checked:?}");
        }
    }
}
