//! What the probes of a cell see, and how much of that the sun reaches.

use crate::places::{Apart, Sites, BLOCK};
use crate::scene::{cell_of, fold, unfold, unpack_normal, Near, CELL};
use glam::{IVec2, IVec3, UVec2, Vec2, Vec3};
use std::sync::LazyLock;

/// A probe looks in so many directions, the same for all.
pub const DIRECTIONS: usize = 64;
/// What is farther away, in metres, no probe sees.
pub const FAR: f32 = 192.0;
/// In the place of a distance, where a direction goes to the sky.
pub const SKY: u32 = 0xffff;
/// Distances are kept in so many steps of 3 mm.
const STEPS: f32 = 65_534.0;
/// Places in the piece of all directions that one stands for, for the sun.
const PARTS: usize = 8;
/// So far off a surface is the place that probes are looked for around.
const OFF: f32 = 0.03;
/// So far behind the plane of what a probe met it still sees a place: on a bump the planes
/// beside are above it. Less than a wall is thick.
const BEHIND: f32 = 0.1;
/// The same for probes that are 4 m apart. There is nothing built around them.
const BEHIND_FOUR: f32 = 0.5;
/// Steps along each side of the table of the nearest directions.
const NEAREST: u32 = 128;

/// Spread evenly.
pub fn directions() -> &'static [Vec3; DIRECTIONS] {
    static DIRECTIONS_: LazyLock<[Vec3; DIRECTIONS]> =
        LazyLock::new(|| spread(DIRECTIONS).try_into().expect("as many"));
    &DIRECTIONS_
}

/// Each a golden angle on from the last, and a step lower. Turned step by step, as a sine is not
/// the same on every system.
fn spread(count: usize) -> Vec<Vec3> {
    const COS: f64 = -0.737_368_878_078_319_8;
    const SIN: f64 = 0.675_490_294_261_523_8;
    let mut turned = [1.0, 0.0];
    (0..count)
        .map(|i| {
            let z = 1.0 - (2.0 * i as f64 + 1.0) / count as f64;
            let side = (1.0 - z * z).sqrt();
            let [x, y] = turned;
            turned = [x * COS - y * SIN, x * SIN + y * COS];
            Vec3::new((x * side) as f32, (y * side) as f32, z as f32)
        })
        .collect()
}

/// The three directions that are nearest to this one.
fn nearest(along: Vec3) -> [u8; 3] {
    let mut best = [(f32::MIN, 0); 3];
    for (direction, i) in directions().iter().zip(0..) {
        let mut it = (direction.dot(along), i);
        for best in &mut best {
            if it.0 > best.0 {
                std::mem::swap(best, &mut it);
            }
        }
    }
    best.map(|it| it.1)
}

fn nearest_table() -> &'static [[u8; 3]] {
    static TABLE: LazyLock<Vec<[u8; 3]>> = LazyLock::new(|| {
        let at = |i: u32| Vec2::new((i % NEAREST) as f32, (i / NEAREST) as f32) + 0.5;
        (0..NEAREST * NEAREST)
            .map(|i| nearest(unfold(at(i) / NEAREST as f32)))
            .collect()
    });
    &TABLE
}

/// For each direction some in the piece of all that is nearest to it.
fn parts() -> &'static [Vec<Vec3>] {
    static PARTS_: LazyLock<Vec<Vec<Vec3>>> = LazyLock::new(|| {
        let mut parts = vec![Vec::new(); DIRECTIONS];
        for along in spread(DIRECTIONS * PARTS) {
            parts[nearest(along)[0] as usize].push(along);
        }
        parts
    });
    &PARTS_
}

/// What a probe met in one direction: how far away (16 bits, [`SKY`] for nothing) with the
/// normal there (8 and 8 on an unfolded octahedron), and the color (8 bits each).
pub type Seen = [u32; 2];

/// Where that is, measured as the probe is, and its normal.
pub(crate) fn place_of(seen: Seen, from: Vec3, direction: usize) -> Option<(Vec3, Vec3)> {
    let distance = seen[0] & 0xffff;
    (distance != SKY).then(|| {
        let along = directions()[direction] * (distance as f32 / STEPS * FAR);
        (from + along, unpack_normal(seen[0] >> 16))
    })
}

/// The probes of a cell, and what each of them sees.
#[derive(Clone, Debug, PartialEq)]
pub struct Probes {
    pub cell: IVec2,
    pub sites: Sites,
    pub seen: Vec<[Seen; DIRECTIONS]>,
}

impl Probes {
    /// Those that `before` has, which are the same where nothing else has changed, are taken
    /// from there.
    pub fn new(cell: IVec2, near: &Near, sites: Sites, before: Option<&Self>) -> Self {
        let look = |at: &IVec3| {
            let known = before.and_then(|it| Some(it.seen[it.sites.find(*at)? as usize]));
            known.unwrap_or_else(|| directions().map(|along| look(near, at.as_vec3(), along)))
        };
        let seen = sites.places().iter().map(look).collect();
        Self { cell, sites, seen }
    }

    /// How much of what each probe sees the sun reaches, 4 bits for a direction. At the middle
    /// of it only, or at all its places.
    pub fn sun(&self, near: &Near, to_sun: Vec3, at_all: bool) -> Vec<[u32; DIRECTIONS / 8]> {
        let of_probe = |(at, seen): (&IVec3, &[Seen; DIRECTIONS])| {
            let mut words = [0; DIRECTIONS / 8];
            for (i, seen) in seen.iter().enumerate() {
                let Some((place, normal)) = place_of(*seen, at.as_vec3(), i) else {
                    continue;
                };
                if normal.dot(to_sun) <= 0.0 {
                    continue;
                }
                let share = match at_all {
                    true => sun_in_part(near, at.as_vec3(), i, place, normal, to_sun),
                    false => 15 * u32::from(!near.is_hit(off(place, normal), to_sun, FAR)),
                };
                words[i / 8] |= share << (i % 8 * 4);
            }
            words
        };
        let all = self.sites.places().iter().zip(&self.seen);
        all.map(of_probe).collect()
    }

    /// Which of the eight probes around each place see it, one bit each, x first and z last.
    /// `all` gives the probes of a cell.
    pub fn seen_by<'a>(&self, all: impl Fn(IVec2) -> Option<&'a Probes>) -> Vec<[u8; DIRECTIONS]> {
        let mut seen_by = vec![[0; DIRECTIONS]; self.seen.len()];
        self.look_again(&mut seen_by, all, |_| true);
        seen_by
    }

    /// The same once more, where probes of these cells came, went or got closer.
    pub fn look_again<'a>(
        &self,
        seen_by: &mut [[u8; DIRECTIONS]],
        all: impl Fn(IVec2) -> Option<&'a Probes>,
        has_changed: impl Fn(IVec2) -> bool,
    ) {
        // What a probe sees is at most this far away, and one probe farther.
        const REACH: i32 = (FAR as i32 - 1) / CELL + 2;
        const SIDE: i32 = 2 * REACH + 1;
        let cell_at = |i: i32| self.cell + IVec2::new(i % SIDE, i / SIDE) - REACH;
        let cells: Vec<_> = (0..SIDE * SIDE).map(|i| all(cell_at(i))).collect();
        let changed: Vec<_> = (0..SIDE * SIDE).map(|i| has_changed(cell_at(i))).collect();
        let index = |cell: IVec2| {
            let at = cell + REACH;
            (at.y * SIDE + at.x) as usize
        };
        for ((at, seen), seen_by) in self.sites.places().iter().zip(&self.seen).zip(seen_by) {
            for (i, (seen, seen_by)) in seen.iter().zip(seen_by).enumerate() {
                let Some((place, normal)) = place_of(*seen, at.as_vec3(), i) else {
                    continue;
                };
                let place = place + normal * OFF;
                // The probes around a place can be of up to four cells.
                let first = cell_of(place - BLOCK as f32);
                let last = cell_of(place + BLOCK as f32);
                let is_same = |cell: IVec2| !changed[index(cell)];
                let corners = [
                    first,
                    last,
                    IVec2::new(first.x, last.y),
                    IVec2::new(last.x, first.y),
                ];
                if !corners.into_iter().all(is_same) {
                    *seen_by = who_sees(&|cell| cells[index(cell)], place);
                }
            }
        }
    }
}

fn look(near: &Near, from: Vec3, along: Vec3) -> Seen {
    let Some(hit) = near.first_hit(from, along, FAR) else {
        return [SKY, 0];
    };
    let [normal, color] = near.look(hit);
    let distance = (hit.distance / FAR * STEPS + 0.5) as u32;
    [distance | normal << 16, color]
}

fn off(place: Vec3, normal: Vec3) -> Vec3 {
    place + normal * 0.01
}

/// The same in 15ths, at some places around the one that the probe met.
fn sun_in_part(
    near: &Near,
    from: Vec3,
    direction: usize,
    place: Vec3,
    normal: Vec3,
    to_sun: Vec3,
) -> u32 {
    let (mut lit, mut of) = (0, 0);
    let above = normal.dot(place - from);
    for along in &parts()[direction] {
        let far = above / normal.dot(*along);
        if !(0.0..1000.0).contains(&far) {
            continue;
        }
        let at = off(from + *along * far, normal);
        let way = at - from;
        let length = way.length();
        // The plane goes on behind the next wall.
        if near.is_hit(from, way / length, length) {
            continue;
        }
        of += 1;
        lit += u32::from(!near.is_hit(at, to_sun, FAR));
    }
    (lit * 15 + of / 2).checked_div(of).unwrap_or(0)
}

/// By what the probes around a place have met in the directions next to it.
fn who_sees<'a>(all: &impl Fn(IVec2) -> Option<&'a Probes>, at: Vec3) -> u8 {
    let cube = at.floor().as_ivec3();
    let of_site = |at: IVec3| at.truncate().div_euclid(IVec2::splat(CELL));
    let corner_of = |cell: IVec2| (cell * CELL).extend(0);
    let cell = of_site(cube);
    let Some(apart) = all(cell).and_then(|it| it.sites.apart(cube - corner_of(cell))) else {
        return 0;
    };
    let size = apart as i32;
    let behind = if apart == Apart::Four {
        BEHIND_FOUR
    } else {
        BEHIND
    };
    let first = cube.div_euclid(IVec3::splat(size)) * size;
    let sees = |i: i32| {
        let site = first + IVec3::new(i & 1, i >> 1 & 1, i >> 2) * size;
        let cell = of_site(site);
        let probes = all(cell)?;
        let seen = &probes.seen[probes.sites.find(site - corner_of(cell))? as usize];
        let from = site.as_vec3();
        let texel = fold((at - from).normalize_or(Vec3::Z)) * NEAREST as f32;
        let texel = texel.as_uvec2().min(UVec2::splat(NEAREST - 1));
        let nearest = nearest_table()[(texel.y * NEAREST + texel.x) as usize];
        let is_before = |i: u8| {
            let met = place_of(seen[i as usize], from, i as usize);
            met.is_none_or(|(place, normal)| normal.dot(at - place) > -behind)
        };
        Some(nearest.into_iter().all(is_before))
    };
    (0..8).fold(0, |bits, i| bits | u8::from(sees(i) == Some(true)) << i)
}
