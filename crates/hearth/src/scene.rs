//! What stands still around some cells, in parts that come and go with them.

use crate::capture::OFF;
use crate::places::between;
use crate::tree::{Boxes, Item, Ray, Tree};
use crate::{Triangle, BLOCK, FAR};
use glam::{IVec2, IVec3, Vec2, Vec3};
use rayon::prelude::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// The sides of a cell.
pub const CELL: i32 = 64;
/// Two surfaces this close, in metres, are at the same place: what a distance is rounded by. So
/// of two that are closer, either may be met first.
const SAME: f32 = 1e-4;

pub fn cell_of(at: Vec3) -> IVec2 {
    (at.truncate() / CELL as f32).floor().as_ivec2()
}

/// What something is, for where probes stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Probes stand closer around it.
    Built,
    /// The land, one surface that faces up.
    Ground,
    Prop,
}

/// What a cell has of one kind. Each mesh is in one part whole.
///
/// Corners are where they are in the world, and not measured from the cell. So two triangles
/// that share an edge have the same numbers there, and nothing gets through between them, also
/// if they are of two cells.
pub struct Part {
    cell: IVec2,
    kind: Kind,
    tree: Tree,
    /// For each triangle what a probe keeps of it: its normal from the front and from the
    /// back, 16 bits each, and its colour. And whether it is [`CLOSED`].
    looks: Vec<[u32; 2]>,
}

impl Part {
    pub fn new(cell: IVec2, kind: Kind, triangles: &[Triangle]) -> Self {
        Self::with(cell, kind, triangles.iter().zip(closed(triangles)))
    }

    fn reaches(&self, min: Vec2, max: Vec2) -> bool {
        let (low, high) = (self.tree.min.truncate(), self.tree.max.truncate());
        low.cmple(max).all() && high.cmpge(min).all()
    }

    fn with<'a>(
        cell: IVec2,
        kind: Kind,
        triangles: impl Iterator<Item = (&'a Triangle, bool)>,
    ) -> Self {
        let (mut places, mut looks) = (Vec::new(), Vec::new());
        for (it, is_closed) in triangles {
            let [a, b, c] = it.corners;
            let normal = (c - a).cross(b - a).normalize_or(Vec3::Z);
            let color = (it.color.clamp(Vec3::ZERO, Vec3::ONE) * 255.0 + 0.5).as_uvec3();
            let closed = if is_closed { CLOSED } else { 0 };
            looks.push([
                pack_normal(normal) | pack_normal(-normal) << 16,
                color.x | color.y << 8 | color.z << 16 | closed,
            ]);
            places.push(it.corners);
        }
        let tree = Tree::new(&places);
        Self {
            cell,
            kind,
            tree,
            looks,
        }
    }
}

/// Set beside the color of a triangle that is part of something closed.
const CLOSED: u32 = 1 << 24;

/// For each triangle whether it is part of something closed: what is left when those go that
/// have an edge which no other one has in the other direction, until there are none. Then those
/// go that have an edge which more have in their direction than in the other, the last ones
/// first: a surface that is there twice counts once.
fn closed(triangles: &[Triangle]) -> Vec<bool> {
    let mut numbers = HashMap::new();
    let mut number = |at: Vec3| {
        // There are two zeros.
        let key = (at + 0.0).to_array().map(f32::to_bits);
        let next = numbers.len() as u32;
        *numbers.entry(key).or_insert(next)
    };
    let edges_of: Vec<[[u32; 2]; 3]> = triangles
        .iter()
        .map(|it| {
            let [a, b, c] = it.corners.map(&mut number);
            [[a, b], [b, c], [c, a]]
        })
        .collect();
    let mut edges: Vec<([u32; 2], u32)> = (0..)
        .zip(&edges_of)
        .flat_map(|(i, edges)| edges.map(|it| (it, i)))
        .collect();
    edges.sort_unstable();
    let with = |edge: [u32; 2]| {
        let first = edges.partition_point(|it| it.0 < edge);
        edges[first..].iter().take_while(move |it| it.0 == edge)
    };
    let mut is_left = vec![true; triangles.len()];
    for counted in [false, true] {
        let is_open = |i: u32, is_left: &[bool]| {
            let mut edges = edges_of[i as usize].into_iter();
            edges.any(|[a, b]| {
                let left = |edge| with(edge).filter(|it| is_left[it.1 as usize]);
                let before = match counted {
                    true => left([a, b]).take_while(|it| it.1 != i).count(),
                    false => 0,
                };
                // One that two corners at the same place have has no length.
                a != b && left([b, a]).nth(before).is_none()
            })
        };
        let mut later: Vec<u32> = (0..triangles.len() as u32).rev().collect();
        while let Some(i) = later.pop() {
            if is_left[i as usize] && is_open(i, &is_left) {
                is_left[i as usize] = false;
                let others = edges_of[i as usize].into_iter();
                later.extend(others.flat_map(|[a, b]| with([b, a])).map(|it| it.1));
            }
        }
    }
    is_left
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
    /// At most one of each kind for a cell.
    pub fn new(mut parts: Vec<Arc<Part>>) -> Self {
        parts.sort_by_key(|it| (it.cell.y, it.cell.x, it.kind));
        Self { parts }
    }

    /// Sorts triangles into parts by where their middles are. By all threads.
    pub fn of(all: [(Kind, &[Triangle]); 3]) -> Self {
        let parts = all.into_par_iter().flat_map(|(kind, triangles)| {
            let mut cells: BTreeMap<[i32; 2], Vec<(&Triangle, bool)>> = BTreeMap::new();
            for it in triangles.iter().zip(closed(triangles)) {
                let cell = cell_of(it.0.corners.iter().sum::<Vec3>() / 3.0);
                cells.entry(cell.to_array()).or_default().push(it);
            }
            cells.into_par_iter().map(move |(cell, triangles)| {
                Arc::new(Part::with(cell.into(), kind, triangles.into_iter()))
            })
        });
        Self::new(parts.collect())
    }

    /// The cells that something is in or has its probes in. A scene without a streamed world has
    /// probes in all of them.
    pub fn cells(&self) -> Vec<IVec2> {
        let mut cells = BTreeSet::new();
        for [a, b, c] in self.parts.iter().flat_map(|it| it.tree.corners()) {
            let (min, max) = (a.min(b).min(c), a.max(b).max(c));
            let around = BLOCK as f32;
            let (first, last) = (cell_of(min - around), cell_of(max + around));
            for y in first.y..=last.y {
                cells.extend((first.x..=last.x).map(|x| [y, x]));
            }
        }
        cells.into_iter().map(|[y, x]| IVec2::new(x, y)).collect()
    }

    /// All that the probes of a cell depend on: what is less than [`FAR`] beside it, which is in
    /// that cell and three around it each way. Parts that come later change what they see.
    pub fn around(&self, cell: IVec2) -> Near {
        self.within(cell, FAR)
    }

    pub(crate) fn within(&self, cell: IVec2, reach: f32) -> Near {
        let corner = corner_of(cell);
        let (min, max) = (corner - reach, corner + CELL as f32 + reach);
        let (min, max) = (min.truncate(), max.truncate());
        let near = (0..).zip(&self.parts);
        let near = near.filter(|(_, part)| part.reaches(min, max));
        let parts: Vec<_> = near.map(|(i, part)| (i, part.clone())).collect();
        let boxes = (0..).zip(&parts).map(|(number, (_, part))| Item {
            min: part.tree.min,
            max: part.tree.max,
            number,
        });
        let boxes = Boxes::new(&mut boxes.collect::<Vec<_>>(), 1, |it| it[0].number);
        Near {
            corner,
            min,
            max,
            parts,
            boxes,
        }
    }
}

/// What is around a cell. Places are measured from the cell's corner.
pub struct Near {
    corner: Vec3,
    /// No ray goes on beyond, whatever a part has there.
    min: Vec2,
    max: Vec2,
    /// Of each its place in the scene.
    parts: Vec<(u32, Arc<Part>)>,
    boxes: Boxes,
}

impl Near {
    /// Tells of each triangle on the way, in no order. `found` says how far the ray is still of
    /// interest.
    #[inline]
    pub(crate) fn walk(
        &self,
        from: Vec3,
        along: Vec3,
        until: f32,
        mut found: impl FnMut(Hit) -> f32,
    ) {
        let from = self.corner + from;
        let (at, way) = (from.truncate(), along.truncate());
        let to_side = Vec2::select(way.cmpge(Vec2::ZERO), self.max - at, at - self.min) / way.abs();
        // No number at all for one that goes along the side it is at.
        let beyond = to_side.to_array().into_iter().fold(f32::INFINITY, f32::min);
        let ray = Ray::new(from, along);
        let limit = until.min(beyond);
        self.boxes.walk(&ray, limit, |i, until| {
            let (number, part) = &self.parts[i as usize];
            let found = |triangle, distance, front| {
                found(Hit {
                    triangle: (*number, triangle),
                    distance,
                    front,
                })
                .min(limit)
            };
            part.tree.walk(&ray, until, found)
        });
    }

    /// The first triangle on the way, up to this distance. Of several at the [`SAME`] place the
    /// one that comes first in the lists.
    pub fn first_hit(&self, from: Vec3, along: Vec3, until: f32) -> Option<Hit> {
        self.first_of(from, along, until).map(|it| it.0)
    }

    /// The same, and whether no other one is at its place.
    fn first_of(&self, from: Vec3, along: Vec3, until: f32) -> Option<(Hit, bool)> {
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
        first.map(|it| (it, is_alone))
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

    /// Tells of the triangles of each part that reaches into a rectangle.
    pub(crate) fn beside(&self, [min, max]: [Vec2; 2], mut found: impl FnMut(Kind, [Vec3; 3])) {
        let [min, max] = [min, max].map(|it| self.corner.truncate() + it);
        for (_, part) in self.parts.iter().filter(|(_, it)| it.reaches(min, max)) {
            for corners in part.tree.corners() {
                found(part.kind, corners.map(|it| it - self.corner));
            }
        }
    }

    /// Whether a place is in something that is closed.
    pub(crate) fn is_inside(&self, at: Vec3) -> bool {
        // Out of it a ray comes once more often than into it. Of three, one may pass right
        // through an edge. Steep ones, as they end where `self` does.
        const ALONG: [Vec3; 3] = [
            Vec3::new(0.11, 0.07, 1.0),
            Vec3::new(-0.13, 0.05, 1.0),
            Vec3::new(0.03, -0.12, 1.0),
        ];
        let inside = ALONG.iter().filter(|along| {
            let mut around = 0;
            self.walk(at, **along, f32::INFINITY, |hit| {
                if self.looks(hit)[1] & CLOSED != 0 {
                    around += if hit.front { -1 } else { 1 };
                }
                f32::INFINITY
            });
            around > 0
        });
        inside.count() >= 2
    }

    /// Whether nothing in a cube is shut off from these corners: each place there that is in
    /// nothing is seen from one of them, or from another place there that is.
    pub(crate) fn is_open(&self, from: Vec3, size: f32, corners: &[Vec3]) -> bool {
        // No ray leaves the cube by more than its places do.
        let (middle, reach) = (self.corner + from + size / 2.0, size * 0.53);
        if corners.is_empty() {
            return false;
        }
        // The land alone shuts nothing off.
        let has_walls = |i: u32| {
            let part = &self.parts[i as usize].1;
            part.kind != Kind::Ground && part.tree.is_in_cube(middle, reach)
        };
        if !self.boxes.any_close(middle, reach, &has_walls) {
            return true;
        }
        // The smallest cubes are near the camera, and around what has the most corners. Their
        // places go a little beyond the cube. None is at a round number, as walls are.
        let side = if size < 2.0 { 4 } else { 3 };
        let place = |i: i32| {
            let at = IVec3::new(i % side, i / side % side, i / (side * side)).as_vec3() + 0.5;
            let off_walls = Vec3::new(0.0031, 0.0043, 0.0037);
            from + (at / side as f32 * 1.4 - 0.2 + off_walls) * size
        };
        let sees = |at: Vec3, to: Vec3| {
            let way = to - at;
            let length = way.length();
            !self.is_hit(at, way / length, length)
        };
        let probes = corners;
        let mut corners = corners.to_vec();
        let mut places: Vec<_> = (0..side.pow(3)).map(place).collect();
        // Probes 4 m apart do not tell one side of a wall from the other.
        if size < 4.0 {
            places.extend(self.beside_surfaces(from, size));
        }
        let (mut seen, mut left): (Vec<_>, Vec<_>) = places.into_iter().partition(|at| {
            let found = corners.iter().position(|it| {
                let way = *it - *at;
                let length = way.length();
                let along = way / length;
                // Under the land or in something a ray meets a back, and then no light is missing
                // here, nor where nothing is between. One that is not alone may belong to an edge
                // that the ray touches.
                let hit = self.first_of(*at, along, length);
                hit.is_none_or(|(it, is_alone)| {
                    let is_closed = || is_alone && self.looks(it)[1] & CLOSED != 0;
                    !it.front && (self.kind(it) == Kind::Ground || is_closed())
                })
            });
            // Mostly the one that saw the place before sees this one, too.
            if let Some(i) = found {
                corners.swap(0, i);
            }
            found.is_some()
        });
        // One that is right at a surface is on neither side of it.
        let is_at_surface = |at: &Vec3| self.is_close(*at, 1e-3);
        left.retain(|at| !is_at_surface(at));
        while !left.is_empty() {
            if seen.is_empty() {
                // No light is missing in something, nor anywhere that is open to there.
                (seen, left) = left.into_iter().partition(|at| {
                    probes.iter().all(|it| self.is_behind(*at, *it)) || self.is_inside(*at)
                });
                if seen.is_empty() {
                    return left.is_empty();
                }
            }
            (seen, left) = left
                .into_iter()
                .partition(|at| seen.iter().any(|it| sees(*at, *it) && !is_at_surface(it)));
        }
        true
    }

    /// Whether the first surface from a place to another one shows its back. Where several are at
    /// the [`SAME`] place, as the bottom of a box and the ground that it stands on, one is enough.
    fn is_behind(&self, at: Vec3, to: Vec3) -> bool {
        let way = to - at;
        let (length, along) = (way.length(), way.normalize());
        let Some(first) = self.first_hit(at, along, length) else {
            return false;
        };
        let until = (first.distance + SAME).min(length);
        let mut is_behind = false;
        self.walk(at, along, until, |it| {
            is_behind |= !it.front;
            until
        });
        is_behind
    }

    /// Places in a cube from where surfaces ask for their light, of each triangle some. A narrow
    /// room that reaches into the cube is between all others. Only of what is built: nothing else
    /// has rooms with probes of their own, and there are millions of stones.
    fn beside_surfaces(&self, from: Vec3, size: f32) -> Vec<Vec3> {
        let places = RefCell::new(Vec::<(Vec3, Vec3)>::new());
        let middle = self.corner + from + size / 2.0;
        // To the corners of the cube, and as far off as surfaces ask.
        let reach = size / 2.0 + OFF;
        self.boxes.any_close(middle, reach, &|i| {
            let part = &self.parts[i as usize].1;
            if part.kind == Kind::Built {
                part.tree.close(middle, reach, |corners| {
                    let [a, b, c] = corners.map(|it| it - self.corner);
                    let off = (c - a).cross(b - a).normalize_or_zero() * OFF;
                    let [a, b, c] = [a, b, c].map(|it| it + off);
                    let (low, high) = (a.min(b).min(c), a.max(b).max(c));
                    if low.cmpgt(from + size).any() || high.cmplt(from).any() {
                        return;
                    }
                    let whole = [a, b, c].to_vec();
                    let inside = |shape: Vec<Vec3>, axis| between(&shape, axis, from[axis], size);
                    let shape = (0..3).fold(whole, inside);
                    if !shape.is_empty() {
                        let middle = shape.iter().sum::<Vec3>() / shape.len() as f32;
                        let corners = shape.iter().map(|it| it.lerp(middle, 0.1));
                        let mut places = places.borrow_mut();
                        for at in std::iter::once(middle).chain(corners) {
                            // One beside it that faces the same way is enough. One that does
                            // not can be on the other side of a wall.
                            let is_same = |(it, facing): &(Vec3, Vec3)| {
                                it.distance(at) < size / 4.0 && facing.dot(off) > 0.9 * OFF * OFF
                            };
                            if !places.iter().any(is_same) {
                                places.push((at, off));
                            }
                        }
                    }
                });
            }
            false
        });
        places.into_inner().into_iter().map(|it| it.0).collect()
    }

    /// Whether something is no farther from a place than this.
    pub(crate) fn is_close(&self, at: Vec3, reach: f32) -> bool {
        let at = self.corner + at;
        let is_close = |i: u32| self.parts[i as usize].1.tree.is_close(at, reach);
        self.boxes.any_close(at, reach, &is_close)
    }

    fn part(&self, hit: Hit) -> &Part {
        // They are in the order of their numbers.
        let i = self.parts.partition_point(|it| it.0 < hit.triangle.0);
        &self.parts[i].1
    }

    pub(crate) fn kind(&self, hit: Hit) -> Kind {
        self.part(hit).kind
    }

    fn looks(&self, hit: Hit) -> [u32; 2] {
        self.part(hit).looks[hit.triangle.1 as usize]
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
