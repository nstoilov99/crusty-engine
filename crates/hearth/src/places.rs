//! Where the probes of a cell stand.
//!
//! They stand on whole metres, at the corners of cubes of 1, 2 or 4 m that are filled: small
//! ones around what is built, large ones everywhere over the ground. A large cube lies under
//! the small ones, too, so a wider probe stays where it is when closer ones come.

use crate::scene::{Kind, Near, CELL};
use crate::FAR;
use glam::{IVec2, IVec3, Vec2, Vec3};

/// Blocks have this many places along each side.
pub const BLOCK: i32 = 4;
/// A probe is no closer to a surface than this.
const CLOSE: f32 = 0.02;
/// So much higher than the ground is what closer probes are for, and so far they go above it.
const HIGH: f32 = 1.0;
/// The columns go this far beyond the cell, as what stands there has probes around it, too.
const BEYOND: i32 = 8;
const COLUMNS: i32 = CELL + 2 * BEYOND;
/// The cubes start this far before the cell: the probes on its first sides are theirs, too.
const BEFORE: i32 = BLOCK;

/// Nothing is higher, or lower than the same below zero.
const HIGHEST: f32 = 8192.0;

/// How far apart the closest probes of a cell are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Apart {
    One = 1,
    Two = 2,
    Four = 4,
}

impl Apart {
    /// For a cell, seen from a place in the world.
    pub fn of(cell: IVec2, camera: Vec2) -> Self {
        let from = (cell * CELL).as_vec2();
        let nearest = camera.clamp(from, from + CELL as f32);
        let steps = (cell - (camera / CELL as f32).floor().as_ivec2()).abs();
        if nearest.distance(camera) < 32.0 {
            Self::One
        } else if steps.max_element() <= 2 {
            Self::Two
        } else {
            Self::Four
        }
    }
}

/// A square metre.
#[derive(Clone, Copy)]
struct Column {
    /// The lowest place of the ground.
    ground: f32,
    /// The highest one, or where there is no ground that of all floors.
    high: f32,
    /// The lowest floor of what is built there, if that is lower, and the top of it.
    low: f32,
    top: f32,
}

/// For each square metre in and around a cell how high the ground is, and what is built there.
struct Columns(Vec<Option<Column>>);

impl Columns {
    fn new(near: &Near) -> Self {
        // The lowest and the highest floor of the ground and of all, the lowest one of what is
        // built, and the top of that.
        let none = ([(f32::MAX, f32::MIN); 2], f32::MAX, f32::MIN);
        let mut columns = vec![none; (COLUMNS * COLUMNS) as usize];
        let sides = [-BEYOND as f32, (CELL + BEYOND) as f32].map(Vec2::splat);
        near.beside(sides, |kind, corners| {
            add_heights(corners, |i, low, high, is_floor| {
                let ([ground, all], built, top) = &mut columns[i];
                if is_floor {
                    *all = (all.0.min(low), all.1.max(high));
                    if kind == Kind::Ground {
                        *ground = (ground.0.min(low), ground.1.max(high));
                    }
                }
                if kind == Kind::Built {
                    *built = if is_floor { built.min(low) } else { *built };
                    *top = top.max(high);
                }
            });
        });
        let columns = columns.into_iter().map(|([ground, all], built, top)| {
            // Where there is no ground it is the lowest surface that faces up.
            let (ground, high) = if ground.0 < f32::MAX { ground } else { all };
            let low = built.min(ground);
            (ground < f32::MAX).then_some(Column {
                ground,
                high,
                low,
                top,
            })
        });
        Self(columns.collect())
    }

    fn at(&self, at: IVec2) -> Option<Column> {
        let at = at + BEYOND;
        let is_in = at.cmpge(IVec2::ZERO).all() && at.cmplt(IVec2::splat(COLUMNS)).all();
        is_in
            .then(|| self.0[(at.y * COLUMNS + at.x) as usize])
            .flatten()
    }

    fn ground(&self, at: IVec2) -> Option<i32> {
        self.at(at).map(|it| it.ground.floor() as i32)
    }
}

/// How high the ground is there. Where there is none it is the lowest surface that faces up.
fn ground(near: &Near, at: Vec2) -> Option<f32> {
    let look = |from: f32, up_to: f32| {
        let [mut ground, mut lowest] = [None::<f32>; 2];
        near.walk(at.extend(from), -Vec3::Z, up_to, |hit| {
            let height = from - hit.distance;
            let lower = |it: Option<f32>| Some(it.map_or(height, |it| it.min(height)));
            if hit.front {
                lowest = lower(lowest);
                if near.kind(hit) == Kind::Ground {
                    ground = lower(ground);
                }
            }
            up_to
        });
        ground.or(lowest)
    };
    let about = look(HIGHEST, 2.0 * HIGHEST)?;
    // Once more from close by, where less is rounded off.
    Some(look(about.round() + 2.0, 4.0).unwrap_or(about))
}

/// Tells for each column that a triangle has a part of how low and how high that is, and whether
/// it faces up.
fn add_heights([a, b, c]: [Vec3; 3], mut add: impl FnMut(usize, f32, f32, bool)) {
    const TOUCH: f32 = 1e-3;
    let (low, high) = (a.min(b).min(c), a.max(b).max(c));
    let (first, last) = [low, high]
        .map(|it| it.truncate().floor().as_ivec2())
        .into();
    // One that stands on a line between two columns is in the second.
    let is_flat = (high - low).cmple(Vec3::splat(TOUCH));
    let normal = (c - a).cross(b - a);
    let is_floor = normal.z > 0.05 * normal.length();
    let first = first.max(IVec2::splat(-BEYOND));
    let last = last.min(IVec2::splat(CELL + BEYOND - 1));
    for y in first.y..=last.y {
        // What is left of it between two lines, then between two others.
        let row = between(&[a, b, c], 1, y as f32);
        for x in first.x..=last.x {
            let piece = between(&row, 0, x as f32);
            let at = IVec2::new(x, y);
            let corner = at.as_vec2().extend(0.0);
            let low = piece.iter().fold(Vec3::MAX, |low, it| low.min(*it)) - corner;
            let high = piece.iter().fold(Vec3::MIN, |high, it| high.max(*it)) - corner;
            // Not one that only touches.
            let is_in =
                |axis: usize| low[axis] < 1.0 - TOUCH && (high[axis] > TOUCH || is_flat.test(axis));
            if is_in(0) && is_in(1) {
                let at = at + BEYOND;
                add((at.y * COLUMNS + at.x) as usize, low.z, high.z, is_floor);
            }
        }
    }
}

/// The part of a flat shape that is from here to a metre on along an axis.
fn between(shape: &[Vec3], axis: usize, from: f32) -> Vec<Vec3> {
    let cut = |shape: &[Vec3], inside: &dyn Fn(Vec3) -> f32| {
        let mut left = Vec::with_capacity(shape.len() + 1);
        for (i, at) in shape.iter().enumerate() {
            let next = shape[(i + 1) % shape.len()];
            let (here, there) = (inside(*at), inside(next));
            if here >= 0.0 {
                left.push(*at);
            }
            if (here > 0.0 && there < 0.0) || (here < 0.0 && there > 0.0) {
                left.push(*at + (next - *at) * (here / (here - there)));
            }
        }
        left
    };
    let low = cut(shape, &|it| it[axis] - from);
    cut(&low, &|it| from + 1.0 - it[axis])
}

/// 4 × 4 × 4 places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    /// In blocks, from the corner of the cell.
    pub at: IVec3,
    /// The number of its first probe.
    pub first: u32,
    /// Which of its places have a probe, x first and z last. They are numbered in this order.
    pub places: u64,
    /// Which cubes of 1 m, of 2 m, and whether the one of 4 m, is filled.
    pub one: u64,
    pub two: u8,
    pub four: bool,
}

impl Block {
    fn probe(&self, within: IVec3) -> Option<u32> {
        let bit = bit(within);
        let is_there = self.places >> bit & 1 == 1;
        is_there.then(|| self.first + (self.places & ((1 << bit) - 1)).count_ones())
    }
}

fn bit(within: IVec3) -> u32 {
    (within.x + within.y * BLOCK + within.z * BLOCK * BLOCK) as u32
}

/// The places of a cell's probes, measured from its corner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sites {
    /// From the lowest up, then by y, then by x.
    pub blocks: Vec<Block>,
    /// The lowest block, and for each block from there on its place in `blocks` and one.
    lowest: i32,
    table: Vec<u32>,
    places: Vec<IVec3>,
}

impl Sites {
    /// The same for every `near` that has all that is less than [`FAR`] from the cell.
    pub fn new(near: &Near, apart: Apart) -> Self {
        let filled = Filled::new(&Columns::new(near), apart);
        let mut sites = Self {
            blocks: Vec::new(),
            lowest: filled.low / BLOCK,
            table: Vec::new(),
            places: Vec::new(),
        };
        let wanted = filled.places();
        // Beside the corners and edges of what is on whole metres.
        let grounds: Vec<_> = (0..CELL * CELL)
            .map(|i| IVec2::new(i % CELL, i / CELL).as_vec2() + Vec2::new(0.003, 0.002))
            .map(|at| ground(near, at))
            .collect();
        for i in 0..(filled.high - filled.low) / BLOCK * (CELL / BLOCK).pow(2) {
            let side = CELL / BLOCK;
            let at = IVec3::new(i % side, i / side % side, i / side.pow(2) + sites.lowest);
            let from = at * BLOCK;
            let mut block = Block {
                at,
                first: sites.places.len() as u32,
                places: 0,
                one: 0,
                two: 0,
                four: filled.four.has(from),
            };
            for bit in 0..BLOCK.pow(3) {
                let within = IVec3::new(bit % BLOCK, bit / BLOCK % BLOCK, bit / BLOCK.pow(2));
                let at = from + within;
                block.one |= u64::from(filled.one.has(at)) << bit;
                if within % 2 == IVec3::ZERO {
                    let bit = within.x / 2 + within.y + within.z * 2;
                    block.two |= u8::from(filled.two.has(at)) << bit;
                }
                let ground = grounds[(at.y * CELL + at.x) as usize];
                if wanted[filled.index(at)] && is_free(near, at.as_vec3(), ground) {
                    block.places |= 1 << bit;
                    sites.places.push(at);
                }
            }
            let is_empty = block.places == 0 && block.one == 0 && block.two == 0 && !block.four;
            if !is_empty {
                sites.blocks.push(block);
            }
            let number = if is_empty { 0 } else { sites.blocks.len() };
            sites.table.push(number as u32);
        }
        sites
    }

    /// In the order of their numbers.
    pub fn places(&self) -> &[IVec3] {
        &self.places
    }

    fn block(&self, at: IVec3) -> Option<(&Block, IVec3)> {
        let side = CELL / BLOCK;
        let block = at.div_euclid(IVec3::splat(BLOCK));
        let up = block.z - self.lowest;
        let is_in = block.truncate().cmpge(IVec2::ZERO).all()
            && block.truncate().cmplt(IVec2::splat(side)).all();
        if !is_in || up < 0 {
            return None;
        }
        let number = self
            .table
            .get(((up * side + block.y) * side + block.x) as usize)?;
        let block_there = self.blocks.get(number.checked_sub(1)? as usize)?;
        Some((block_there, at - block * BLOCK))
    }

    /// The number of the probe at a place.
    pub fn find(&self, at: IVec3) -> Option<u32> {
        let (block, within) = self.block(at)?;
        block.probe(within)
    }

    /// How far apart the probes around the cube of 1 m from here on are.
    pub fn apart(&self, at: IVec3) -> Option<Apart> {
        let (block, within) = self.block(at)?;
        let half = within / 2;
        if block.one >> bit(within) & 1 == 1 {
            return Some(Apart::One);
        }
        if block.two >> (half.x + half.y * 2 + half.z * 4) & 1 == 1 {
            return Some(Apart::Two);
        }
        block.four.then_some(Apart::Four)
    }
}

/// Cubes of one size that have a probe at each of their corners.
struct Cubes {
    size: i32,
    side: i32,
    low: i32,
    filled: Vec<bool>,
}

impl Cubes {
    fn new(size: i32, low: i32, high: i32) -> Self {
        let side = (BEFORE + CELL) / size;
        Self {
            size,
            side,
            low: low / size,
            filled: vec![false; (side * side * ((high - low) / size)) as usize],
        }
    }

    /// Of the cube that this place is in.
    fn index(&self, at: IVec3) -> Option<usize> {
        let at = (at + IVec3::new(BEFORE, BEFORE, 0)).div_euclid(IVec3::splat(self.size));
        let is_in = at.truncate().cmpge(IVec2::ZERO).all()
            && at.truncate().cmplt(IVec2::splat(self.side)).all();
        is_in.then(|| (((at.z - self.low) * self.side + at.y) * self.side + at.x) as usize)
    }

    fn has(&self, at: IVec3) -> bool {
        self.index(at).is_some_and(|i| self.filled[i])
    }

    /// Fills those at this side that reach into these heights.
    fn fill(&mut self, side: IVec2, from: i32, to: i32) {
        let mut z = from.div_euclid(self.size) * self.size;
        while z < to {
            if let Some(i) = self.index(side.extend(z)) {
                self.filled[i] = true;
            }
            z += self.size;
        }
    }
}

struct Filled {
    /// All are between these heights, whole blocks, with the probes at their upper sides.
    low: i32,
    high: i32,
    one: Cubes,
    two: Cubes,
    four: Cubes,
}

impl Filled {
    fn new(columns: &Columns, apart: Apart) -> Self {
        let all = || columns.0.iter().flatten();
        let low = all().fold(f32::MAX, |low, it| low.min(it.low));
        let high = all().fold(f32::MIN, |high, it| high.max(it.high.max(it.top)));
        let (low, high) = match low <= high {
            true => (low.floor() as i32, high.ceil() as i32),
            false => (0, 0),
        };
        let low = low.div_euclid(BLOCK) * BLOCK;
        let high = (high.div_euclid(BLOCK) + 3) * BLOCK;
        let cubes = |size| Cubes::new(size, low, high);
        let mut filled = Self {
            low,
            high,
            one: cubes(1),
            two: cubes(2),
            four: cubes(4),
        };
        let around = |i: i32| IVec2::new(i % 3, i / 3) - 1;
        for i in 0..COLUMNS * COLUMNS {
            let at = IVec2::new(i % COLUMNS, i / COLUMNS) - BEYOND;
            let Some(Column {
                ground, low, top, ..
            }) = columns.at(at)
            else {
                continue;
            };
            if top - ground <= HIGH && ground - low <= HIGH {
                continue;
            }
            // What stands at the sides of the cell before is the corners of that one's cubes,
            // which can be closer.
            let apart_at = |side: IVec2| match side.min_element() < 0 {
                true => Apart::One,
                false => apart,
            };
            let (low, to) = (low.floor() as i32, (top + HIGH).ceil() as i32);
            for i in 0..9 {
                let side = at + around(i);
                let from = columns.ground(side).map_or(low, |it| it.min(low));
                if apart_at(side) < Apart::Four {
                    filled.two.fill(side, from, to);
                }
                if apart_at(side) == Apart::One {
                    filled.one.fill(side, from, to);
                }
                // A passage from the closer ones to the wide ones.
                let side = at + around(i) * 2;
                if apart_at(side) == Apart::One {
                    filled.two.fill(side, low, to);
                }
            }
        }
        // Two cubes high over the open ground.
        let side = (BEFORE + CELL) / BLOCK;
        for i in 0..side * side {
            let at = IVec2::new(i % side, i / side) * BLOCK - BEFORE;
            let all = (0..BLOCK * BLOCK).map(|i| at + IVec2::new(i % BLOCK, i / BLOCK));
            let grounds = all.filter_map(|at| columns.at(at));
            let heights = grounds.map(|it| [it.ground, it.high].map(|it| it.floor() as i32));
            if let Some([low, high]) =
                heights.reduce(|[a, b], [low, high]| [a.min(low), b.max(high)])
            {
                let top = high.div_euclid(BLOCK) * BLOCK + 2 * BLOCK;
                filled.four.fill(at, low, top);
            }
        }
        filled
    }

    /// Of a place in the cell.
    fn index(&self, at: IVec3) -> usize {
        (((at.z - self.low) * CELL + at.y) * CELL + at.x) as usize
    }

    /// Which places are at the corner of a filled cube.
    fn places(&self) -> Vec<bool> {
        let mut places = vec![false; (CELL * CELL * (self.high - self.low)) as usize];
        for cubes in [&self.one, &self.two, &self.four] {
            let side = cubes.side;
            for (_, i) in cubes.filled.iter().zip(0..).filter(|(filled, _)| **filled) {
                let at = IVec3::new(i % side, i / side % side, i / side.pow(2) + cubes.low);
                let from = at * cubes.size - IVec3::new(BEFORE, BEFORE, 0);
                for i in 0..8 {
                    let at = from + IVec3::new(i & 1, i >> 1 & 1, i >> 2) * cubes.size;
                    let side = at.truncate();
                    if side.cmpge(IVec2::ZERO).all() && side.cmplt(IVec2::splat(CELL)).all() {
                        places[self.index(at)] = true;
                    }
                }
            }
        }
        places
    }
}

/// Whether a probe can stand there: in nothing, close to nothing, and under the ground only in a
/// room.
fn is_free(near: &Near, at: Vec3, ground: Option<f32>) -> bool {
    let is_room = || {
        let mut ways = [Vec3::Z, -Vec3::Z].into_iter();
        ways.all(|along| near.first_hit(at, along, FAR).is_some_and(|it| it.front))
    };
    let is_under = ground.is_some_and(|ground| at.z < ground);
    !near.is_close(at, CLOSE) && (!is_under || is_room()) && !near.is_inside(at)
}
