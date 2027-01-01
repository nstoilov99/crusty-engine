//! What stands still around some cells, in parts that come and go with them.

use crate::tree::{Boxes, Item, Ray, Tree};
use crate::Triangle;
use glam::{IVec2, Vec2, Vec3};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The sides of a cell.
pub const CELL: i32 = 64;
/// Two surfaces this close, in metres, are at the same place: more than what is rounded off of
/// a distance.
const SAME: f32 = 1e-3;

pub fn cell_of(at: Vec3) -> IVec2 {
    (at.truncate() / CELL as f32).floor().as_ivec2()
}

/// The triangles of a cell, or some of them.
pub struct Part {
    cell: IVec2,
    /// Whether probes stand closer around it: not so for ground and props.
    is_built: bool,
    /// Measured from the corner of its cell. So a place has the same numbers near to it
    /// wherever in the world it is.
    tree: Tree,
    /// For each triangle what a probe keeps of it: its normal from the front and from the
    /// back, 16 bits each, and its colour.
    looks: Vec<[u32; 2]>,
}

impl Part {
    pub fn new(cell: IVec2, is_built: bool, triangles: &[Triangle]) -> Self {
        let corner = corner_of(cell);
        let places: Vec<[Vec3; 3]> = triangles
            .iter()
            .map(|it| it.corners.map(|it| it - corner))
            .collect();
        let looks = places.iter().zip(triangles).map(|([a, b, c], it)| {
            let normal = (*c - *a).cross(*b - *a).normalize_or(Vec3::Z);
            let color = (it.color.clamp(Vec3::ZERO, Vec3::ONE) * 255.0 + 0.5).as_uvec3();
            [
                pack_normal(normal) | pack_normal(-normal) << 16,
                color.x | color.y << 8 | color.z << 16,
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
    pub fn new(mut parts: Vec<Arc<Part>>) -> Self {
        parts.sort_by_key(|it| (it.cell.y, it.cell.x, !it.is_built));
        Self { parts }
    }

    /// Sorts triangles into parts by where their middles are.
    pub fn of(built: &[Triangle], others: &[Triangle]) -> Self {
        let mut parts: BTreeMap<([i32; 2], bool), Vec<Triangle>> = BTreeMap::new();
        for (triangles, is_built) in [(built, true), (others, false)] {
            for it in triangles {
                let middle = it.corners.iter().sum::<Vec3>() / 3.0;
                let key = (cell_of(middle).to_array(), is_built);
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
        // In steps that stay exact when it is measured from another cell's corner. So nothing
        // gets through between the ground of two cells.
        let from = (from * 4096.0).round() / 4096.0;
        let ray = Ray::new(from, along);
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

    /// What a probe keeps of a triangle: the normal of the side that was met, and the colour.
    pub(crate) fn look(&self, hit: Hit) -> [u32; 2] {
        // They are in the order of their numbers.
        let i = self.parts.partition_point(|it| it.0 < hit.triangle.0);
        let [normals, color] = self.parts[i].2.looks[hit.triangle.1 as usize];
        let normal = if hit.front {
            normals & 0xffff
        } else {
            normals >> 16
        };
        [normal, color]
    }
}
