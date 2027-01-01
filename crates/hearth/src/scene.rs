//! What stands still around some cells, in parts that come and go with them.

use crate::tree::{Boxes, Item, Ray, Tree};
use crate::{Triangle, FAR};
use glam::{IVec2, Vec2, Vec3};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// The sides of a cell.
pub const CELL: i32 = 64;
/// Two surfaces this close, in metres, are at the same place: more than what [`on_grid`] and a
/// distance are rounded by.
const SAME: f32 = 5e-4;

pub fn cell_of(at: Vec3) -> IVec2 {
    (at.truncate() / CELL as f32).floor().as_ivec2()
}

/// To 1/4096 m. Measured from the corner of any cell such a place has the same numbers behind
/// the point, so nothing gets through between the triangles of two cells.
pub(crate) fn on_grid(it: Vec3) -> Vec3 {
    (it * GRID).round() / GRID
}

const GRID: f32 = 4096.0;

/// What is built in a cell, or the ground and the props there. Each mesh is in one part whole.
pub struct Part {
    cell: IVec2,
    /// Whether probes stand closer around it: not so for ground and props.
    is_built: bool,
    /// Measured from the corner of its cell. So a place has the same numbers near to it
    /// wherever in the world it is.
    tree: Tree,
    /// For each triangle what a probe keeps of it: its normal from the front and from the
    /// back, 16 bits each, and its colour. And whether it is [`CLOSED`].
    looks: Vec<[u32; 2]>,
}

impl Part {
    pub fn new(cell: IVec2, is_built: bool, triangles: &[Triangle]) -> Self {
        let corner = corner_of(cell);
        let places: Vec<[Vec3; 3]> = triangles
            .iter()
            .map(|it| it.corners.map(|it| on_grid(it) - corner))
            .collect();
        let closed = closed(&places);
        let looks = places
            .iter()
            .zip(triangles)
            .zip(closed)
            .map(|((corners, it), closed)| {
                let [a, b, c] = *corners;
                let normal = (c - a).cross(b - a).normalize_or(Vec3::Z);
                let color = (it.color.clamp(Vec3::ZERO, Vec3::ONE) * 255.0 + 0.5).as_uvec3();
                let closed = if closed.is_some() { CLOSED } else { 0 };
                [
                    pack_normal(normal) | pack_normal(-normal) << 16,
                    color.x | color.y << 8 | color.z << 16 | closed,
                ]
            });
        Self {
            cell,
            is_built,
            looks: looks.collect(),
            tree: Tree::new(&places),
        }
    }
}

/// Set beside the color of a triangle that is part of something closed.
const CLOSED: u32 = 1 << 24;

/// For each triangle the first one of the closed thing that it is a part of: each of its edges
/// goes as often one way as the other.
fn closed(triangles: &[[Vec3; 3]]) -> Vec<Option<u32>> {
    fn first_of(firsts: &mut [u32], mut i: u32) -> u32 {
        while firsts[i as usize] != i {
            firsts[i as usize] = firsts[firsts[i as usize] as usize];
            i = firsts[i as usize];
        }
        i
    }
    let mut firsts: Vec<u32> = (0..triangles.len() as u32).collect();
    // For both ways of an edge how much more often it goes this one, and who had it first.
    let mut edges: HashMap<[[i32; 3]; 2], (i32, u32)> = HashMap::new();
    for (corners, number) in triangles.iter().zip(0..) {
        let [a, b, c] = corners.map(|it| (it * GRID).as_ivec3().to_array());
        for [from, to] in [[a, b], [b, c], [c, a]] {
            let (key, way) = if from < to {
                ([from, to], 1)
            } else {
                ([to, from], -1)
            };
            let (ways, first) = edges.entry(key).or_insert((0, number));
            *ways += way;
            let (one, other) = (first_of(&mut firsts, *first), first_of(&mut firsts, number));
            firsts[one.max(other) as usize] = one.min(other);
        }
    }
    let mut is_closed = vec![true; triangles.len()];
    for (_, first) in edges.into_values().filter(|(ways, _)| *ways != 0) {
        is_closed[first_of(&mut firsts, first) as usize] = false;
    }
    (0..triangles.len() as u32)
        .map(|i| Some(first_of(&mut firsts, i)).filter(|it| is_closed[*it as usize]))
        .collect()
}

fn corner_of(cell: IVec2) -> Vec3 {
    (cell * CELL).as_vec2().extend(0.0)
}

/// A direction on an unfolded octahedron, 8 bits each way.
pub(crate) fn pack_normal(it: Vec3) -> u32 {
    let at = fold(it) * 255.0 + 0.5;
    at.x as u32 | (at.y as u32) << 8
}

fn sign(it: f32) -> f32 {
    if it < 0.0 {
        -1.0
    } else {
        1.0
    }
}

pub(crate) fn fold(it: Vec3) -> Vec2 {
    let it = it / (it.x.abs() + it.y.abs() + it.z.abs());
    let mut at = it.truncate();
    if it.z < 0.0 {
        at = Vec2::new(
            (1.0 - it.y.abs()) * sign(it.x),
            (1.0 - it.x.abs()) * sign(it.y),
        );
    }
    at * 0.5 + 0.5
}

pub(crate) fn unpack_normal(it: u32) -> Vec3 {
    unfold(Vec2::new((it & 255) as f32, (it >> 8 & 255) as f32) / 255.0)
}

pub(crate) fn unfold(at: Vec2) -> Vec3 {
    let at = at * 2.0 - 1.0;
    let z = 1.0 - at.x.abs() - at.y.abs();
    let (x, y) = match z < 0.0 {
        true => (
            (1.0 - at.y.abs()) * sign(at.x),
            (1.0 - at.x.abs()) * sign(at.y),
        ),
        false => (at.x, at.y),
    };
    Vec3::new(x, y, z).normalize()
}

/// What a ray meets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The place of its part in the scene, and its own there.
    pub triangle: (u32, u32),
    /// In lengths of the ray's direction.
    pub distance: f32,
    /// Whether the ray came to its front.
    pub front: bool,
}

/// Parts of the world, sorted so that the order in which they came does not matter.
#[derive(Default)]
pub struct Scene {
    parts: Vec<Arc<Part>>,
}

impl Scene {
    /// At most one of what is built and one of the rest for a cell.
    pub fn new(mut parts: Vec<Arc<Part>>) -> Self {
        parts.sort_by_key(|it| (it.cell.y, it.cell.x, !it.is_built));
        Self { parts }
    }

    /// Sorts triangles into parts by where their middles are.
    pub fn of(built: &[Triangle], others: &[Triangle]) -> Self {
        let mut parts: BTreeMap<([i32; 2], bool), Vec<Triangle>> = BTreeMap::new();
        for (triangles, is_built) in [(built, true), (others, false)] {
            let corners: Vec<_> = triangles.iter().map(|it| it.corners.map(on_grid)).collect();
            for ((it, first), number) in triangles.iter().zip(closed(&corners)).zip(0..) {
                // What is closed stays together.
                let of = corners[first.unwrap_or(number) as usize];
                let cell = cell_of(of.iter().sum::<Vec3>() / 3.0);
                let key = (cell.to_array(), is_built);
                parts.entry(key).or_default().push(*it);
            }
        }
        let parts = parts.into_iter().map(|((cell, is_built), triangles)| {
            Arc::new(Part::new(cell.into(), is_built, &triangles))
        });
        Self::new(parts.collect())
    }

    /// The cells that something touches, as the probes at its last sides are in the next ones. A
    /// scene without a streamed world has probes in all of them.
    pub fn cells(&self) -> Vec<IVec2> {
        let mut cells = BTreeSet::new();
        for part in &self.parts {
            for corners in part.tree.corners() {
                let [a, b, c] = corners.map(|it| it.truncate() / CELL as f32);
                let first = a.min(b).min(c).floor().as_ivec2();
                let last = a.max(b).max(c).floor().as_ivec2();
                for y in first.y..=last.y {
                    cells.extend((first.x..=last.x).map(|x| [part.cell.y + y, part.cell.x + x]));
                }
            }
        }
        cells.into_iter().map(|[y, x]| IVec2::new(x, y)).collect()
    }

    /// Those around a cell that something within `reach` of it can be in.
    pub fn around(&self, cell: IVec2, reach: f32) -> Near {
        let corner = corner_of(cell);
        let (min, max) = (Vec3::splat(-reach), Vec3::splat(CELL as f32 + reach));
        let near = self.parts.iter().enumerate().filter_map(|(number, part)| {
            let off = corner_of(part.cell) - corner;
            let (low, high) = (part.tree.min + off, part.tree.max + off);
            let is_near = low.truncate().cmple(max.truncate()).all()
                && high.truncate().cmpge(min.truncate()).all();
            is_near.then(|| (number as u32, off, part.clone()))
        });
        let parts: Vec<_> = near.collect();
        let mut items: Vec<_> = (0..)
            .zip(&parts)
            .map(|(number, (_, off, part))| Item {
                min: part.tree.min + *off,
                max: part.tree.max + *off,
                number,
            })
            .collect();
        let boxes = Boxes::new(&mut items, 1, |it| it[0].number);
        Near { parts, boxes }
    }
}

/// The parts around a cell. Places are measured from the cell's corner.
pub struct Near {
    /// Of each its place in the scene, and how far off its cell is.
    parts: Vec<(u32, Vec3, Arc<Part>)>,
    boxes: Boxes,
}

impl Near {
    /// Tells of each triangle on the way, in no order. `found` says how far the ray is still of
    /// interest.
    #[inline]
    pub fn walk(&self, from: Vec3, along: Vec3, until: f32, mut found: impl FnMut(Hit) -> f32) {
        let ray = Ray::new(on_grid(from), along);
        self.boxes.walk(&ray, until, |i, until| {
            let (number, off, part) = &self.parts[i as usize];
            let found = |triangle, distance, front| {
                found(Hit {
                    triangle: (*number, triangle),
                    distance,
                    front,
                })
            };
            part.tree.walk(&ray.moved(-*off), until, found)
        });
    }

    /// The first triangle on the way, up to this distance. Of several at the [`SAME`] place the
    /// one that comes first in the lists.
    pub fn first_hit(&self, from: Vec3, along: Vec3, until: f32) -> Option<Hit> {
        let mut first: Option<Hit> = None;
        let mut is_alone = true;
        self.walk(from, along, until, |hit| {
            let before = first.map_or(f32::INFINITY, |it| it.distance);
            is_alone &= (hit.distance - before).abs() > SAME;
            if hit.distance < before {
                first = Some(hit);
            }
            (hit.distance.min(before) + SAME).min(until)
        });
        if !is_alone {
            let same = (first?.distance + SAME).min(until);
            self.walk(from, along, same, |hit| {
                first = first.filter(|it| it.triangle < hit.triangle).or(Some(hit));
                same
            });
        }
        first
    }

    /// Whether anything is on the way, up to this distance.
    pub fn is_hit(&self, from: Vec3, along: Vec3, until: f32) -> bool {
        let mut is_hit = false;
        self.walk(from, along, until, |_| {
            is_hit = true;
            f32::NEG_INFINITY
        });
        is_hit
    }

    /// The corners of what is built.
    pub(crate) fn built(&self) -> impl Iterator<Item = [Vec3; 3]> + '_ {
        let built = self.parts.iter().filter(|(_, _, part)| part.is_built);
        built.flat_map(|(_, off, part)| part.tree.corners().map(|it| it.map(|it| it + *off)))
    }

    /// Whether a place is in something that is closed.
    pub(crate) fn is_inside(&self, at: Vec3) -> bool {
        // Out of it a ray comes once more often than into it. Of three, one may pass right
        // through an edge. Steep ones, as what stands in the world is rarely high.
        const ALONG: [Vec3; 3] = [
            Vec3::new(0.26, 0.17, 0.95),
            Vec3::new(-0.44, 0.19, 0.88),
            Vec3::new(0.14, -0.35, 0.93),
        ];
        let inside = ALONG.iter().filter(|along| {
            let mut around = 0;
            self.walk(at, **along, FAR, |hit| {
                if self.looks(hit)[1] & CLOSED != 0 {
                    around += if hit.front { -1 } else { 1 };
                }
                FAR
            });
            around > 0
        });
        inside.count() >= 2
    }

    /// Whether something is no farther from a place than this.
    pub(crate) fn is_close(&self, at: Vec3, reach: f32) -> bool {
        self.boxes.any_close(at, reach, &|i| {
            let (_, off, part) = &self.parts[i as usize];
            part.tree.is_close(at - *off, reach)
        })
    }

    fn looks(&self, hit: Hit) -> [u32; 2] {
        // They are in the order of their numbers.
        let i = self.parts.partition_point(|it| it.0 < hit.triangle.0);
        self.parts[i].2.looks[hit.triangle.1 as usize]
    }

    /// What a probe keeps of a triangle: the normal of the side that was met, and the colour.
    pub(crate) fn look(&self, hit: Hit) -> [u32; 2] {
        let [normals, color] = self.looks(hit);
        let normal = if hit.front {
            normals & 0xffff
        } else {
            normals >> 16
        };
        [normal, color & !CLOSED]
    }
}
