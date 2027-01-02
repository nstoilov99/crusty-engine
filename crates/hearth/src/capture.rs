//! What the probes of a cell see, and how much of that the sun reaches.

use crate::places::{Sites, BLOCK};
use crate::scene::{cell_of, unfold, unpack_normal, Near, CELL};
use glam::{IVec2, IVec3, Vec2, Vec3};
use std::sync::LazyLock;

/// A probe looks in so many directions, the same for all.
pub const DIRECTIONS: usize = 64;
/// What is farther away, in metres, no probe sees.
pub const FAR: f32 = 192.0;
/// In the place of a distance, where a direction goes to the sky.
pub const SKY: u32 = 0xffff;
/// Distances are kept in so many steps of 3 mm.
const STEPS: f32 = 65_534.0;
/// About so many places in the piece of all directions that one stands for, for the sun.
const PARTS: usize = 8;
/// So far off a surface is the place that probes are looked for around.
pub(crate) const OFF: f32 = 0.03;
/// Spread evenly.
pub fn directions() -> &'static [Vec3; DIRECTIONS] {
    static DIRECTIONS_: LazyLock<[Vec3; DIRECTIONS]> =
        LazyLock::new(|| spread(DIRECTIONS).try_into().expect("as many"));
    &DIRECTIONS_
}

/// Rings of four, each lower than the last and turned on by the golden part of a quarter. So they
/// are the same from four sides: few of them go through a window, and which ones they are decides
/// how bright the room is. Turned step by step, as a sine is not the same on every system.
fn spread(count: usize) -> Vec<Vec3> {
    const COS: f64 = 0.825_340_805_389_046_6;
    const SIN: f64 = 0.564_634_886_417_550_2;
    let mut turned = [1.0, 0.0];
    let rings = count / 4;
    (0..rings)
        .flat_map(|i| {
            let z = 1.0 - (2.0 * i as f64 + 1.0) / rings as f64;
            let side = (1.0 - z * z).sqrt();
            let [x, y] = turned;
            turned = [x * COS - y * SIN, x * SIN + y * COS];
            let (x, y, z) = ((x * side) as f32, (y * side) as f32, z as f32);
            [[x, y], [-y, x], [-x, -y], [y, -x]].map(|[x, y]| Vec3::new(x, y, z))
        })
        .collect()
}

/// An unfolded octahedron has so many squares along each side in [`nearest`].
pub const NEAREST: usize = 32;

/// For each square of an unfolded octahedron the three directions nearest to its middle, 8 bits
/// each.
pub fn nearest() -> Vec<u32> {
    let of_square = |i: usize| {
        let at = Vec2::new((i % NEAREST) as f32, (i / NEAREST) as f32) + 0.5;
        let along = unfold(at / NEAREST as f32);
        let mut near = [(f32::MIN, 0); 3];
        for (i, direction) in (0..).zip(directions()) {
            let mut it = (direction.dot(along), i);
            for near in &mut near {
                if it.0 > near.0 {
                    std::mem::swap(near, &mut it);
                }
            }
        }
        near[0].1 | near[1].1 << 8 | near[2].1 << 16
    };
    (0..NEAREST * NEAREST).map(of_square).collect()
}

/// For each direction some in the piece of all that is nearest to it: five to ten.
fn parts() -> &'static [Vec<Vec3>] {
    static PARTS_: LazyLock<Vec<Vec<Vec3>>> = LazyLock::new(|| {
        let mut parts = vec![Vec::new(); DIRECTIONS];
        for along in spread(DIRECTIONS * PARTS) {
            let mut nearest = (f32::MIN, 0);
            for (i, direction) in directions().iter().enumerate() {
                let close = direction.dot(along);
                if close > nearest.0 {
                    nearest = (close, i);
                }
            }
            parts[nearest.1].push(along);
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
        let along = directions()[direction] * (distance as f32 * (FAR / STEPS));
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
    /// Those that `before` has are taken from there. Only for a cell that gets closer probes, and
    /// not where anything around it has come, gone or changed since.
    pub fn new(cell: IVec2, near: &Near, sites: Sites, before: Option<&Self>) -> Self {
        let look = |at: &IVec3| {
            let known = before.and_then(|it| Some(it.seen[it.sites.find(*at)? as usize]));
            known.unwrap_or_else(|| directions().map(|along| look(near, at.as_vec3(), along)))
        };
        let seen = sites.places().iter().map(look).collect();
        Self { cell, sites, seen }
    }

    /// How much of what each probe sees the sun reaches, 4 bits for a direction. At the middle
    /// of it only, or at all its places. What `near` does not have throws no shadow.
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
    /// `all` gives the places of a cell's probes.
    pub fn seen_by<'a>(
        &self,
        near: &Near,
        all: impl Fn(IVec2) -> Option<&'a Sites>,
    ) -> Vec<[u8; DIRECTIONS]> {
        let mut seen_by = vec![[0; DIRECTIONS]; self.seen.len()];
        self.look_again(&mut seen_by, near, all, |_| true);
        seen_by
    }

    /// The same once more, where probes of these cells came, went or got closer.
    pub fn look_again<'a>(
        &self,
        seen_by: &mut [[u8; DIRECTIONS]],
        near: &Near,
        all: impl Fn(IVec2) -> Option<&'a Sites>,
        has_changed: impl Fn(IVec2) -> bool,
    ) {
        // What a probe sees is at most this far away, and one probe farther.
        const REACH: i32 = (FAR as i32 - 1) / CELL + 2;
        const SIDE: i32 = 2 * REACH + 1;
        let cells = (0..SIDE * SIDE).map(|i| self.cell + IVec2::new(i % SIDE, i / SIDE) - REACH);
        let cells: Vec<_> = cells.map(|it| (all(it), has_changed(it))).collect();
        let cell_at = |cell: IVec2| {
            let at = cell + REACH;
            cells[(at.y * SIDE + at.x) as usize]
        };
        for ((at, seen), seen_by) in self.sites.places().iter().zip(&self.seen).zip(seen_by) {
            for (i, (seen, seen_by)) in seen.iter().zip(seen_by).enumerate() {
                let Some((place, normal)) = place_of(*seen, at.as_vec3(), i) else {
                    continue;
                };
                let place = place + normal * OFF;
                // The probes around a place can be of up to four cells.
                let far = BLOCK as f32;
                let corners = [[-far, -far], [far, -far], [-far, far], [far, far]];
                let corners = corners.map(|[x, y]| cell_of(place + Vec3::new(x, y, 0.0)));
                if corners.into_iter().any(|it| cell_at(it).1) {
                    *seen_by = who_sees(near, &|cell| cell_at(cell).0, place, normal);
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
        if !(0.0..FAR).contains(&far) {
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

/// The probes around a place that nothing stands before.
fn who_sees<'a>(
    near: &Near,
    all: &impl Fn(IVec2) -> Option<&'a Sites>,
    place: Vec3,
    normal: Vec3,
) -> u8 {
    let cube = place.floor().as_ivec3();
    let of_site = |at: IVec3| at.truncate().div_euclid(IVec2::splat(CELL));
    let corner_of = |cell: IVec2| (cell * CELL).extend(0);
    let cell = of_site(cube);
    let Some(apart) = all(cell).and_then(|it| it.apart(cube - corner_of(cell))) else {
        return 0;
    };
    let size = apart as i32;
    let first = cube.div_euclid(IVec3::splat(size)) * size;
    let sees = |i: &i32| {
        let site = first + IVec3::new(i & 1, i >> 1 & 1, i >> 2) * size;
        let way = site.as_vec3() - place;
        let cell = of_site(site);
        let length = way.length();
        normal.dot(way) > 0.0
            && all(cell).is_some_and(|it| it.find(site - corner_of(cell)).is_some())
            && !near.is_hit(place, way / length, length)
    };
    (0..8).filter(sees).fold(0, |bits, i| bits | 1 << i)
}
