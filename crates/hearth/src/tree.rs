//! Boxes in boxes, four at a time, and the triangles in them, four at a time.

use glam::{BVec4A, DVec3, Vec3, Vec4};

/// How many places along an axis are tried to cut a box in two.
const BINS: usize = 16;
/// From here on a box is cut in halves, so that [`STACK`] is enough for any triangles.
const DEEPEST_CHOICE: usize = 24;
/// Three wait at each level. Below the deepest choice each level has a quarter of the one before.
const STACK: usize = 3 * (DEEPEST_CHOICE + 16);
/// Some steps of an `f32`: by how much at most it is rounded on which side of an edge a ray is.
const ROUNDED: f32 = 1.0 / (1 << 21) as f32;
/// A child that is no node.
const LEAF: u32 = 1 << 31;

/// Three numbers of four things.
type Four3 = [Vec4; 3];

struct Node {
    min: Four3,
    max: Four3,
    /// The place of a node, or the number of a leaf with [`LEAF`].
    children: [u32; 4],
    /// A bit for each that there is.
    filled: u32,
}

struct FourTriangles {
    corners: [Four3; 3],
    /// The place of each in the list. One that is there twice fills up the four.
    numbers: [u32; 4],
}

impl FourTriangles {
    fn each(&self) -> [[Vec3; 3]; 4] {
        let corner = |i: usize| move |[x, y, z]: &Four3| Vec3::new(x[i], y[i], z[i]);
        [0, 1, 2, 3].map(|i| self.corners.each_ref().map(corner(i)))
    }
}

/// From a place to the nearest one of a triangle.
fn distance(at: Vec3, [a, b, c]: [Vec3; 3]) -> f32 {
    let normal = (b - a).cross(c - a);
    let edges = [[a, b], [b, c], [c, a]];
    let is_over = |[from, to]: [Vec3; 2]| (to - from).cross(at - from).dot(normal) >= 0.0;
    if edges.into_iter().all(is_over) {
        return (at - a).dot(normal).abs() / normal.length();
    }
    let to_edge = edges.map(|[from, to]| {
        let along = to - from;
        let share = (at - from).dot(along) / along.length_squared().max(f32::MIN_POSITIVE);
        at.distance(from + along * share.clamp(0.0, 1.0))
    });
    to_edge.into_iter().fold(f32::INFINITY, f32::min)
}

/// Things with a box around each, sorted into boxes of boxes.
pub struct Boxes {
    nodes: Vec<Node>,
}

/// Something with a box around it.
#[derive(Clone, Copy)]
pub struct Item {
    pub min: Vec3,
    pub max: Vec3,
    pub number: u32,
}

impl Item {
    fn twice_the_middle(&self) -> Vec3 {
        self.min + self.max
    }
}

pub fn around(items: &[Item]) -> (Vec3, Vec3) {
    let nothing = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    let join = |(min, max): (Vec3, Vec3), it: &Item| (min.min(it.min), max.max(it.max));
    items.iter().fold(nothing, join)
}

impl Boxes {
    /// `leaf` gets up to so many of them, and gives the number that [`Self::walk`] has for them.
    pub fn new(items: &mut [Item], together: usize, mut leaf: impl FnMut(&[Item]) -> u32) -> Self {
        let mut boxes = Self { nodes: Vec::new() };
        if !items.is_empty() {
            boxes.add(items, 0, together, &mut leaf);
        }
        boxes
    }

    fn add(
        &mut self,
        items: &mut [Item],
        depth: usize,
        together: usize,
        leaf: &mut impl FnMut(&[Item]) -> u32,
    ) -> u32 {
        let this = self.nodes.len();
        self.nodes.push(Node {
            min: [Vec4::INFINITY; 3],
            max: [Vec4::NEG_INFINITY; 3],
            children: [0; 4],
            filled: 0,
        });
        let (one, other) = cut(items, depth, together);
        let (first, second) = cut(one, depth, together);
        let (third, fourth) = cut(other, depth, together);
        for (i, part) in [first, second, third, fourth].into_iter().enumerate() {
            if part.is_empty() {
                continue;
            }
            let (min, max) = around(part);
            // More than what is rounded off on the way to it.
            let more = min.abs().max(max.abs()) * 1e-6 + 1e-5;
            let child = match part.len() <= together {
                true => LEAF | leaf(part),
                false => self.add(part, depth + 1, together, leaf),
            };
            let node = &mut self.nodes[this];
            node.children[i] = child;
            node.filled |= 1 << i;
            for axis in 0..3 {
                node.min[axis][i] = min[axis] - more[axis];
                node.max[axis][i] = max[axis] + more[axis];
            }
        }
        this as u32
    }

    /// Tells of each leaf on the way, the nearer ones of a box first. `found` gets how far the
    /// ray is still of interest, and says it anew.
    #[inline]
    pub fn walk(&self, ray: &Ray, mut until: f32, mut found: impl FnMut(u32, f32) -> f32) {
        if self.nodes.is_empty() {
            return;
        }
        let mut later = [(0u32, 0f32); STACK];
        let mut waiting = 0;
        let mut at = 0;
        loop {
            if at & LEAF == 0 {
                let node = &self.nodes[at as usize];
                let (near, mut is_hit) = ray.reaches(&node.min, &node.max, until);
                is_hit &= node.filled;
                let near = near.to_array();
                let first = waiting;
                while is_hit != 0 {
                    let i = is_hit.trailing_zeros() as usize;
                    is_hit &= is_hit - 1;
                    // The nearest comes last.
                    let mut place = waiting;
                    while place > first && later[place - 1].1 < near[i] {
                        later[place] = later[place - 1];
                        place -= 1;
                    }
                    later[place] = (node.children[i], near[i]);
                    waiting += 1;
                }
            } else {
                until = found(at & !LEAF, until);
            }
            loop {
                if waiting == 0 {
                    return;
                }
                waiting -= 1;
                if later[waiting].1 <= until {
                    at = later[waiting].0;
                    break;
                }
            }
        }
    }
}

impl Boxes {
    /// Whether `found` says yes to one of the leaves that are less than `reach` from a place.
    pub fn any_close(&self, at: Vec3, reach: f32, found: &impl Fn(u32) -> bool) -> bool {
        let is_in = |node: &Node, i: usize| {
            let far = |axis: usize| {
                let low = at[axis] + reach < node.min[axis][i];
                low || at[axis] - reach > node.max[axis][i]
            };
            node.filled >> i & 1 == 1 && !(0..3).any(far)
        };
        let mut later = if self.nodes.is_empty() {
            vec![]
        } else {
            vec![0]
        };
        while let Some(this) = later.pop() {
            if this & LEAF != 0 {
                if found(this & !LEAF) {
                    return true;
                }
                continue;
            }
            let node = &self.nodes[this as usize];
            let close = (0..4).filter(|i| is_in(node, *i));
            later.extend(close.map(|i| node.children[i]));
        }
        false
    }
}

/// Triangles in boxes.
pub struct Tree {
    boxes: Boxes,
    leaves: Vec<FourTriangles>,
    pub min: Vec3,
    pub max: Vec3,
}

impl Tree {
    pub fn new(triangles: &[[Vec3; 3]]) -> Self {
        let mut items: Vec<Item> = (0..)
            .zip(triangles)
            .filter(|(_, [a, b, c])| (*c - *a).cross(*b - *a) != Vec3::ZERO)
            .map(|(number, [a, b, c])| Item {
                min: a.min(*b).min(*c),
                max: a.max(*b).max(*c),
                number,
            })
            .collect();
        let (min, max) = around(&items);
        let mut leaves = Vec::new();
        let boxes = Boxes::new(&mut items, 4, |items| {
            let numbers = [0, 1, 2, 3].map(|i: usize| items[i.min(items.len() - 1)].number);
            let corners = [0, 1, 2].map(|corner| {
                let of_four = numbers.map(|it| triangles[it as usize][corner]);
                [0, 1, 2].map(|axis| Vec4::from(of_four.map(|it| it[axis])))
            });
            leaves.push(FourTriangles { corners, numbers });
            (leaves.len() - 1) as u32
        });
        Self {
            boxes,
            leaves,
            min,
            max,
        }
    }

    /// Of all triangles that have an area. Some come twice.
    pub fn corners(&self) -> impl Iterator<Item = [Vec3; 3]> + '_ {
        self.leaves.iter().flat_map(FourTriangles::each)
    }

    /// Tells of the triangles in the boxes that are less than `reach` from a place, on each axis.
    pub fn close(&self, at: Vec3, reach: f32, found: impl Fn([Vec3; 3])) {
        self.boxes.any_close(at, reach, &|leaf| {
            self.leaves[leaf as usize]
                .each()
                .into_iter()
                .for_each(&found);
            false
        });
    }

    /// Whether the box around a triangle reaches into the cube that goes this far from a place.
    pub fn is_in_cube(&self, at: Vec3, reach: f32) -> bool {
        let (min, max) = (at - reach, at + reach);
        let is_in = |[a, b, c]: [Vec3; 3]| {
            a.min(b).min(c).cmple(max).all() && a.max(b).max(c).cmpge(min).all()
        };
        self.boxes.any_close(at, reach, &|leaf| {
            self.leaves[leaf as usize].each().into_iter().any(is_in)
        })
    }

    /// Whether a triangle is no farther from a place than this.
    pub fn is_close(&self, at: Vec3, reach: f32) -> bool {
        self.boxes.any_close(at, reach, &|leaf| {
            let four = self.leaves[leaf as usize].each();
            four.into_iter().any(|it| distance(at, it) <= reach)
        })
    }

    /// Tells of each triangle on the way, in no order. `found` gets its number, how far it is
    /// and whether the ray comes to its front, and says how far the ray is still of interest.
    #[inline]
    pub fn walk(&self, ray: &Ray, until: f32, mut found: impl FnMut(u32, f32, bool) -> f32) -> f32 {
        let mut left = until;
        self.boxes.walk(ray, until, |leaf, mut until| {
            let four = &self.leaves[leaf as usize];
            let (mut distance, mut front, mut is_hit, mut is_close) = ray.meets(&four.corners);
            while is_close != 0 {
                let i = is_close.trailing_zeros() as usize;
                is_close &= is_close - 1;
                if let Some((far, is_front)) = ray.meets_exactly(four.each()[i]) {
                    is_hit |= 1 << i;
                    distance[i] = far;
                    front.set(i, is_front);
                }
            }
            let mut before = u32::MAX;
            while is_hit != 0 {
                let i = is_hit.trailing_zeros() as usize;
                is_hit &= is_hit - 1;
                // The last one fills up its four.
                if distance[i] <= until && four.numbers[i] != before {
                    before = four.numbers[i];
                    until = found(before, distance[i], front.test(i));
                }
            }
            left = until;
            until
        });
        left
    }
}

/// Puts them in an order with a place to cut them in two, where the fewest rays go into both.
/// Up to `together` stay in one.
fn cut(items: &mut [Item], depth: usize, together: usize) -> (&mut [Item], &mut [Item]) {
    if items.len() <= together {
        return items.split_at_mut(items.len());
    }
    let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for item in items.iter() {
        let middle = item.twice_the_middle();
        (low, high) = (low.min(middle), high.max(middle));
    }
    let bin_of = |item: &Item, axis: usize| {
        let share = (item.twice_the_middle()[axis] - low[axis]) / (high[axis] - low[axis]);
        ((share * BINS as f32) as usize).min(BINS - 1)
    };
    let mut best = (f32::INFINITY, 0, 0);
    for axis in (0..3).filter(|axis| depth < DEEPEST_CHOICE && high[*axis] > low[*axis]) {
        let nothing = (Vec3::INFINITY, Vec3::NEG_INFINITY, 0);
        let mut bins = [nothing; BINS];
        for item in items.iter() {
            let (min, max, count) = &mut bins[bin_of(item, axis)];
            (*min, *max, *count) = (min.min(item.min), max.max(item.max), *count + 1);
        }
        let join =
            |a: (Vec3, Vec3, u32), b: (Vec3, Vec3, u32)| (a.0.min(b.0), a.1.max(b.1), a.2 + b.2);
        let cost = |(min, max, count): (Vec3, Vec3, u32)| match count {
            0 => f32::INFINITY,
            _ => {
                let size = max - min;
                let surface = size.x * size.y + size.y * size.z + size.z * size.x;
                surface * count.div_ceil(together as u32) as f32
            }
        };
        let mut after = [0.0; BINS];
        let mut sum = nothing;
        for bin in (1..BINS).rev() {
            sum = join(sum, bins[bin]);
            after[bin] = cost(sum);
        }
        sum = nothing;
        for bin in 1..BINS {
            sum = join(sum, bins[bin - 1]);
            let cost = cost(sum) + after[bin];
            if cost < best.0 {
                best = (cost, axis, bin);
            }
        }
    }
    let (cost, axis, bin) = best;
    if cost == f32::INFINITY {
        return items.split_at_mut(items.len() / 2);
    }
    let mut middle = 0;
    for i in 0..items.len() {
        if bin_of(&items[i], axis) < bin {
            items.swap(i, middle);
            middle += 1;
        }
    }
    items.split_at_mut(middle)
}

/// With what each box and each triangle needs of it. The triangles are met as in Woop, Benthin
/// and Wald, "Watertight Ray/Triangle Intersection" (2013), and close to an edge with longer
/// numbers: nothing gets through between two that share one.
pub struct Ray {
    from: Four3,
    /// 1 over the direction, with something very small for 0: infinity times 0 is no number.
    over: Four3,
    /// The axes, the last of which it goes along most, and the others turned so that the
    /// corners go round as before.
    axes: [usize; 3],
    shear: Four3,
    /// Where it starts, and its direction.
    exact: [DVec3; 2],
}

impl Ray {
    pub fn new(from: Vec3, along: Vec3) -> Self {
        let over = along.to_array().map(|part| match part.abs() < 1e-30 {
            true => 1e30f32.copysign(part),
            false => 1.0 / part,
        });
        let size = along.abs();
        let z = match size {
            _ if size.z >= size.x && size.z >= size.y => 2,
            _ if size.y >= size.x => 1,
            _ => 0,
        };
        let (mut x, mut y) = ((z + 1) % 3, (z + 2) % 3);
        if along[z] < 0.0 {
            std::mem::swap(&mut x, &mut y);
        }
        Self {
            from: from.to_array().map(Vec4::splat),
            over: over.map(Vec4::splat),
            axes: [x, y, z],
            shear: [along[x] / along[z], along[y] / along[z], 1.0 / along[z]].map(Vec4::splat),
            exact: [from, along].map(|it| it.as_dvec3()),
        }
    }

    /// How far it is to each of four boxes, and a bit for those it gets to.
    fn reaches(&self, min: &Four3, max: &Four3, until: f32) -> (Vec4, u32) {
        let (mut near, mut far) = (Vec4::ZERO, Vec4::splat(until));
        for axis in 0..3 {
            let one = (min[axis] - self.from[axis]) * self.over[axis];
            let other = (max[axis] - self.from[axis]) * self.over[axis];
            near = near.max(one.min(other));
            far = far.min(one.max(other));
        }
        // More than what was rounded off.
        (near, near.cmple(far * 1.000_001).bitmask())
    }

    /// How far it is to each of four triangles, whether it comes to their fronts, a bit for
    /// those that it meets, and one for those with an edge so close that it is not known.
    fn meets(&self, corners: &[Four3; 3]) -> (Vec4, BVec4A, u32, u32) {
        let [x, y, z] = self.axes;
        let [shear_x, shear_y, over_z] = self.shear;
        // As seen along the ray: what is left and up of it, and how far it is.
        let [a, b, c] = corners.each_ref().map(|corner| {
            let ahead = corner[z] - self.from[z];
            [
                corner[x] - self.from[x] - shear_x * ahead,
                corner[y] - self.from[y] - shear_y * ahead,
                ahead,
            ]
        });
        let u = c[0] * b[1] - c[1] * b[0];
        let v = a[0] * c[1] - a[1] * c[0];
        let w = b[0] * a[1] - b[1] * a[0];
        let largest = |of: [Vec4; 3]| of[0].max(of[1]).max(of[2]);
        let beside = largest([a, b, c].map(|it| it[0].abs() + it[1].abs()));
        let ahead = largest([a, b, c].map(|it| it[2].abs()));
        let rounded = beside * (beside + ahead) * ROUNDED;
        let all = u + v + w;
        // All are turned so that what is inside is more than zero.
        let front = all.cmplt(Vec4::ZERO);
        let least = Vec4::select(front, -largest([u, v, w]), u.min(v).min(w));
        let distance = (u * a[2] + v * b[2] + w * c[2]) / all * over_z;
        let is_hit = least.cmpgt(rounded) & distance.cmpgt(Vec4::ZERO);
        let is_close = least.abs().cmple(rounded);
        (distance, front, is_hit.bitmask(), is_close.bitmask())
    }

    /// The same for one triangle with numbers twice as long. An edge is inside, as far as these
    /// are rounded: so it is for what is on both of its sides, also where one of them has a
    /// corner in the middle of the edge.
    #[cold]
    fn meets_exactly(&self, corners: [Vec3; 3]) -> Option<(f32, bool)> {
        const ROUNDED: f64 = 1.0 / (1u64 << 48) as f64;
        let [x, y, z] = self.axes;
        let (from, along) = (self.exact[0], self.exact[1]);
        let [a, b, c] = corners.map(|corner| {
            let to = corner.as_dvec3() - from;
            let ahead = to[z] / along[z];
            [to[x] - along[x] * ahead, to[y] - along[y] * ahead, ahead]
        });
        let u = c[0] * b[1] - c[1] * b[0];
        let v = a[0] * c[1] - a[1] * c[0];
        let w = b[0] * a[1] - b[1] * a[0];
        let front = u + v + w < 0.0;
        let all = [a, b, c].into_iter().flatten();
        let largest = all.fold(0.0, |largest: f64, it| largest.max(it.abs()));
        let inside = |it: f64| {
            let it = if front { -it } else { it };
            (it >= -largest * largest * ROUNDED).then_some(it.max(0.0))
        };
        let (u, v, w) = (inside(u)?, inside(v)?, inside(w)?);
        let distance = (u * a[2] + v * b[2] + w * c[2]) / (u + v + w);
        // No number at all where it goes along the triangle.
        (distance > 0.0).then_some((distance as f32, front))
    }
}
