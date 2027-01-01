//! Spike of M20.2, thrown away: where probes stand, what they see, and the bytes of that for
//! the GPU (`hearth.glsl`).

use glam::{IVec2, IVec3, Vec2, Vec3};
use light_trace::Tree;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::f32::consts::PI;
use std::path::Path;

pub const DIRECTIONS: usize = 64;
/// Lattice places along each side of a block.
const BLOCK: i32 = 4;
const FAR: f64 = 192.0;
const OFF: f32 = 0.03;
/// So far behind the plane of what a probe met it still sees a place, in metres: on a bump the
/// planes beside are above it. Less than a wall is thick.
const BEHIND: f32 = 0.1;
/// Places in the piece of all directions that one stands for, for the sun.
const PARTS: usize = 8;
const SKY: u32 = 0xffff;
/// Texels along each side of the table of the nearest directions.
const NEAREST: usize = 32;

/// As the GPU has it, in words.
#[derive(Default)]
pub struct Pool {
    /// The first block and how many there are, along each axis.
    pub origin: IVec3,
    pub blocks: IVec3,
    /// For each block 0, or the number of its record and one.
    pub table: Vec<u32>,
    /// Six each: the first probe, which of the 64 places have one, which of the 64 cells of
    /// 1 m are filled, and (8 bits) which of 2 m, and (1 bit) whether the one of 4 m.
    pub records: Vec<u32>,
    /// The lattice place, 11 bits for x and y and 10 for z, from the first block.
    pub places: Vec<u32>,
    /// For each direction of each probe two: distance and normal; color, and which of the
    /// probes around it see it.
    pub hits: Vec<u32>,
    /// For each probe eight: how much of the sun each of `hits` gets, 4 bits each.
    pub sun: Vec<u32>,
}

/// Which cells of a lattice have probes at their corners.
#[derive(Default)]
struct Filled {
    near: std::collections::BTreeSet<[i32; 3]>,
    middle: std::collections::BTreeSet<[i32; 3]>,
    wide: std::collections::BTreeSet<[i32; 3]>,
}

pub fn directions() -> Vec<Vec3> {
    spread(DIRECTIONS)
}

fn spread(count: usize) -> Vec<Vec3> {
    let golden = PI * (3.0 - 5f32.sqrt());
    (0..count)
        .map(|i| {
            let z = 1.0 - (2.0 * i as f32 + 1.0) / count as f32;
            let side = (1.0 - z * z).sqrt();
            let (sin, cos) = (golden * i as f32).sin_cos();
            Vec3::new(cos * side, sin * side, z)
        })
        .collect()
}

pub fn fold(d: Vec3) -> Vec2 {
    let d = d / (d.x.abs() + d.y.abs() + d.z.abs());
    let sign = |it: f32| if it < 0.0 { -1.0 } else { 1.0 };
    let at = match d.z < 0.0 {
        true => Vec2::new((1.0 - d.y.abs()) * sign(d.x), (1.0 - d.x.abs()) * sign(d.y)),
        false => Vec2::new(d.x, d.y),
    };
    at * 0.5 + 0.5
}

fn unfold(at: Vec2) -> Vec3 {
    let at = at * 2.0 - 1.0;
    let z = 1.0 - at.x.abs() - at.y.abs();
    let sign = |it: f32| if it < 0.0 { -1.0 } else { 1.0 };
    let (x, y) = match z < 0.0 {
        true => ((1.0 - at.y.abs()) * sign(at.x), (1.0 - at.x.abs()) * sign(at.y)),
        false => (at.x, at.y),
    };
    Vec3::new(x, y, z).normalize()
}

fn nearest(directions: &[Vec3], along: Vec3) -> [usize; 3] {
    let mut best = [(f32::MIN, 0); 3];
    for (i, direction) in directions.iter().enumerate() {
        let mut it = (direction.dot(along), i);
        for best in &mut best {
            if it.0 > best.0 {
                std::mem::swap(best, &mut it);
            }
        }
    }
    best.map(|it| it.1)
}

/// For each texel of an octahedron the three nearest directions, 8 bits each.
pub fn nearest_table() -> Vec<u32> {
    let directions = directions();
    (0..NEAREST * NEAREST)
        .map(|i| {
            let at = Vec2::new((i % NEAREST) as f32, (i / NEAREST) as f32) + 0.5;
            let [a, b, c] = nearest(&directions, unfold(at / NEAREST as f32));
            (a | b << 8 | c << 16) as u32
        })
        .collect()
}

/// The region is from one corner to the other. `near` is where the closer ones are a metre
/// apart, and not two.
pub fn make(tree: &Tree, built: &Tree, region: [Vec2; 2], near: [Vec2; 2], middle: [Vec2; 2], to_sun: Vec3) -> Pool {
    let start = std::time::Instant::now();
    let filled = filled(tree, built, region, near, middle);
    let mut pool = Pool::default();
    let mut sites = pool.add_blocks(tree, &filled);
    println!("{} places after {:.1} s", sites.len(), start.elapsed().as_secs_f32());
    // Those that are in something are left out, so that they take no room.
    let solid: Vec<bool> = sites.par_iter().map(|at| is_solid(tree, at.as_vec3())).collect();
    pool.leave_out(&solid);
    let mut keep = solid.iter().map(|it| !it);
    sites.retain(|_| keep.next().unwrap());
    println!("{} probes after {:.1} s", sites.len(), start.elapsed().as_secs_f32());
    assert!(sites.len() <= 262_144, "too many");

    let directions = directions();
    let capture = std::time::Instant::now();
    let seen: Vec<[u32; 2]> = sites
        .par_iter()
        .flat_map_iter(|site| {
            let from = site.as_vec3();
            directions.iter().map(move |along| {
                let Some(hit) = tree.first_hit(from.as_dvec3(), *along, FAR) else {
                    return [SKY, 0];
                };
                let triangle = tree.triangles()[hit.triangle as usize];
                let [a, b, c] = triangle.corners;
                let normal = (c - a).cross(b - a).normalize();
                let normal = if hit.front { normal } else { -normal };
                // In steps of 3 mm.
                let distance = (hit.distance as f32 / FAR as f32 * 65_534.0).round() as u32;
                let at = (fold(normal) * 255.0).round();
                let color = (triangle.color * Vec3::new(255.0, 255.0, 255.0)).round();
                let color = color.clamp(Vec3::ZERO, Vec3::splat(255.0));
                [
                    distance | (at.x as u32) << 16 | (at.y as u32) << 24,
                    color.x as u32 | (color.y as u32) << 8 | (color.z as u32) << 16,
                ]
            })
        })
        .collect();
    pool.hits = seen.concat();
    let took = capture.elapsed().as_secs_f32();
    println!(
        "capture: {} rays in {took:.2} s, {:.1} M/s on {} threads",
        seen.len(),
        seen.len() as f32 / took / 1e6,
        rayon::current_num_threads()
    );
    println!("seen after {:.1} s", start.elapsed().as_secs_f32());

    let mut nearest_of = Vec::new();
    for i in 0..128 * 128 {
        let at = Vec2::new((i % 128) as f32, (i / 128) as f32) + 0.5;
        nearest_of.push(nearest(&directions, unfold(at / 128.0)));
    }
    let bits: Vec<u32> = (0..seen.len())
        .into_par_iter()
        .map(|i| match seen[i][0] & 0xffff == SKY {
            true => 0,
            false => {
                let from = sites[i / DIRECTIONS].as_vec3();
                let (place, normal) = decoded(seen[i], from, directions[i % DIRECTIONS]);
                pool.seen_by(place + normal * OFF, &directions, &nearest_of)
            }
        })
        .collect();
    for (i, bits) in bits.into_iter().enumerate() {
        pool.hits[i * 2 + 1] |= bits << 24;
    }
    println!("seen by after {:.1} s", start.elapsed().as_secs_f32());

    let mut parts: Vec<Vec<Vec3>> = vec![Vec::new(); DIRECTIONS];
    for along in spread(DIRECTIONS * PARTS) {
        parts[nearest(&directions, along)[0]].push(along);
    }
    let mut rays = 0;
    pool.sun = vec![0; sites.len() * 8];
    let before = std::time::Instant::now();
    let lit: Vec<([u32; 8], usize)> = sites
        .par_iter()
        .enumerate()
        .map(|(number, site)| {
            let from = site.as_vec3();
            let (mut words, mut rays) = ([0; 8], 0);
            for i in 0..DIRECTIONS {
                let hit = seen[number * DIRECTIONS + i];
                if hit[0] & 0xffff == SKY {
                    continue;
                }
                let (place, normal) = decoded(hit, from, directions[i]);
                if normal.dot(to_sun) <= 0.0 {
                    continue;
                }
                let (mut lit, mut of) = (0, 0);
                for along in &parts[i] {
                    let far = normal.dot(place - from) / normal.dot(*along);
                    if !(0.0..1000.0).contains(&far) {
                        continue;
                    }
                    let at = from + *along * far + normal * 0.01;
                    // The plane goes on behind the next wall.
                    if tree.is_hit(from.as_dvec3(), at - from, 1.0) {
                        continue;
                    }
                    of += 1;
                    lit += u32::from(!tree.is_hit(at.as_dvec3(), to_sun, f64::INFINITY));
                }
                rays += of as usize;
                let share = (lit * 15 + of / 2).checked_div(of).unwrap_or(0);
                words[i / 8] |= share << (i % 8 * 4);
            }
            (words, rays)
        })
        .collect();
    for (number, (words, count)) in lit.into_iter().enumerate() {
        pool.sun[number * 8..][..8].copy_from_slice(&words);
        rays += count;
    }
    let took = before.elapsed().as_secs_f32();
    println!("the sun: {rays} rays in {took:.1} s, {:.1} M/s", rays as f32 / took / 1e6);
    pool
}

fn decoded(hit: [u32; 2], from: Vec3, along: Vec3) -> (Vec3, Vec3) {
    let distance = (hit[0] & 0xffff) as f32 / 65_534.0 * FAR as f32;
    let at = Vec2::new((hit[0] >> 16 & 255) as f32, (hit[0] >> 24) as f32) / 255.0;
    (from + along * distance, unfold(at))
}

fn is_solid(tree: &Tree, place: Vec3) -> bool {
    let close = Vec3::AXES
        .iter()
        .any(|along| tree.is_hit((place - *along * 0.02).as_dvec3(), *along, 0.04));
    close || tree.is_inside(place)
}

/// For each column of a metre the ground is the lowest that faces up. Where something stands
/// more than a metre higher, the probes are closer: from the ground to a metre above it, and a
/// metre around.
fn filled(tree: &Tree, built: &Tree, region: [Vec2; 2], near: [Vec2; 2], reach: [Vec2; 2]) -> Filled {
    let (from, to) = (region[0].floor().as_ivec2(), region[1].ceil().as_ivec2());
    let size = to - from;
    let heights: Vec<Option<[f32; 2]>> = (0..size.x * size.y)
        .into_par_iter()
        .map(|i| {
            // At no corner and no edge of what is on whole metres.
            let corner = (from + IVec2::new(i % size.x, i / size.x)).as_vec2();
            let all = |tree: &Tree, at: Vec2| {
                let at = corner + at;
                let (mut low, mut high) = (f32::MAX, f32::MIN);
                let mut height = 2000.0;
                while let Some(hit) =
                    tree.first_hit(at.extend(height).as_dvec3(), -Vec3::Z, f64::INFINITY)
                {
                    height -= hit.distance as f32 + 1e-3;
                    let [a, b, c] = tree.triangles()[hit.triangle as usize].corners;
                    let up = (c - a).cross(b - a).normalize().z;
                    if up > 0.05 && hit.front {
                        (low, high) = (low.min(height), high.max(height));
                    }
                }
                [low, high]
            };
            let [ground, _] = all(tree, Vec2::new(0.49, 0.51));
            // A wall may be thin.
            let parts = (0..25).map(|i| Vec2::new((i % 5) as f32, (i / 5) as f32) * 0.2 + 0.093);
            let top = parts.map(|at| all(built, at)[1]).fold(f32::MIN, f32::max);
            (ground < f32::MAX).then_some([ground, top])
        })
        .collect();
    let at = |at: IVec2| {
        let at = at - from;
        let is_in = at.cmpge(IVec2::ZERO).all() && at.cmplt(size).all();
        is_in.then(|| heights[(at.y * size.x + at.x) as usize]).flatten()
    };
    let mut filled = Filled::default();
    for y in from.y..to.y {
        for x in from.x..to.x {
            let Some([ground, top]) = at(IVec2::new(x, y)) else {
                continue;
            };
            if top - ground <= 1.0 {
                continue;
            }
            let middle = Vec2::new(x as f32, y as f32) + 0.5;
            let is_in = |of: [Vec2; 2]| middle.cmpge(of[0]).all() && middle.cmplt(of[1]).all();
            let is_near = is_in(near);
            if !is_near && !is_in(reach) {
                continue;
            }
            // Around the closer ones a passage to the wide ones.
            if is_near {
                for i in 0..9 {
                    let side = IVec2::new(x, y).div_euclid(IVec2::splat(2)) + IVec2::new(i % 3, i / 3) - 1;
                    for z in ground.floor() as i32..(top + 1.0).ceil() as i32 {
                        filled.middle.insert([side.x, side.y, z.div_euclid(2)]);
                    }
                }
            }
            for i in 0..9 {
                let side = IVec2::new(x + i % 3 - 1, y + i / 3 - 1);
                let low = (ground.floor() as i32).min(at(side).map_or(i32::MAX, |it| it[0].floor() as i32));
                for z in low..(top + 1.0).ceil() as i32 {
                    match is_near {
                        true => filled.near.insert([side.x, side.y, z]),
                        false => filled.middle.insert([side.x, side.y, z].map(|it| it.div_euclid(2))),
                    };
                }
            }
        }
    }
    // Three layers of probes over the open ground.
    for y in from.y.div_euclid(BLOCK)..to.y.div_euclid(BLOCK) {
        for x in from.x.div_euclid(BLOCK)..to.x.div_euclid(BLOCK) {
            let all = (0..BLOCK * BLOCK)
                .filter_map(|i| at(IVec2::new(x * BLOCK + i % BLOCK, y * BLOCK + i / BLOCK)));
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            for [ground, _] in all {
                (low, high) = (low.min(ground), high.max(ground));
            }
            if low > high {
                continue;
            }
            let (low, high) = ((low / 4.0).floor() as i32, (high / 4.0).floor() as i32);
            filled.wide.extend((low..=high + 1).map(|z| [x, y, z]));
        }
    }
    println!(
        "cells: {} of 1 m, {} of 2 m, {} of 4 m",
        filled.near.len(),
        filled.middle.len(),
        filled.wide.len()
    );
    filled
}

fn bit(within: IVec3) -> u32 {
    (within.x + within.y * 4 + within.z * 16) as u32
}

impl Pool {
    /// Gives the lattice places in their order.
    fn add_blocks(&mut self, _tree: &Tree, filled: &Filled) -> Vec<IVec3> {
        // The places, cells of 1 m, and the others.
        let mut blocks: BTreeMap<[i32; 3], (u64, u64, u32)> = BTreeMap::new();
        let split = |at: IVec3| {
            let block = at.map(|it| it.div_euclid(BLOCK));
            (block.to_array(), at - block * BLOCK)
        };
        for (cells, size) in [(&filled.near, 1), (&filled.middle, 2), (&filled.wide, 4)] {
            for cell in cells {
                let from = IVec3::from(*cell) * size;
                for i in 0..8 {
                    let (block, within) = split(from + IVec3::new(i & 1, i >> 1 & 1, i >> 2) * size);
                    blocks.entry(block).or_default().0 |= 1 << bit(within);
                }
                let (block, within) = split(from);
                let it = blocks.entry(block).or_default();
                match size {
                    1 => it.1 |= 1 << bit(within),
                    2 => it.2 |= 1 << (within.x / 2 + within.y + within.z * 2),
                    _ => it.2 |= 1 << 8,
                }
            }
        }
        let low = blocks.keys().fold(IVec3::MAX, |low, it| low.min(IVec3::from(*it)));
        let high = blocks.keys().fold(IVec3::MIN, |high, it| high.max(IVec3::from(*it)));
        self.origin = low;
        self.blocks = high - low + 1;
        self.table = vec![0; self.blocks.element_product() as usize];
        let mut sites = Vec::new();
        for (block, (places, cells, wider)) in blocks {
            let at = IVec3::from(block) - low;
            let i = (at.z * self.blocks.y + at.y) * self.blocks.x + at.x;
            self.table[i as usize] = (self.records.len() / 6 + 1) as u32;
            let halves = |it: u64| [it as u32, (it >> 32) as u32];
            self.records.push(sites.len() as u32);
            self.records.extend(halves(places));
            self.records.extend(halves(cells));
            self.records.push(wider);
            for i in (0..64).filter(|i| places >> i & 1 == 1) {
                sites.push(IVec3::from(block) * BLOCK + IVec3::new(i % 4, i / 4 % 4, i / 16));
            }
        }
        sites
    }

    fn leave_out(&mut self, solid: &[bool]) {
        let low = self.origin;
        let of_table: HashMap<u32, usize> =
            self.table.iter().enumerate().filter(|it| *it.1 > 0).map(|(i, it)| (*it - 1, i)).collect();
        let (mut before, mut after) = (0, 0);
        for (number, record) in self.records.chunks_mut(6).enumerate() {
            let places = u64::from(record[1]) | u64::from(record[2]) << 32;
            let mut left = 0u64;
            record[0] = after;
            let i = of_table[&(number as u32)] as i32;
            let at = IVec3::new(
                i % self.blocks.x,
                i / self.blocks.x % self.blocks.y,
                i / self.blocks.x / self.blocks.y,
            );
            for bit in (0..64).filter(|bit| places >> bit & 1 == 1) {
                if !solid[before] {
                    left |= 1 << bit;
                    after += 1;
                    let within = IVec3::new(bit % 4, bit / 4 % 4, bit / 16);
                    let place = (at * BLOCK + within).as_uvec3();
                    self.places.push(place.x | place.y << 11 | place.z << 22);
                }
                before += 1;
            }
            (record[1], record[2]) = (left as u32, (left >> 32) as u32);
        }
        let _ = low;
    }

    fn record(&self, at: IVec3) -> Option<(&[u32], IVec3)> {
        let block = at.map(|it| it.div_euclid(BLOCK));
        let i = block - self.origin;
        if i.cmplt(IVec3::ZERO).any() || i.cmpge(self.blocks).any() {
            return None;
        }
        let i = (i.z * self.blocks.y + i.y) * self.blocks.x + i.x;
        let number = self.table[i as usize].checked_sub(1)? as usize;
        Some((&self.records[number * 6..][..6], at - block * BLOCK))
    }

    /// The number of the probe there.
    pub fn find(&self, at: IVec3) -> Option<u32> {
        let (record, within) = self.record(at)?;
        let places = u64::from(record[1]) | u64::from(record[2]) << 32;
        let bit = bit(within);
        (places >> bit & 1 == 1)
            .then(|| record[0] + (places & ((1u64 << bit) - 1)).count_ones())
    }

    /// How far apart the probes around a place are.
    pub fn apart(&self, at: Vec3) -> Option<i32> {
        let (record, within) = self.record(at.floor().as_ivec3())?;
        let cells = u64::from(record[3]) | u64::from(record[4]) << 32;
        if cells >> bit(within) & 1 == 1 {
            return Some(1);
        }
        let middle = within / 2;
        if record[5] >> (middle.x + middle.y * 2 + middle.z * 4) & 1 == 1 {
            return Some(2);
        }
        (record[5] >> 8 & 1 == 1).then_some(4)
    }

    /// Which of the eight around a place see it, by what they see.
    fn seen_by(&self, at: Vec3, directions: &[Vec3], nearest_of: &[[usize; 3]]) -> u32 {
        let Some(apart) = self.apart(at) else {
            return 0;
        };
        let cell = (at / apart as f32).floor().as_ivec3();
        let mut bits = 0;
        let behind = if apart == 4 { 0.5 } else { BEHIND };
        for i in 0..8 {
            let site = (cell + IVec3::new(i & 1, i >> 1 & 1, i >> 2)) * apart;
            let Some(number) = self.find(site) else {
                continue;
            };
            let from = site.as_vec3();
            let texel = (fold((at - from).normalize_or(Vec3::Z)) * 128.0).as_uvec2().min(glam::UVec2::splat(127));
            let all = nearest_of[(texel.y * 128 + texel.x) as usize];
            let sees = all.iter().all(|direction| {
                let i = (number as usize * DIRECTIONS + direction) * 2;
                let hit = [self.hits[i], self.hits[i + 1]];
                if hit[0] & 0xffff == SKY {
                    return true;
                }
                let (place, normal) = decoded(hit, from, directions[*direction]);
                normal.dot(at - place) > -behind
            });
            bits |= u32::from(sees) << i;
        }
        bits
    }

    fn parts(&self) -> [&Vec<u32>; 5] {
        [&self.table, &self.records, &self.places, &self.hits, &self.sun]
    }

    pub fn write(&self, path: &Path) {
        let mut words: Vec<u32> = Vec::new();
        for it in self.origin.to_array().into_iter().chain(self.blocks.to_array()) {
            words.push(it as u32);
        }
        words.extend(self.parts().map(|it| it.len() as u32));
        for part in self.parts() {
            words.extend(part);
        }
        std::fs::write(path, bytemuck::cast_slice::<u32, u8>(&words)).expect("written");
    }

    pub fn read(path: &Path) -> Self {
        let bytes = std::fs::read(path).expect("readable");
        let words: Vec<u32> = bytes.chunks(4).map(|it| u32::from_le_bytes(it.try_into().unwrap())).collect();
        let three = |i: usize| IVec3::new(words[i] as i32, words[i + 1] as i32, words[i + 2] as i32);
        let mut rest = &words[11..];
        let mut take = |i: usize| {
            let (part, left) = rest.split_at(words[6 + i] as usize);
            rest = left;
            part.to_vec()
        };
        Self {
            origin: three(0),
            blocks: three(3),
            table: take(0),
            records: take(1),
            places: take(2),
            hits: take(3),
            sun: take(4),
        }
    }
}

/// `SCENE` of the files is made into the file `POOL`, for the sun from one direction.
pub fn make_file(files: &crate::engine::assets::asset_source::AssetFiles) {
    use crate::engine::world::still;
    let env = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name}"));
    let start = std::time::Instant::now();
    let cells: Vec<IVec2> = (0..121).map(|i| IVec2::new(i % 11 - 5, i / 11 - 5)).collect();
    let still = still::read(files, &env("SCENE"), &cells).expect("readable");
    println!("{} triangles in {:.1} s", still.triangles.len(), start.elapsed().as_secs_f32());
    let tree = Tree::new(still.triangles);
    let all = still::read(files, &env("SCENE"), &[]).expect("readable").triangles;
    // Without a ground that is one box.
    let is_built = |it: &light_trace::Triangle| {
        let [a, b, c] = it.corners;
        (a.max(b).max(c) - a.min(b).min(c)).max_element() < 64.0
    };
    let built = Tree::new(all.into_iter().filter(is_built).collect());
    println!("a tree after {:.1} s", start.elapsed().as_secs_f32());
    let square = |low: f32, high: f32| [Vec2::splat(low), Vec2::splat(high)];
    let to_sun = Vec3::new(-0.5, 0.3, 0.8).normalize();
    if let Ok(cell) = std::env::var("CELL") {
        let none = square(1e6, 1e6);
        let one = [Vec2::ZERO, Vec2::splat(64.0)];
        let (near, middle) = match cell.as_str() {
            "1" => (one, one),
            "2" => (none, one),
            _ => (none, none),
        };
        let pool = make(&tree, &built, one, near, middle, to_sun);
        println!("one cell: {} probes", pool.places.len());
        return;
    }
    let pool = make(&tree, &built, square(-192.0, 256.0), square(-64.0, 64.0), square(-128.0, 192.0), to_sun);
    let sizes = pool.parts().map(|it| it.len() * 4 / 1000);
    println!("{} probes, kB {sizes:?}, {} blocks", pool.places.len(), pool.blocks);
    pool.write(Path::new(&env("POOL")));
}
