//! Spike of M20.2, thrown away: light probes on the CPU, against the reference.

use super::light::{points_in_room, room, Scene, HOURS};
use super::points::Probe;
use super::Stage;
use crate::engine::ecs::components::MeshRenderer;
use crate::engine::ecs::hierarchy::get_world_transform;
use glam::{IVec3, Vec3};
use light_trace::{luminance, Lamp, Light, Point, Tree};
use rayon::prelude::*;
use std::collections::HashMap;
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq)]
enum See {
    /// Everything, through walls too.
    All,
    /// A ray from the probe to the place.
    Ray,
    /// The captured distance in the nearest direction.
    Nearest,
    /// The planes of what the nearest directions met.
    Planes(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Keep {
    Sh4,
    Sh9,
    /// Irradiance in so many directions along each side of an octahedron.
    Octa(usize),
}

#[derive(Clone, Copy, Debug)]
struct Way {
    directions: usize,
    /// The directions are the texels of an octahedron.
    octa: bool,
    near: f32,
    keep: Keep,
    see: See,
    /// Off the surface, in metres.
    off: f32,
    /// A probe behind the surface counts by the square of (cosine + 1) / 2, or only if it is
    /// before it.
    wrap: bool,
}

const WIDE: f32 = 4.0;
const FAR: f64 = 192.0;

struct Site {
    place: Vec3,
    is_solid: bool,
    /// Its directions are turned by this.
    turn: glam::Quat,
}

#[derive(Clone, Copy)]
struct Seen {
    distance: f32,
    place: Vec3,
    /// Towards the probe.
    normal: Vec3,
    color: Vec3,
}

struct Volume {
    way: Way,
    sites: Vec<Site>,
    near: HashMap<IVec3, u32>,
    wide: HashMap<IVec3, u32>,
    directions: Vec<Vec3>,
    /// For each site and direction; `None` is the sky.
    seen: Vec<Option<Seen>>,
}

/// Probes around a place, and what each counts.
#[derive(Clone, Copy, Default)]
struct Around([(u32, f32); 8], [f32; 8], [f32; 6]);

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

/// What stands on the ground, as boxes that do not touch.
fn built(scene: &Scene) -> Vec<(Vec3, Vec3)> {
    let mut boxes: Vec<(Vec3, Vec3)> = Vec::new();
    for (entity, it) in scene.world.query::<&MeshRenderer>().iter() {
        let model = get_world_transform(&scene.world, entity);
        let half = if it.mesh_path.ends_with(".mesh") { 0.6 } else { 0.5 };
        let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
        for i in 0..8 {
            let corner = Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32) * 2.0 - 1.0;
            let at = model.transform_point3(corner * half);
            (low, high) = (low.min(at), high.max(at));
        }
        // The ground.
        if (high - low).truncate().min_element() < 64.0 {
            boxes.push((low, high));
        }
    }
    loop {
        let touch = (0..boxes.len())
            .flat_map(|a| (a + 1..boxes.len()).map(move |b| (a, b)))
            .find(|(a, b)| {
                let (a, b) = (boxes[*a], boxes[*b]);
                a.0.cmple(b.1).all() && b.0.cmple(a.1).all()
            });
        let Some((a, b)) = touch else {
            return boxes;
        };
        let other = boxes.swap_remove(b);
        boxes[a] = (boxes[a].0.min(other.0), boxes[a].1.max(other.1));
    }
}

impl Volume {
    fn new(scene: &Scene, way: Way, points: &[Point], low: f32) -> Self {
        let mut sites = Vec::new();
        let (mut near, mut wide) = (HashMap::new(), HashMap::new());
        let mut add = |all: &mut HashMap<IVec3, u32>, at: IVec3, apart: f32| {
            all.entry(at).or_insert_with(|| {
                sites.push(at.as_vec3() * apart);
                sites.len() as u32 - 1
            });
        };
        for (from, to) in built(scene) {
            let from = ((from.max(Vec3::new(-1e6, -1e6, low)) - 1.0) / way.near).floor().as_ivec3();
            let to = ((to + 1.0) / way.near).ceil().as_ivec3();
            for z in from.z..=to.z {
                for y in from.y..=to.y {
                    for x in from.x..=to.x {
                        add(&mut near, IVec3::new(x, y, z), way.near);
                    }
                }
            }
        }
        // Around the points, and what light reaches them from.
        let (mut min, mut max) = (Vec3::MAX, Vec3::MIN);
        for point in points {
            (min, max) = (min.min(point.position), max.max(point.position));
        }
        let from = ((min - 40.0) / WIDE).floor().as_ivec3();
        let to = ((max + 40.0) / WIDE).ceil().as_ivec3();
        let first = (low / WIDE).floor() as i32;
        for y in from.y..=to.y {
            for x in from.x..=to.x {
                for z in first..first + 4 {
                    add(&mut wide, IVec3::new(x, y, z), WIDE);
                }
            }
        }
        let tree = &scene.tree;
        let sites: Vec<Site> = sites
            .into_par_iter()
            .map(|place| Site {
                place,
                is_solid: is_solid(tree, place),
                turn: turn(place),
            })
            .collect();
        let directions = match way.octa {
            true => {
                let side = way.directions.isqrt();
                (0..side * side)
                    .map(|i| unfold(((i % side) as f32 + 0.5) / side as f32, ((i / side) as f32 + 0.5) / side as f32))
                    .collect()
            }
            false => spread(way.directions),
        };
        let seen = sites
            .par_iter()
            .flat_map_iter(|site| {
                directions.iter().map(|along| {
                    let along = &(site.turn * *along);
                    if site.is_solid {
                        return None;
                    }
                    let from = site.place.as_dvec3();
                    let hit = tree.first_hit(from, *along, FAR)?;
                    let triangle = tree.triangles()[hit.triangle as usize];
                    let [a, b, c] = triangle.corners;
                    let normal = (c - a).cross(b - a).normalize();
                    Some(Seen {
                        distance: hit.distance as f32,
                        place: site.place + *along * hit.distance as f32,
                        normal: if hit.front { normal } else { -normal },
                        color: triangle.color,
                    })
                })
            })
            .collect();
        Self {
            way,
            sites,
            near,
            wide,
            directions,
            seen,
        }
    }

    fn around(&self, tree: &Tree, place: Vec3, normal: Vec3) -> Around {
        let at = place + normal * self.way.off;
        for (all, apart) in [(&self.near, self.way.near), (&self.wide, WIDE)] {
            let cell = (at / apart).floor();
            let within = at / apart - cell;
            let corner = |i: i32| IVec3::new(i & 1, i >> 1 & 1, i >> 2);
            let sites: Option<Vec<u32>> = (0..8)
                .map(|i| all.get(&(cell.as_ivec3() + corner(i))).copied())
                .collect();
            let Some(sites) = sites else {
                continue;
            };
            let mut around = Around::default();
            for axis in 0..3 {
                around.2[axis * 2] = normal[axis].max(0.0).powi(2);
                around.2[axis * 2 + 1] = normal[axis].min(0.0).powi(2);
            }
            let mut sum = 0.0;
            for (i, site) in (0..).zip(sites) {
                let it = &self.sites[site as usize];
                if it.is_solid {
                    continue;
                }
                let part = corner(i).as_vec3();
                let share = (part * within + (1.0 - part) * (1.0 - within)).to_array();
                let mut weight: f32 = share.iter().product();
                let facing = (it.place - at).normalize_or_zero().dot(normal);
                weight *= match self.way.wrap {
                    true => ((facing + 1.0) / 2.0).powi(2) + 0.05,
                    false => f32::from(facing > 0.0),
                };
                if weight > 0.0 && self.sees(tree, site, at) {
                    around.0[i as usize] = (site, weight);
                    around.1[i as usize] = (it.place - place).dot(normal).clamp(-1.0, 1.0);
                    sum += weight;
                }
            }
            if sum > 1e-4 {
                around.0.iter_mut().for_each(|it| it.1 /= sum);
                return around;
            }
        }
        Around::default()
    }

    fn sees(&self, tree: &Tree, site: u32, at: Vec3) -> bool {
        let from = self.sites[site as usize].place;
        let seen = &self.seen[site as usize * self.way.directions..][..self.way.directions];
        let way = at - from;
        let along = self.sites[site as usize].turn.inverse() * way.normalize_or_zero();
        match self.way.see {
            See::All => true,
            See::Ray => !tree.is_hit(from.as_dvec3(), way, 1.0),
            See::Nearest => self.nearest::<1>(along).iter().all(|i| {
                seen[*i].is_none_or(|it| way.length() < it.distance + 0.05)
            }),
            See::Planes(4) if self.way.octa => {
                let side = self.way.directions.isqrt() as i32;
                let [x, y] = fold(along).map(|it| (it * side as f32 - 0.5).floor() as i32);
                [(0, 0), (1, 0), (0, 1), (1, 1)].iter().all(|(dx, dy)| {
                    let i = wrapped(x + dx, y + dy, side);
                    seen[i].is_none_or(|it| it.normal.dot(at - it.place) > -0.02)
                })
            }
            See::Planes(count) => self.nearest::<8>(along)[..count]
                .iter()
                .all(|i| seen[*i].is_none_or(|it| it.normal.dot(at - it.place) > -0.02)),
        }
    }

    fn nearest<const N: usize>(&self, along: Vec3) -> [usize; N] {
        let mut best = [(f32::MIN, 0); N];
        for (i, direction) in self.directions.iter().enumerate() {
            let mut it = (direction.dot(along), i);
            for best in &mut best {
                if it.0 > best.0 {
                    std::mem::swap(best, &mut it);
                }
            }
        }
        best.map(|it| it.1)
    }
}

/// One of many, by the place.
fn turn(place: Vec3) -> glam::Quat {
    let turns = number("TURNS", 0.0) as u32;
    if turns == 0 {
        return glam::Quat::IDENTITY;
    }
    let at = place.round().as_ivec3().as_uvec3();
    let mut mixed = at.x.wrapping_mul(0x8da6_b343) ^ at.y.wrapping_mul(0xd816_3841) ^ at.z.wrapping_mul(0xcb1a_b31f);
    mixed = (mixed ^ mixed >> 15).wrapping_mul(0x2c1b_3c6d);
    mixed = (mixed ^ mixed >> 12).wrapping_mul(0x297a_2d39);
    let it = ((mixed ^ mixed >> 15) % turns) as f32 + 0.5;
    // Spread evenly over all turns (Alexa, "Super-Fibonacci spirals").
    let share = it / turns as f32;
    let (r, big) = (share.sqrt(), (1.0 - share).sqrt());
    let (a, b) = ((2.0 * PI * it / 2f32.sqrt()).sin_cos(), (2.0 * PI * it / 1.533_751_2).sin_cos());
    glam::Quat::from_xyzw(r * a.0, r * a.1, big * b.0, big * b.1).normalize()
}

/// A texel of an octahedron, also one beyond its edge, which folds over.
fn wrapped(mut x: i32, mut y: i32, side: i32) -> usize {
    if x < 0 || x >= side {
        x = x.clamp(0, side - 1);
        y = side - 1 - y;
    }
    if y < 0 || y >= side {
        y = y.clamp(0, side - 1);
        x = side - 1 - x;
    }
    (y * side + x) as usize
}

/// On something or in it, too: 2 cm off.
fn is_solid(tree: &Tree, place: Vec3) -> bool {
    let close = Vec3::AXES
        .iter()
        .any(|along| tree.is_hit((place - *along * 0.02).as_dvec3(), *along, 0.04));
    close || tree.is_inside(place)
}

/// The nine functions in a direction.
fn harmonics(d: Vec3) -> [f32; 9] {
    [
        0.282_095,
        0.488_603 * d.y,
        0.488_603 * d.z,
        0.488_603 * d.x,
        1.092_548 * d.x * d.y,
        1.092_548 * d.y * d.z,
        0.315_392 * (3.0 * d.z * d.z - 1.0),
        1.092_548 * d.x * d.z,
        0.546_274 * (d.x * d.x - d.y * d.y),
    ]
}

fn unfold(x: f32, y: f32) -> Vec3 {
    let (x, y) = (x * 2.0 - 1.0, y * 2.0 - 1.0);
    let z = 1.0 - x.abs() - y.abs();
    let (x, y) = match z < 0.0 {
        true => ((1.0 - y.abs()) * x.signum(), (1.0 - x.abs()) * y.signum()),
        false => (x, y),
    };
    Vec3::new(x, y, z).normalize()
}

fn fold(d: Vec3) -> [f32; 2] {
    let d = d / (d.x.abs() + d.y.abs() + d.z.abs());
    let (x, y) = match d.z < 0.0 {
        true => ((1.0 - d.y.abs()) * d.x.signum(), (1.0 - d.x.abs()) * d.y.signum()),
        false => (d.x, d.y),
    };
    [x * 0.5 + 0.5, y * 0.5 + 0.5]
}

impl Keep {
    /// For each direction that light comes from, what it adds to each of the numbers kept.
    fn gather(self, directions: &[Vec3], angles: &[f32]) -> Vec<Vec<f32>> {
        let angle = |d: &Vec3| angles[directions.iter().position(|it| it == d).expect("one")];
        // Of the irradiance over pi.
        let bands = [1.0, 2.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0, 0.25, 0.25, 0.25, 0.25, 0.25];
        let harmonic = |count: usize| {
            let of = |d: &Vec3| {
                let each = angle(d);
                let all = harmonics(*d).into_iter().zip(bands).take(count);
                all.map(|(it, band)| it * band * each).collect()
            };
            directions.iter().map(of).collect()
        };
        match self {
            Self::Sh4 => harmonic(4),
            Self::Sh9 => harmonic(9),
            Self::Octa(side) => {
                let texel = |i: usize| {
                    unfold((i % side) as f32 / (side - 1) as f32, (i / side) as f32 / (side - 1) as f32)
                };
                let texels: Vec<Vec3> = (0..side * side).map(texel).collect();
                let sums: Vec<f32> = texels
                    .iter()
                    .map(|t| directions.iter().map(|d| d.dot(*t).max(0.0)).sum())
                    .collect();
                let of = |d: &Vec3| {
                    let all = texels.iter().zip(&sums);
                    all.map(|(t, sum)| d.dot(*t).max(0.0) / sum).collect()
                };
                directions.iter().map(of).collect()
            }
        }
    }

    /// What each of the numbers counts for a surface with this normal.
    fn read(self, normal: Vec3) -> Vec<f32> {
        match self {
            Self::Sh4 => harmonics(normal)[..4].to_vec(),
            Self::Sh9 => harmonics(normal).to_vec(),
            Self::Octa(side) => {
                let [x, y] = fold(normal).map(|it| it * (side - 1) as f32);
                let (left, low) = ((x as usize).min(side - 2), (y as usize).min(side - 2));
                let (a, b) = (x - left as f32, y - low as f32);
                let mut all = vec![0.0; side * side];
                for (dx, dy, share) in [
                    (0, 0, (1.0 - a) * (1.0 - b)),
                    (1, 0, a * (1.0 - b)),
                    (0, 1, (1.0 - a) * b),
                    (1, 1, a * b),
                ] {
                    all[(low + dy) * side + left + dx] = share;
                }
                all
            }
        }
    }

    fn count(self) -> usize {
        match self {
            Self::Sh4 => 4,
            Self::Sh9 => 9,
            Self::Octa(side) => side * side,
        }
    }
}

/// All that does not depend on the hour.
struct Lit<'a> {
    volume: &'a Volume,
    /// Of each site, or of all at once.
    gather: Vec<Vec<Vec<f32>>>,
    /// For each of `seen`.
    around: Vec<(Around, Vec<f32>)>,
    openings: Vec<Option<(f32, Vec3)>>,
}

impl<'a> Lit<'a> {
    fn new(volume: &'a Volume, tree: &Tree) -> Self {
        let keep = volume.way.keep;
        let around = volume.seen.par_iter().map(|seen| match seen {
            Some(it) => (volume.around(tree, it.place, it.normal), keep.read(it.normal)),
            None => (Around::default(), Vec::new()),
        });
        Self {
            volume,
            gather: {
                let angles = angles(volume);
                let of = |site: &Site| {
                    let all: Vec<Vec3> = volume.directions.iter().map(|it| site.turn * *it).collect();
                    keep.gather(&all, &angles)
                };
                match number("TURNS", 0.0) > 0.0 {
                    true => volume.sites.par_iter().map(of).collect(),
                    false => vec![keep.gather(&volume.directions, &angles)],
                }
            },
            around: around.collect(),
            openings: openings(volume),
        }
    }

    /// Adds what arrives at a surface at the probe that faces along each axis, and at one that
    /// lies `SHIFT` behind it.
    fn shifted(&self, this: usize, light: f32, before: &mut [f32; 6], after: &mut [f32; 6]) {
        let count = self.volume.directions.len();
        let along = self.volume.sites[this / count].turn * self.volume.directions[this % count];
        for i in 0..6 {
            let axis = if i % 2 == 0 { Vec3::AXES[i / 2] } else { -Vec3::AXES[i / 2] };
            let facing = along.dot(axis);
            before[i] += light * facing.max(0.0);
            if let Some((distance, normal)) = self.openings[this] {
                // Through a window, whose frame is there.
                let way = along * distance + axis * SHIFT;
                let far = way.length();
                let turned = (-way.dot(normal) / far).max(0.0);
                let was = (-along.dot(normal)).max(0.1);
                let wide = ((distance / far).powi(2) * turned / was).min(4.0);
                after[i] += light * way.dot(axis).max(0.0) / far * wide;
                continue;
            }
            let Some(it) = &self.volume.seen[this] else {
                after[i] += light * facing.max(0.0);
                continue;
            };
            let way = along * it.distance + axis * SHIFT;
            let far = way.length();
            let turned = (-way.dot(it.normal) / far).max(0.0);
            let was = (-along.dot(it.normal)).max(0.1);
            let wide = (it.distance / far).powi(2) * turned / was;
            after[i] += light * way.dot(axis).max(0.0) / far * wide.min(4.0);
        }
    }

    /// What the probes keep after so many rounds, and by how much the last one changed the mean.
    /// `sun` is how much of it each of `seen` gets, `sky` what comes from each direction.
    fn rounds(&self, sun: &[Vec3], sky: &[Vec3], rounds: usize) -> (Kept, f32) {
        let count = self.volume.way.keep.count();
        let directions = self.volume.way.directions;
        let mut kept = Kept {
            light: vec![Vec3::ZERO; self.volume.sites.len() * count],
            slopes: vec![[0.0; 6]; self.volume.sites.len()],
        };
        let mut change = 0.0;
        let most = number("MOST", 1.0);
        for _ in 0..rounds {
            let sites = self.volume.sites.par_iter().enumerate();
            let new: Vec<(Vec<Vec3>, [f32; 6])> = sites
                .map(|(number, site)| {
                    let mut before = [0.0; 6];
                    let mut after = [0.0; 6];
                    let mut sum = vec![Vec3::ZERO; count];
                    if !site.is_solid {
                        let gather = &self.gather[number * usize::from(self.gather.len() > 1)];
                        for i in 0..directions {
                            let this = number * directions + i;
                            let light = match &self.volume.seen[this] {
                                None => sky[this],
                                Some(it) => {
                                    let (around, read) = &self.around[this];
                                    it.color * (sun[this] + from(around, read, &kept))
                                }
                            };
                            self.shifted(this, luminance(light), &mut before, &mut after);
                            for (sum, share) in sum.iter_mut().zip(&gather[i]) {
                                *sum += light * *share;
                            }
                        }
                    }
                    let slope = |i: usize| match before[i] > 1e-9 {
                        true => (after[i] / before[i]).clamp(0.1, most).ln() / SHIFT,
                        false => 0.0,
                    };
                    (sum, std::array::from_fn(slope))
                })
                .collect();
            let slopes = new.iter().map(|it| it.1).collect();
            let new: Vec<Vec3> = new.into_iter().flat_map(|it| it.0).collect();
            let total = |all: &[Vec3]| {
                all.iter().step_by(count).map(|it| luminance(*it)).sum::<f32>()
            };
            change = 1.0 - total(&kept.light) / total(&new).max(1e-9);
            kept = Kept { light: new, slopes };
        }
        (kept, change)
    }
}

/// For each of `seen` the distance of the opening that it was seen through: what lies farther
/// than that and hangs together is at most a part of all directions.
fn openings(volume: &Volume) -> Vec<Option<(f32, Vec3)>> {
    let count = volume.directions.len();
    let most = count / std::env::var("OPEN").map_or(1_000_000, |it| it.parse().expect("a number"));
    let beside: Vec<[usize; 7]> = volume.directions.iter().map(|it| volume.nearest::<7>(*it)).collect();
    let of_site = |(site, seen): (usize, &[Option<Seen>])| -> Vec<Option<(f32, Vec3)>> {
        let turn = volume.sites[site].turn;
        let far = |i: usize| seen[i].map_or(f32::INFINITY, |it| it.distance);
        let mut steps: Vec<f32> = (0..count).map(far).filter(|it| it.is_finite()).collect();
        steps.sort_by(f32::total_cmp);
        let mut found = vec![None; count];
        for step in steps {
            let mut done = vec![false; count];
            for first in 0..count {
                if done[first] || far(first) <= step || found[first].is_some() {
                    continue;
                }
                let mut all = vec![first];
                done[first] = true;
                let mut at = 0;
                let mut frame: Vec<(f32, Vec3)> = Vec::new();
                while at < all.len() {
                    for other in beside[all[at]] {
                        if !done[other] && far(other) > step {
                            done[other] = true;
                            all.push(other);
                        }
                        if let Some(it) = seen[other].filter(|it| it.distance <= step) {
                            frame.push((it.distance, it.normal));
                        }
                    }
                    at += 1;
                }
                if all.len() <= most {
                    // A wall that only lies farther than the one beside it is no opening.
                    // The wall that most of the frame is in.
                    let like = |of: Vec3| frame.iter().filter(|it| it.1.dot(of) > 0.9).count();
                    let Some(wall) = frame.iter().map(|it| it.1).max_by_key(|it| like(*it)) else {
                        continue;
                    };
                    for i in all {
                        // Where the ray crosses that wall.
                        let (distance, _) =
                            *frame.iter().find(|it| it.1 == wall).expect("one of them");
                        let facing = -(turn * volume.directions[i]).dot(wall);
                        if far(i) > step * 1.5 && facing > 0.05 {
                            found[i] = Some((distance, wall));
                        }
                    }
                }
            }
        }
        found
    };
    volume.seen.par_chunks(count).enumerate().flat_map_iter(of_site).collect()
}

fn number(name: &str, otherwise: f32) -> f32 {
    std::env::var(name).map_or(otherwise, |it| it.parse().expect("a number"))
}

const SHIFT: f32 = 0.5;

struct Kept {
    light: Vec<Vec3>,
    /// The logarithm of how much more there is a metre further back, along each axis.
    slopes: Vec<[f32; 6]>,
}

/// Mixed as their roots, so that a bright one beside dark ones counts less.
fn from(around: &Around, read: &[f32], kept: &Kept) -> Vec3 {
    static ROOT: std::sync::LazyLock<[f32; 2]> = std::sync::LazyLock::new(|| {
        ["ROOT", "SLOPE"].map(|name| {
            std::env::var(name).map_or(1.0, |it| it.parse().expect("a number"))
        })
    });
    let [root, slope] = *ROOT;
    let mut sum = Vec3::ZERO;
    for (i, (site, weight)) in around.0.into_iter().enumerate() {
        if weight > 0.0 {
            let numbers = &kept.light[site as usize * read.len()..][..read.len()];
            let one: Vec3 = numbers.iter().zip(read).map(|(it, share)| *it * *share).sum();
            let slopes = &kept.slopes[site as usize];
            let steep: f32 = slopes.iter().zip(&around.2).map(|(a, b)| a * b).sum();
            let there = (steep * around.1[i] * slope).exp();
            sum += (one.max(Vec3::ZERO) * there).powf(1.0 / root) * weight;
        }
    }
    sum.powf(root)
}

/// Of a scene at an hour, kept in a file: it takes long.
fn reference(name: &str, scene: &Scene, points: &[Point], hour: f32, most: u32) -> Vec<Vec3> {
    let folder = std::path::PathBuf::from(std::env::var("SPIKE").expect("a folder"));
    let file = folder.join(format!("{name}_{hour}_{}.txt", points.len()));
    if let Ok(text) = std::fs::read_to_string(&file) {
        let numbers: Vec<f32> = text.split_whitespace().map(|it| it.parse().expect("a number")).collect();
        return numbers.chunks(3).map(Vec3::from_slice).collect();
    }
    let found = scene.lit(hour, |light| scene.tree.reference(light, points, 0.01, most));
    println!("{name} {hour}: reference {} samples, {} off", found.samples, found.change);
    let text: Vec<String> = found.indirect.iter().map(|it| format!("{} {} {}", it.x, it.y, it.z)).collect();
    std::fs::write(file, text.join("\n")).expect("written");
    found.indirect
}

struct Case {
    name: &'static str,
    scene: Scene,
    points: Vec<Point>,
    /// The height of the ground.
    low: f32,
}

fn rooms() -> Case {
    Case {
        name: "closed",
        scene: Scene::read("scenes/closed_rooms.scene"),
        points: (0..3).flat_map(|i| points_in_room(i).into_iter().step_by(3)).collect(),
        low: -0.2,
    }
}

fn window() -> Case {
    let scene = Scene::read("scenes/window_room.scene");
    let inside = |at: Vec3| at.x.abs() < 2.51 && at.y.abs() < 2.51 && (-0.01..3.01).contains(&at.z);
    let points = scene.tree.points(0.35).into_iter().filter(|it| inside(it.position)).collect();
    Case {
        name: "window",
        scene,
        points,
        low: -0.2,
    }
}

fn houses() -> Case {
    let scene = Scene::read("scenes/houses.scene");
    let near = |it: &Point| {
        let at = it.position;
        (-20.0..48.0).contains(&at.x) && (-20.0..34.0).contains(&at.y) && at.z > -0.1
    };
    let points = scene.tree.points(2.0).into_iter().filter(near).collect();
    Case {
        name: "houses",
        scene,
        points,
        low: 0.0,
    }
}

fn try_it(case: &Case, way: Way) {
    let start = std::time::Instant::now();
    let Case { scene, points, .. } = case;
    let volume = Volume::new(scene, way, points, case.low);
    let solid = volume.sites.iter().filter(|it| it.is_solid).count();
    let lit = Lit::new(&volume, &scene.tree);
    let lost = lit.around.iter().filter(|it| !it.1.is_empty() && it.0 .0.iter().all(|it| it.1 == 0.0)).count();
    let at_points: Vec<_> = points
        .par_iter()
        .map(|it| (volume.around(&scene.tree, it.position, it.normal), way.keep.read(it.normal)))
        .collect();
    let unlit = at_points.iter().filter(|it| it.0 .0.iter().all(|it| it.1 == 0.0)).count();
    println!(
        "{} {way:?}\n  {} near, {} wide, {solid} solid; without a probe: {unlit} of {} points, {lost} of {} seen; {:.1} s",
        case.name,
        volume.near.len(),
        volume.wide.len(),
        points.len(),
        volume.seen.iter().flatten().count(),
        start.elapsed().as_secs_f32()
    );
    for hour in HOURS {
        let (_, light) = scene.sky_at(hour);
        let to_sun = light.path.to_sun;
        let sky = sky_of(&volume, |it| scene.air.onto_surfaces(&light, it));
        let sun: Vec<Vec3> = volume
            .seen
            .par_iter()
            .map(|seen| {
                let Some(it) = seen else {
                    return Vec3::ZERO;
                };
                let facing = it.normal.dot(to_sun);
                let from = (it.place + it.normal * 1e-3).as_dvec3();
                match facing > 0.0 && !scene.tree.is_hit(from, to_sun, f64::INFINITY) {
                    true => light.sun * facing / PI,
                    false => Vec3::ZERO,
                }
            })
            .collect();
        let (kept, change) = lit.rounds(&sun, &sky, 40);
        let found: Vec<f32> = at_points.iter().map(|(a, r)| luminance(from(a, r, &kept))).collect();
        let mean = |all: &[f32]| all.iter().sum::<f32>() / all.len() as f32;
        if case.name == "closed" {
            let outside = luminance(light.above);
            let most = found.iter().copied().fold(0.0, f32::max);
            println!(
                "  {hour}: {:.3}% mean, {:.2}% worst (last round {change:.5})",
                mean(&found) / outside * 100.0,
                most / outside * 100.0
            );
            if hour == 12.0 {
                let mut order: Vec<usize> = (0..points.len()).collect();
                order.sort_by(|a, b| found[*b].total_cmp(&found[*a]));
                let over = found.iter().filter(|it| **it > outside * 0.05).count();
                println!("    {over} over 5%");
                for i in order.into_iter().step_by(40).take(5) {
                    let around = &at_points[i].0;
                    println!("    {:.2}% at {:?}", found[i] / outside * 100.0, points[i]);
                    for (site, weight) in around.0.iter().filter(|it| it.1 > 0.0) {
                        let count = way.keep.count();
                        let kept = luminance(kept.light[*site as usize * count]) * 0.282 / outside * 100.0;
                        println!("      {weight:.3} of {} with {kept:.2}%", volume.sites[*site as usize].place);
                    }
                }
            }
            continue;
        }
        let right = reference(case.name, scene, points, hour, 1 << 15);
        let right: Vec<f32> = right.iter().map(|it| luminance(*it)).collect();
        let middle = mean(&right);
        let mut off: Vec<f32> = found.iter().zip(&right).map(|(a, b)| (a - b).abs() / middle).collect();
        off.sort_by(f32::total_cmp);
        let at = |share: f32| off[((off.len() - 1) as f32 * share) as usize] * 100.0;
        println!(
            "  {hour}: energy {:+.1}%, off by {:.0}% at the median, {:.0}% at 95%, {:.0}% at most; within 25%: {:.1}%",
            (mean(&found) / middle - 1.0) * 100.0,
            at(0.5),
            at(0.95),
            at(1.0),
            off.iter().filter(|it| **it <= 0.25).count() as f32 / off.len() as f32 * 100.0
        );
    }
}

/// `WAYS` is a list such as `64 1 sh9 planes3 0.03 wrap`, with commas between them, and `CASES`
/// the names of the scenes.
fn way(text: &str) -> Way {
    let all: Vec<&str> = text.split_whitespace().collect();
    Way {
        directions: all[0].trim_end_matches('o').parse().expect("directions"),
        octa: all[0].ends_with('o'),
        near: all[1].parse().expect("metres"),
        keep: match all[2] {
            "sh4" => Keep::Sh4,
            "sh9" => Keep::Sh9,
            octa => Keep::Octa(octa[4..].parse().expect("a side")),
        },
        see: match all[3] {
            "all" => See::All,
            "ray" => See::Ray,
            "nearest" => See::Nearest,
            planes => See::Planes(planes[6..].parse().expect("a count")),
        },
        off: all[4].parse().expect("metres"),
        wrap: all[5] == "wrap",
    }
}

#[test]
#[ignore]
fn ways() {
    let wanted = std::env::var("CASES").expect("scenes");
    for (name, case) in [("closed", rooms as fn() -> Case), ("window", window), ("houses", houses)] {
        if wanted.contains(name) {
            let case = case();
            for text in std::env::var("WAYS").expect("ways").split(',') {
                try_it(&case, way(text));
            }
        }
    }
}

fn with_first(case: &Case, then: impl FnOnce(&Volume, &Lit, &[(Around, Vec<f32>)])) {
    let way = way("64 1 sh9 planes3 0.03 wrap");
    let volume = Volume::new(&case.scene, way, &case.points, case.low);
    let lit = Lit::new(&volume, &case.scene.tree);
    let at_points: Vec<_> = case
        .points
        .par_iter()
        .map(|it| {
            (volume.around(&case.scene.tree, it.position, it.normal), way.keep.read(it.normal))
        })
        .collect();
    then(&volume, &lit, &at_points);
}

/// The sun at what the probes see, from the shadow map that the game draws.
#[test]
#[ignore]
fn shadow_map() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let probe = Probe::new(&stage);
    const LOOKS: [&str; 6] = ["exact", "filter", "tap 0", "tap 2", "tap 4", "tap 8"];
    for case in [rooms(), houses()] {
        let scene = &case.scene;
        let meshes = scene.meshes(&stage);
        with_first(&case, |volume, lit, at_points| {
            let seen: Vec<(usize, Point)> = volume
                .seen
                .iter()
                .enumerate()
                .filter_map(|(i, it)| {
                    it.map(|it| (i, Point { position: it.place, normal: it.normal }))
                })
                .collect();
            let places: Vec<Point> = seen.iter().map(|it| it.1).collect();
            let mut worst = [[0f32; 2]; 6];
            for hour in HOURS {
                let (_, light) = scene.sky_at(hour);
                let to_sun = light.path.to_sun;
                let sky = sky_of(&volume, |it| scene.air.onto_surfaces(&light, it));
                let exact: Vec<f32> = places
                    .par_iter()
                    .map(|it| {
                        let from = (it.position + it.normal * 1e-3).as_dvec3();
                        f32::from(!scene.tree.is_hit(from, to_sun, f64::INFINITY))
                    })
                    .collect();
                let is_closed = case.name == "closed";
                let cameras: Vec<(usize, f32)> = match is_closed {
                    true => (0..3).flat_map(|r| [0.0, 30.0, 100.0].map(|away| (r, away))).collect(),
                    false => vec![(0, 0.0), (0, 30.0), (0, 100.0)],
                };
                let right = (!is_closed).then(|| reference(case.name, scene, &case.points, hour, 1 << 15));
                for (number, away) in cameras {
                    let middle = match is_closed {
                        true => room(number).0 + room(number).1 / 2.0,
                        false => Vec3::new(10.0, 16.0, 1.7),
                    };
                    scene.draw(&mut stage, &meshes, hour, middle + Vec3::new(0.8, 0.6, 0.0) * away);
                    let shades = probe.shades(&stage, &places);
                    let mut line = format!("{} {hour} {number} {away} m:", case.name);
                    for (which, name) in LOOKS.iter().enumerate() {
                        let mut sun = vec![Vec3::ZERO; volume.seen.len()];
                        for (at, (i, place)) in seen.iter().enumerate() {
                            let share = match which {
                                0 => exact[at],
                                1 => shades[at].sun,
                                _ => shades[at].looks[which - 2],
                            };
                            sun[*i] = light.sun * place.normal.dot(to_sun).max(0.0) * share / PI;
                        }
                        let (kept, _) = lit.rounds(&sun, &sky, 40);
                        let found = at_points.iter().zip(&case.points);
                        if is_closed {
                            let (corner, size) = room(number);
                            let found: Vec<f32> = found
                                .filter(|it| (it.1.position - corner - size / 2.0).abs().max_element() < 3.0)
                                .map(|((a, r), _)| luminance(from(a, r, &kept)) / luminance(light.above) * 100.0)
                                .collect();
                            let mean = found.iter().sum::<f32>() / found.len() as f32;
                            let most = found.iter().copied().fold(0.0, f32::max);
                            line += &format!(" {name} {mean:.2} {most:.1};");
                            worst[which] = [worst[which][0].max(mean), worst[which][1].max(most)];
                        } else {
                            let right = right.as_ref().expect("a reference");
                            let found: Vec<f32> = found.map(|((a, r), _)| luminance(from(a, r, &kept))).collect();
                            let middle = right.iter().map(|it| luminance(*it)).sum::<f32>() / right.len() as f32;
                            let sum = found.iter().sum::<f32>() / right.len() as f32 / middle;
                            let close = found.iter().zip(right).filter(|(a, b)| (**a - luminance(**b)).abs() <= middle * 0.25);
                            let share = close.count() as f32 / right.len() as f32;
                            line += &format!(" {name} {:+.1} {:.1};", (sum - 1.0) * 100.0, share * 100.0);
                        }
                    }
                    println!("{line}");
                }
            }
            println!("{} worst: {worst:?}", case.name);
        });
    }
}

/// The sun at what the probes see, traced when it stood elsewhere: how old may that be?
#[test]
#[ignore]
fn old_sun() {
    for case in [rooms(), window(), houses()] {
        let scene = &case.scene;
        with_first(&case, |volume, lit, at_points| {
            for hour in HOURS {
                let (_, light) = scene.sky_at(hour);
                let sky = sky_of(&volume, |it| scene.air.onto_surfaces(&light, it));
                let mut line = format!("{} {hour}:", case.name);
                let mut right: Vec<f32> = Vec::new();
                for degrees in [0.0, 0.5, 1.0, 2.0, 4.0] {
                    let (_, before) = scene.sky_at(hour - degrees / 15.0);
                    let start = std::time::Instant::now();
                    let to_sun = light.path.to_sun;
                    let rays = std::sync::atomic::AtomicUsize::new(0);
                    let sun: Vec<Vec3> = volume
                        .seen
                        .par_iter()
                        .map(|seen| {
                            let Some(it) = seen else {
                                return Vec3::ZERO;
                            };
                            let facing = it.normal.dot(to_sun);
                            if facing <= 0.0 {
                                return Vec3::ZERO;
                            }
                            rays.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let from = (it.place + it.normal * 1e-3).as_dvec3();
                            match scene.tree.is_hit(from, before.path.to_sun, f64::INFINITY) {
                                false => light.sun * facing / PI,
                                true => Vec3::ZERO,
                            }
                        })
                        .collect();
                    let took = start.elapsed().as_secs_f32();
                    let rays = rays.into_inner();
                    let (kept, _) = lit.rounds(&sun, &sky, 40);
                    let found: Vec<f32> =
                        at_points.iter().map(|(a, r)| luminance(from(a, r, &kept))).collect();
                    if degrees == 0.0 {
                        line += &format!(" {rays} rays, {:.1} M/s;", rays as f32 / took / 1e6);
                        right = found;
                        continue;
                    }
                    let count = right.len() as f32;
                    let middle = (right.iter().sum::<f32>() / count).max(1e-9);
                    let mut off: Vec<f32> =
                        found.iter().zip(&right).map(|(a, b)| (a - b).abs() / middle).collect();
                    off.sort_by(f32::total_cmp);
                    let sum = found.iter().sum::<f32>() / count / middle - 1.0;
                    line += &format!(
                        " {degrees} deg {:+.2}% {:.1}% at 95%, {:.0}% at most;",
                        sum * 100.0,
                        off[off.len() * 95 / 100] * 100.0,
                        off[off.len() - 1] * 100.0
                    );
                }
                println!("{line}");
            }
        });
    }
}

/// How many rounds until the light stands, from nothing, when the sun or a lamp goes, and for
/// probes that arrive beside lit ones.
#[test]
#[ignore]
fn rounds() {
    for case in [rooms(), window(), houses()] {
        let scene = &case.scene;
        with_first(&case, |volume, lit, at_points| {
            let (_, light) = scene.sky_at(12.0);
            let sky = sky_of(&volume, |it| scene.air.onto_surfaces(&light, it));
            let to_sun = light.path.to_sun;
            let sun: Vec<Vec3> = volume
                .seen
                .par_iter()
                .map(|seen| match seen {
                    Some(it) if it.normal.dot(to_sun) > 0.0 => {
                        let from = (it.place + it.normal * 1e-3).as_dvec3();
                        match scene.tree.is_hit(from, to_sun, f64::INFINITY) {
                            false => light.sun * it.normal.dot(to_sun) / PI,
                            true => Vec3::ZERO,
                        }
                    }
                    _ => Vec3::ZERO,
                })
                .collect();
            let read = |rounds| {
                let (kept, _) = lit.rounds(&sun, &sky, rounds);
                at_points.iter().map(|(a, r)| luminance(from(a, r, &kept))).collect::<Vec<f32>>()
            };
            let right = read(60);
            let middle = right.iter().sum::<f32>() / right.len() as f32;
            let mut line = format!("{}:", case.name);
            for rounds in [1, 2, 3, 4, 6, 8, 12, 18, 24] {
                let found = read(rounds);
                let sum = found.iter().sum::<f32>() / right.len() as f32 / middle;
                let most = found.iter().zip(&right).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                line += &format!(" {rounds}: {:.1}% ({:.0}%);", sum * 100.0, most / middle * 100.0);
            }
            println!("{line}");
        });
    }
}

/// How much of all directions each stands for.
fn angles(volume: &Volume) -> Vec<f32> {
    let count = volume.directions.len();
    if !volume.way.octa {
        return vec![4.0 * PI / count as f32; count];
    }
    let side = count.isqrt();
    // By many directions, each to the texel that it is in.
    let fine = spread(200_000);
    let mut all = vec![0.0; count];
    for along in &fine {
        let [x, y] = fold(*along).map(|it| ((it * side as f32) as usize).min(side - 1));
        all[y * side + x] += 4.0 * PI / fine.len() as f32;
    }
    all
}

/// Places around what each direction met, on its plane, that the same piece of all directions
/// covers.
fn places(volume: &Volume, tree: &Tree, count: usize) -> Vec<Vec<Vec3>> {
    let each = volume.way.directions;
    let fine = spread(each * count);
    let mut parts: Vec<Vec<Vec3>> = vec![Vec::new(); each];
    for along in fine {
        parts[volume.nearest::<1>(along)[0]].push(along);
    }
    volume
        .seen
        .par_iter()
        .enumerate()
        .map(|(i, seen)| {
            let Some(it) = seen else {
                return Vec::new();
            };
            if count == 1 {
                return vec![it.place];
            }
            let from = volume.sites[i / each].place;
            let turn = volume.sites[i / each].turn;
            let on = |along: &Vec3| {
                let along = &(turn * *along);
                let far = it.normal.dot(it.place - from) / it.normal.dot(*along);
                let hit = tree.first_hit(from.as_dvec3(), *along, FAR)?;
                // Only what is on the same plane, as the normal is the same then.
                ((hit.distance as f32 - far).abs() < 0.02).then(|| from + *along * far)
            };
            let all: Vec<Vec3> = parts[i % each].iter().filter_map(on).collect();
            if all.is_empty() { vec![it.place] } else { all }
        })
        .collect()
}

fn sun_at(volume: &Volume, tree: &Tree, places: &[Vec<Vec3>], to_sun: Vec3, sun: Vec3) -> Vec<Vec3> {
    let all = volume.seen.par_iter().zip(places);
    all.map(|(seen, places)| {
        let Some(it) = seen else {
            return Vec3::ZERO;
        };
        let facing = it.normal.dot(to_sun);
        if facing <= 0.0 {
            return Vec3::ZERO;
        }
        let is_lit = |at: &&Vec3| {
            !tree.is_hit((**at + it.normal * 1e-3).as_dvec3(), to_sun, f64::INFINITY)
        };
        let share = places.iter().filter(is_lit).count() as f32 / places.len() as f32;
        sun * facing * share / PI
    })
    .collect()
}

/// The sun at more than one place for each direction, and its steps from minute to minute.
#[test]
#[ignore]
fn parts() {
    for case in [window(), houses()] {
        let scene = &case.scene;
        for text in std::env::var("WAYS").expect("ways").split(',') {
            let way = way(text);
            let volume = Volume::new(scene, way, &case.points, case.low);
            let lit = Lit::new(&volume, &scene.tree);
            let at_points: Vec<_> = case
                .points
                .par_iter()
                .map(|it| (volume.around(&scene.tree, it.position, it.normal), way.keep.read(it.normal)))
                .collect();
            for count in [4, 8] {
                let places = places(&volume, &scene.tree, count);
                let found = |hour: f32| -> Vec<f32> {
                    let (_, light) = scene.sky_at(hour);
                    let sky = sky_of(&volume, |it| scene.air.onto_surfaces(&light, it));
                    let sun = sun_at(&volume, &scene.tree, &places, light.path.to_sun, light.sun);
                    let (kept, _) = lit.rounds(&sun, &sky, 30);
                    at_points.iter().map(|(a, r)| luminance(from(a, r, &kept))).collect()
                };
                let mut line = format!("{} {text}, {count} places:", case.name);
                for hour in HOURS {
                    let right = reference(case.name, scene, &case.points, hour, 1 << 15);
                    let right: Vec<f32> = right.iter().map(|it| luminance(*it)).collect();
                    let middle = right.iter().sum::<f32>() / right.len() as f32;
                    let found = found(hour);
                    let sum = found.iter().sum::<f32>() / right.len() as f32 / middle;
                    let close = found.iter().zip(&right).filter(|(a, b)| (**a - **b).abs() <= middle * 0.25);
                    line += &format!(" {:+.1} {:.1};", (sum - 1.0) * 100.0, close.count() as f32 / right.len() as f32 * 100.0);
                }
                if case.name == "window" {
                    let steps: Vec<Vec<f32>> = (0..=30).map(|minute| found(12.0 + minute as f32 / 60.0)).collect();
                    let noon = steps[0].iter().sum::<f32>() / steps[0].len() as f32;
                    let mut most = [0f32; 2];
                    for two in steps.windows(2) {
                        let off: Vec<f32> = two[0].iter().zip(&two[1]).map(|(a, b)| b - a).collect();
                        let mean = off.iter().sum::<f32>() / off.len() as f32 / noon;
                        most[0] = most[0].max(mean.abs());
                        most[1] = off.iter().fold(most[1], |most, it| most.max(it.abs() / noon));
                    }
                    line += &format!(" a minute: {:.2}% in the mean, {:.1}% at one point", most[0] * 100.0, most[1] * 100.0);
                }
                println!("{line}");
            }
        }
    }
}

/// Where the light of the window room is off: in what arrives first, or in what goes on.
/// `LAMP=1` puts a lamp into a closed room instead.
#[test]
#[ignore]
fn bounces() {
    let way = way(&std::env::var("WAYS").expect("a way"));
    let case = window();
    let scene = &case.scene;
    let volume = Volume::new(scene, way, &case.points, case.low);
    let lit = Lit::new(&volume, &scene.tree);
    let hour = std::env::var("HOUR").map_or(12.0, |it| it.parse().expect("an hour"));
    let (_, light) = scene.sky_at(hour);
    let to_sun = light.path.to_sun;
    let places = places(&volume, &scene.tree, 16);
    let sky = sky_of(&volume, |it| scene.air.onto_surfaces(&light, it));
    let none = vec![Vec3::ZERO; sky.len()];
    let sun = sun_at(&volume, &scene.tree, &places, to_sun, light.sun);
    let no_sun = vec![Vec3::ZERO; sun.len()];
    let first = |point: &Point, with_sky: bool| -> f32 {
        let fine = spread(8192);
        let mut sum = 0.0;
        let mut of = 0.0;
        for along in fine {
            let facing = along.dot(point.normal);
            if facing <= 0.0 {
                continue;
            }
            of += facing;
            let from = (point.position + point.normal * 1e-3).as_dvec3();
            let Some(hit) = scene.tree.first_hit(from, along, f64::INFINITY) else {
                if with_sky {
                    sum += luminance(scene.air.onto_surfaces(&light, along)) * facing;
                }
                continue;
            };
            if with_sky {
                continue;
            }
            let triangle = scene.tree.triangles()[hit.triangle as usize];
            let [a, b, c] = triangle.corners;
            let normal = (c - a).cross(b - a).normalize();
            let normal = if hit.front { normal } else { -normal };
            let at = from + along.as_dvec3() * hit.distance + (normal * 1e-3).as_dvec3();
            if normal.dot(to_sun) > 0.0 && !scene.tree.is_hit(at, to_sun, f64::INFINITY) {
                sum += luminance(light.sun * triangle.color) * normal.dot(to_sun) / PI * facing;
            }
        }
        sum / of
    };
    for (name, sun, sky, with_sky) in [("sun", &sun, &none, false), ("sky", &no_sun, &sky, true)] {
        let right: Vec<f32> = case.points.par_iter().map(|it| first(it, with_sky)).collect();
        let (kept, _) = lit.rounds(sun, sky, 1);
        let (all, _) = lit.rounds(sun, sky, 30);
        for side in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z, Vec3::ZERO] {
            let mut sums = [0.0; 4];
            for (point, right) in case.points.iter().zip(&right) {
                if point.normal.dot(side) < 0.9 && side != Vec3::ZERO {
                    continue;
                }
                let around = volume.around(&scene.tree, point.position, point.normal);
                let read = way.keep.read(point.normal);
                sums[0] += 1.0;
                sums[1] += right;
                sums[2] += luminance(from(&around, &read, &kept));
                sums[3] += luminance(from(&around, &read, &all));
            }
            println!(
                "{name} facing {side}: {} points, right {:.4}, found {:.4} ({:+.1}%), with all {:.4}",
                sums[0], sums[1] / sums[0], sums[2] / sums[0], (sums[2] / sums[1] - 1.0) * 100.0, sums[3] / sums[0]
            );
        }
    }
}

/// From each of `seen`, as if nothing were there.
fn sky_of(volume: &Volume, sky: impl Fn(Vec3) -> Vec3 + Sync) -> Vec<Vec3> {
    let count = volume.directions.len();
    (0..volume.seen.len())
        .into_par_iter()
        .map(|i| match volume.seen[i] {
            Some(_) => Vec3::ZERO,
            None => sky(volume.sites[i / count].turn * volume.directions[i % count]),
        })
        .collect()
}

/// The chosen way: a lamp in a closed room, light from stored hours, and closer against wider
/// probes.
#[test]
#[ignore]
fn rest() {
    // A lamp in a closed room.
    let case = rooms();
    let scene = &case.scene;
    let lamp_at = [0, 1, 2].map(|number| {
        let (corner, size) = room(number);
        corner + size * Vec3::new(0.3, 0.4, 0.7)
    });
    with_first(&case, |volume, lit, at_points| {
        let places = places(volume, &scene.tree, 8);
        let lamp = |from: Vec3, at: Vec3| {
            let way = from - at;
            Vec3::ONE / way.length_squared().max(0.01)
        };
        let light = |(i, seen): (usize, &Option<Seen>)| {
            let Some(it) = seen else {
                return Vec3::ZERO;
            };
            let mut sum = Vec3::ZERO;
            for from in lamp_at.iter().filter(|from| from.distance(it.place) < 20.0) {
                for at in &places[i] {
                    let at = *at + it.normal * 1e-3;
                    let way = *from - at;
                    let facing = way.normalize().dot(it.normal);
                    if facing > 0.0 && !scene.tree.is_hit(at.as_dvec3(), way, 1.0) {
                        sum += lamp(*from, at) * facing / PI / places[i].len() as f32;
                    }
                }
            }
            sum
        };
        let sun: Vec<Vec3> = volume.seen.par_iter().enumerate().map(light).collect();
        let none = vec![Vec3::ZERO; sun.len()];
        let (kept, _) = lit.rounds(&sun, &none, 60);
        for number in 0..3 {
            let (corner, size) = room(number);
            let inside = |it: &&(usize, &Point)| {
                (it.1.position - corner - size / 2.0).abs().max_element() < 3.0
            };
            let numbered: Vec<(usize, &Point)> = case.points.iter().enumerate().collect();
            let some: Vec<(usize, &Point)> = numbered.iter().filter(inside).step_by(20).copied().collect();
            let points: Vec<Point> = some.iter().map(|it| *it.1).collect();
            let from_lamp = |at: Vec3| lamp(lamp_at[number], at);
            let all = Light {
                sky: &|_| Vec3::ZERO,
                sun: None,
                lamps: &[Lamp { place: lamp_at[number], light: &from_lamp }],
            };
            let right = scene.tree.reference(&all, &points, 0.05, 4096);
            let right: Vec<f32> = right.indirect.iter().map(|it| luminance(*it)).collect();
            let found: Vec<f32> = some
                .iter()
                .map(|(i, _)| luminance(from(&at_points[*i].0, &at_points[*i].1, &kept)))
                .collect();
            tell(&format!("lamp in room {number}"), &found, &right);
        }
    });

    // Light from two stored hours, mixed, against that of the hour itself.
    for case in [window(), houses()] {
        let scene = &case.scene;
        with_first(&case, |volume, lit, at_points| {
            let places = places(volume, &scene.tree, 8);
            let at = |hour: f32| -> Vec<f32> {
                let (_, light) = scene.sky_at(hour);
                let sky = sky_of(volume, |it| scene.air.onto_surfaces(&light, it));
                let sun = sun_at(volume, &scene.tree, &places, light.path.to_sun, light.sun);
                let (kept, _) = lit.rounds(&sun, &sky, 30);
                at_points.iter().map(|(a, r)| luminance(from(a, r, &kept))).collect()
            };
            for apart in [1.0, 2.0, 3.0] {
                for hour in [7.5, 9.5, 12.5, 15.5] {
                    let (a, b) = (at(hour - apart / 2.0), at(hour + apart / 2.0));
                    let mixed: Vec<f32> = a.iter().zip(&b).map(|(a, b)| (a + b) / 2.0).collect();
                    tell(&format!("{} keys {apart} h apart, {hour}", case.name), &mixed, &at(hour));
                }
            }
        });
    }

}

#[test]
#[ignore]
fn density() {
    // Closer against wider probes, and a step of 10 cm along the ground.
    let case = houses();
    let scene = &case.scene;
    let line: Vec<Point> = (0..600)
        .map(|i| Point { position: Vec3::new(-19.0 + i as f32 * 0.1, 15.9, 0.0), normal: Vec3::Z })
        .filter(|it| !scene.tree.is_hit((it.position + Vec3::Z * 0.001).as_dvec3(), Vec3::Z, 0.5))
        .collect();
    let mut all: Vec<Vec<f32>> = Vec::new();
    for near in [1.0, 2.0, 4.0] {
        let volume = Volume::new(scene, Way { near, ..way("64 1 sh9 planes3 0.03 wrap") }, &case.points, case.low);
        let lit = Lit::new(&volume, &scene.tree);
        let places = places(&volume, &scene.tree, 8);
        for hour in [12.0, 17.5] {
            let (_, light) = scene.sky_at(hour);
            let sky = sky_of(&volume, |it| scene.air.onto_surfaces(&light, it));
            let sun = sun_at(&volume, &scene.tree, &places, light.path.to_sun, light.sun);
            let (kept, _) = lit.rounds(&sun, &sky, 30);
            let read = |it: &Point| {
                let around = volume.around(&scene.tree, it.position, it.normal);
                luminance(from(&around, &volume.way.keep.read(it.normal), &kept))
            };
            let along: Vec<f32> = line.iter().map(read).collect();
            let outside = luminance(light.above);
            let step = along.windows(2).map(|it| (it[1] - it[0]).abs()).fold(0.0, f32::max);
            println!("{near} m at {hour}: a step of 10 cm at most {:.1}% of outside", step / outside * 100.0);
            let mut order: Vec<usize> = (0..along.len() - 1).collect();
            order.sort_by(|a, b| (along[b + 1] - along[*b]).abs().total_cmp(&(along[a + 1] - along[*a]).abs()));
            for i in order.into_iter().take(6) {
                let around = volume.around(&scene.tree, line[i].position, line[i].normal);
                let next = volume.around(&scene.tree, line[i + 1].position, line[i + 1].normal);
                let all = |it: Around| it.0.iter().filter(|it| it.1 > 0.0).map(|it| (volume.sites[it.0 as usize].place.to_array(), it.1)).collect::<Vec<_>>();
                println!("  {:.1} at {} {:?}\n      {:.1} at {} {:?}", along[i] / outside * 100.0, line[i].position, all(around), along[i + 1] / outside * 100.0, line[i + 1].position, all(next));
            }
            all.push(case.points.iter().map(read).collect());
        }
    }
    for hour in 0..2 {
        tell("2 m against 1 m", &all[2 + hour], &all[hour]);
        tell("4 m against 1 m", &all[4 + hour], &all[hour]);
    }
}

fn tell(name: &str, found: &[f32], right: &[f32]) {
    let count = right.len() as f32;
    let middle = right.iter().sum::<f32>() / count;
    let mut off: Vec<f32> = found.iter().zip(right).map(|(a, b)| (a - b).abs() / middle).collect();
    off.sort_by(f32::total_cmp);
    println!(
        "{name}: sum {:+.1}%, {:.1}% within 25%, {:.0}% off at 95%, {:.0}% at most",
        (found.iter().sum::<f32>() / count / middle - 1.0) * 100.0,
        off.iter().filter(|it| **it <= 0.25).count() as f32 / count * 100.0,
        off[off.len() * 95 / 100] * 100.0,
        off[off.len() - 1] * 100.0
    );
}

/// The pool as the GPU has it, lit there, against the gate's own lines.
#[test]
#[ignore]
fn gpu() {
    use crate::engine::world::pool;
    use glam::Vec2;
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let probe = Probe::new(&stage);
    let wanted = std::env::var("CASES").unwrap_or("closed window houses".into());
    for case in [rooms(), window(), houses()] {
        if !wanted.contains(case.name) {
            continue;
        }
        let mut case = case;
        let angle = number("TURN", 0.0).to_radians();
        if angle != 0.0 {
            // Each room around its own middle, so that they stay apart.
            let turn = |at: Vec3| {
                let middle = Vec3::new((at.x / 200.0).round() * 200.0, 0.0, 0.0);
                let is_large = (at - middle).truncate().abs().max_element() > 50.0;
                if is_large { at } else { middle + glam::Quat::from_rotation_z(angle) * (at - middle) }
            };
            let mut triangles = case.scene.tree.triangles().to_vec();
            for it in &mut triangles {
                it.corners = it.corners.map(turn);
            }
            case.scene.tree = light_trace::Tree::new(triangles);
            for it in &mut case.points {
                it.position = turn(it.position);
                it.normal = glam::Quat::from_rotation_z(angle) * it.normal;
            }
        }
        let close = [Vec2::splat(-1e5), Vec2::splat(1e5)];
        let none = [Vec2::ZERO; 2];
        let [near, middle] = match number("APART", 1.0) as i32 {
            1 => [close, none],
            2 => [none, close],
            // The closer probes end inside the houses or the first room.
            3 => [[Vec2::splat(-1e5), Vec2::new(number("EDGE", 0.0), 1e5)], close],
            _ => [none, none],
        };
        let scene = &case.scene;
        let meshes = scene.meshes(&stage);
        let hours = match std::env::var("HOUR") {
            Ok(hour) => vec![hour.parse().expect("an hour")],
            Err(_) => HOURS.to_vec(),
        };
        for hour in hours {
            let (_, light) = scene.sky_at(hour);
            let to_sun = light.path.to_sun;
            let (mut min, mut max) = (Vec3::MAX, Vec3::MIN);
            for it in &case.points {
                (min, max) = (min.min(it.position), max.max(it.position));
            }
            let region = [min.truncate() - 40.0, max.truncate() + 40.0].map(|it| (it / 4.0).floor() * 4.0);
            let small = light_trace::Tree::new(
                scene.tree.triangles().iter().filter(|it| {
                    let [a, b, c] = it.corners;
                    (a.max(b).max(c) - a.min(b).min(c)).max_element() < 64.0
                }).copied().collect(),
            );
            let made = pool::make(&scene.tree, &small, region, near, middle, to_sun);
            scene.draw(&mut stage, &meshes, hour, Vec3::new(0.0, 0.0, 1.6));
            let sky = stage.sky.clone().expect("a sky");
            stage.renderer.set_hearth(&made, &sky);
            stage.renderer.hearth.every = 1;
            for _ in 0..30 {
                scene.draw(&mut stage, &meshes, hour, Vec3::new(0.0, 0.0, 1.6));
            }
            let found: Vec<f32> = probe.shades(&stage, &case.points).iter().map(|it| luminance(it.indirect)).collect();
            if case.name == "closed" {
                let outside = luminance(light.above);
                let most = found.iter().copied().fold(0.0, f32::max);
                let mean = found.iter().sum::<f32>() / found.len() as f32;
                println!("gpu closed {hour}: {} probes, {:.3}% mean, {:.2}% worst", made.places.len(), mean / outside * 100.0, most / outside * 100.0);
                continue;
            }
            let right = reference(case.name, scene, &case.points, hour, 1 << 15);
            let right: Vec<f32> = right.iter().map(|it| luminance(*it)).collect();
            if case.name == "houses" && (hour == 15.0 || hour == 12.0) {
                let middle = right.iter().sum::<f32>() / right.len() as f32;
                let mut kinds: HashMap<String, [usize; 2]> = HashMap::new();
                for ((found, right), point) in found.iter().zip(&right).zip(&case.points) {
                    let apart = made.apart(point.position + point.normal * 0.03);
                    let face = if point.normal.z > 0.9 { "up" } else if point.normal.z < -0.5 { "down" } else if point.normal.z.abs() < 0.1 { "wall" } else { "slope" };
                    let near = if point.position.z < 0.05 { "ground" } else if point.position.x > 17.0 { "hill" } else { "built" };
                    let off = (found - right) / middle;
                    let how = if off > 0.25 { "bright" } else if off < -0.25 { "dark" } else { "right" };
                    let it = kinds.entry(format!("{near} {face} {apart:?}")).or_default();
                    it[1] += 1;
                    if how != "right" {
                        it[0] += 1;
                        println!("    {how} {off:+.2} {:?} {:?} {apart:?}", point.position, point.normal);
                    }
                }
                let mut kinds: Vec<_> = kinds.into_iter().collect();
                kinds.sort();
                println!("  kinds {kinds:?}");
            }
            tell(&format!("gpu {} {hour}, {} probes", case.name, made.places.len()), &found, &right);
        }
    }
}
