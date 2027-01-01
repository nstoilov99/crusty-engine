//! Which triangle a ray meets first.
//!
//! The triangles are met as in Woop, Benthin and Wald, "Watertight Ray/Triangle
//! Intersection" (2013), in f64: two that share an edge work it out with the same numbers, so
//! nothing gets through between them.

use crate::Triangle;
use glam::{DVec3, Vec3};

/// Fewer triangles are not worth another box.
const LEAF: usize = 4;
/// How many places along an axis are tried to cut a box in two.
const BINS: usize = 16;
/// What a look into a box costs next to one at a triangle.
const BOX_COST: f32 = 1.0;
/// Below this a box is cut in halves, so that [`STACK`] is enough for any triangles.
const DEEPEST_CHOICE: usize = 56;
const STACK: usize = DEEPEST_CHOICE + 32;
/// From here on both halves are made at the same time.
const WORTH_A_THREAD: usize = 8192;

/// What a ray meets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The place of the triangle in the list that the tree was made of.
    pub triangle: u32,
    /// In lengths of the ray's direction.
    pub distance: f64,
    /// Whether the ray came to its front.
    pub front: bool,
}

/// Triangles, sorted into boxes in boxes.
pub struct Tree {
    /// As they were given.
    triangles: Vec<Triangle>,
    /// The corners of those that have an area, by the boxes that they are in, and their places
    /// in the list.
    corners: Vec<([Vec3; 3], u32)>,
    /// The first is around everything. After a box come those in its first half.
    boxes: Vec<Box3>,
}

#[derive(Clone, Copy, Debug)]
struct Box3 {
    min: Vec3,
    /// Of a leaf its first triangle, or else how far on the second half is.
    at: u32,
    max: Vec3,
    /// How many triangles are in it. 0 for one that has two halves.
    count: u32,
}

/// A triangle while the boxes are made.
#[derive(Clone, Copy)]
struct Item {
    min: Vec3,
    max: Vec3,
    /// Twice the middle of its box.
    middle: Vec3,
    number: u32,
}

/// Two surfaces this close, in metres, are at the same place: what the rounding of their corners
/// to `f32` does to one plane, some hundred metres from the origin. Less than how far off its
/// surface a path starts.
const SAME: f64 = 5e-5;

impl Tree {
    pub fn new(triangles: Vec<Triangle>) -> Self {
        let numbered = (0..).zip(&triangles);
        let mut items: Vec<Item> = numbered
            .filter(|(_, it)| it.across() != DVec3::ZERO)
            .map(|(number, it)| {
                let [a, b, c] = it.corners;
                let (min, max) = (a.min(b).min(c), a.max(b).max(c));
                Item {
                    min,
                    max,
                    middle: min + max,
                    number,
                }
            })
            .collect();
        let mut boxes = Vec::new();
        if !items.is_empty() {
            divide(&mut items, 0, 0, &mut boxes);
        }
        let corners = items
            .iter()
            .map(|it| (triangles[it.number as usize].corners, it.number))
            .collect();
        Self {
            triangles,
            corners,
            boxes,
        }
    }

    pub fn triangles(&self) -> &[Triangle] {
        &self.triangles
    }

    /// The first triangle on the way, up to this distance. Of several at the [`SAME`] place the
    /// one that came first in the list.
    pub fn first_hit(&self, from: DVec3, along: Vec3, until: f64) -> Option<Hit> {
        let ray = Ray::new(from, along);
        let mut first: Option<Hit> = None;
        let mut is_alone = true;
        self.walk(&ray, until, |hit| {
            let before = first.map_or(f64::INFINITY, |it| it.distance);
            is_alone &= (hit.distance - before).abs() > SAME;
            if hit.distance < before {
                first = Some(hit);
            }
            (hit.distance.min(before) + SAME).min(until)
        });
        if !is_alone {
            let same = (first?.distance + SAME).min(until);
            self.walk(&ray, same, |hit| {
                first = first.filter(|it| it.triangle < hit.triangle).or(Some(hit));
                same
            });
        }
        first
    }

    /// Whether anything is on the way, up to this distance.
    pub fn is_hit(&self, from: DVec3, along: Vec3, until: f64) -> bool {
        let mut is_hit = false;
        self.walk(&Ray::new(from, along), until, |_| {
            is_hit = true;
            -1.0
        });
        is_hit
    }

    /// Tells of each triangle on the way, in no order. `found` says how far it is still of
    /// interest.
    pub(crate) fn walk(&self, ray: &Ray, mut until: f64, mut found: impl FnMut(Hit) -> f64) {
        let mut later = [(0, 0.0); STACK];
        let mut waiting = 0;
        let Some(mut near) = self.boxes.first().and_then(|all| ray.reaches(all)) else {
            return;
        };
        let mut at = 0;
        loop {
            if near <= until {
                let this = &self.boxes[at];
                if this.count == 0 {
                    let halves = [at + 1, at + this.at as usize];
                    let [one, other] = halves.map(|half| ray.reaches(&self.boxes[half]));
                    match (one, other) {
                        (Some(one), Some(other)) => {
                            let [mut first, mut second] = [(halves[0], one), (halves[1], other)];
                            if other < one {
                                std::mem::swap(&mut first, &mut second);
                            }
                            later[waiting] = second;
                            waiting += 1;
                            (at, near) = first;
                            continue;
                        }
                        (Some(one), None) => {
                            (at, near) = (halves[0], one);
                            continue;
                        }
                        (None, Some(other)) => {
                            (at, near) = (halves[1], other);
                            continue;
                        }
                        (None, None) => {}
                    }
                } else {
                    let first = this.at as usize;
                    for (corners, number) in &self.corners[first..first + this.count as usize] {
                        if let Some((distance, front)) = ray.meets(corners) {
                            if distance <= until {
                                until = found(Hit {
                                    triangle: *number,
                                    distance,
                                    front,
                                });
                            }
                        }
                    }
                }
            }
            if waiting == 0 {
                return;
            }
            waiting -= 1;
            (at, near) = later[waiting];
        }
    }
}

/// Adds the box around these, which begin at `first` among all, and those in it. Puts them in
/// the order of the boxes.
fn divide(items: &mut [Item], first: u32, depth: usize, boxes: &mut Vec<Box3>) {
    let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for item in items.iter() {
        (min, max) = (min.min(item.min), max.max(item.max));
    }
    let this = boxes.len();
    // A little larger than they are: more than what is rounded off on the way to it.
    let more = Vec3::splat(1e-6) + min.abs().max(max.abs()) * 1e-6;
    boxes.push(Box3 {
        min: min - more,
        max: max + more,
        at: first,
        count: items.len() as u32,
    });
    if items.len() <= 1 {
        return;
    }
    let middle = match cut(items, max - min) {
        _ if depth >= DEEPEST_CHOICE => items.len() / 2,
        Some(Cut { axis, below, cost }) => {
            if items.len() <= LEAF && cost >= items.len() as f32 {
                return;
            }
            let mut middle = 0;
            for i in 0..items.len() {
                if items[i].middle[axis] < below {
                    items.swap(i, middle);
                    middle += 1;
                }
            }
            middle
        }
        // All in the same place.
        None if items.len() <= LEAF => return,
        None => items.len() / 2,
    };
    let (one, other) = items.split_at_mut(middle);
    let second = first + middle as u32;
    if one.len().min(other.len()) < WORTH_A_THREAD {
        divide(one, first, depth + 1, boxes);
        boxes[this].at = (boxes.len() - this) as u32;
        divide(other, second, depth + 1, boxes);
    } else {
        let mut others = Vec::new();
        rayon::join(
            || divide(one, first, depth + 1, boxes),
            || divide(other, second, depth + 1, &mut others),
        );
        boxes[this].at = (boxes.len() - this) as u32;
        boxes.extend(others);
    }
    boxes[this].count = 0;
}

struct Cut {
    axis: usize,
    below: f32,
    /// Of a look into both halves, in looks at a triangle.
    cost: f32,
}

/// The best place to cut: where the fewest rays go into both halves. `None` if no cut leaves
/// something on both sides.
fn cut(items: &[Item], size: Vec3) -> Option<Cut> {
    let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for item in items {
        (low, high) = (low.min(item.middle), high.max(item.middle));
    }
    let all = surface(size);
    let mut best: Option<Cut> = None;
    for axis in 0..3 {
        let (from, length) = (low[axis], high[axis] - low[axis]);
        let edge = |bin: usize| from + length * (bin as f32 / BINS as f32);
        // Else a bin has no length of its own.
        if length <= 0.0 || (1..BINS).any(|bin| edge(bin) <= edge(bin - 1)) {
            continue;
        }
        let nothing = (Vec3::INFINITY, Vec3::NEG_INFINITY, 0);
        let mut bins = [nothing; BINS];
        for item in items {
            let at = item.middle[axis];
            let mut bin = (((at - from) / length * BINS as f32) as usize).min(BINS - 1);
            // As the cut will see it, whatever was rounded here.
            while bin > 0 && at < edge(bin) {
                bin -= 1;
            }
            while bin + 1 < BINS && at >= edge(bin + 1) {
                bin += 1;
            }
            let (min, max, count) = &mut bins[bin];
            (*min, *max) = (min.min(item.min), max.max(item.max));
            *count += 1;
        }
        let join = |a: (Vec3, Vec3, usize), b: (Vec3, Vec3, usize)| {
            (a.0.min(b.0), a.1.max(b.1), a.2 + b.2)
        };
        let cost = |(min, max, count): (Vec3, Vec3, usize)| surface(max - min) * count as f32;
        let mut after = [0.0; BINS];
        let mut sum = nothing;
        for bin in (1..BINS).rev() {
            sum = join(sum, bins[bin]);
            after[bin] = if sum.2 > 0 { cost(sum) } else { f32::NAN };
        }
        sum = nothing;
        for bin in 1..BINS {
            sum = join(sum, bins[bin - 1]);
            if sum.2 == 0 || after[bin].is_nan() {
                continue;
            }
            let cost = BOX_COST + (cost(sum) + after[bin]) / all;
            if best.as_ref().is_none_or(|it| cost < it.cost) {
                best = Some(Cut {
                    axis,
                    below: edge(bin),
                    cost,
                });
            }
        }
    }
    best
}

fn surface(size: Vec3) -> f32 {
    size.x * size.y + size.y * size.z + size.z * size.x
}

/// With what each box and each triangle needs of it.
pub(crate) struct Ray {
    from: DVec3,
    /// 1 over the direction, with something very small for 0: infinity times 0 is no number.
    over: DVec3,
    /// The axes, the last of which it goes along most, and the others turned so that the
    /// corners go round as before.
    axes: [usize; 3],
    shear: DVec3,
}

impl Ray {
    pub(crate) fn new(from: DVec3, along: Vec3) -> Self {
        let along = along.as_dvec3();
        let over = DVec3::from(along.to_array().map(|part| match part.abs() < 1e-300 {
            true => 1e300f64.copysign(part),
            false => 1.0 / part,
        }));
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
            from,
            over,
            axes: [x, y, z],
            shear: DVec3::new(along[x], along[y], 1.0) / along[z],
        }
    }

    /// How far it is to a box, if it gets there.
    fn reaches(&self, it: &Box3) -> Option<f64> {
        let one = (it.min.as_dvec3() - self.from) * self.over;
        let other = (it.max.as_dvec3() - self.from) * self.over;
        let near = one.min(other).max_element().max(0.0);
        let far = one.max(other).min_element();
        (near <= far).then_some(near)
    }

    /// How far it is to a triangle, and whether it comes to its front.
    fn meets(&self, corners: &[Vec3; 3]) -> Option<(f64, bool)> {
        let [x, y, z] = self.axes;
        // As seen along the ray: what is left and up of it, and how far it is.
        let [a, b, c] = corners.map(|corner| {
            let corner = corner.as_dvec3() - self.from;
            DVec3::new(
                corner[x] - self.shear.x * corner[z],
                corner[y] - self.shear.y * corner[z],
                corner[z] * self.shear.z,
            )
        });
        // The neighbour at an edge gets the same with the other sign, to the last bit.
        let u = c.x * b.y - c.y * b.x;
        let v = a.x * c.y - a.y * c.x;
        let w = b.x * a.y - b.y * a.x;
        if (u < 0.0 || v < 0.0 || w < 0.0) && (u > 0.0 || v > 0.0 || w > 0.0) {
            return None;
        }
        let all = u + v + w;
        if all == 0.0 {
            return None;
        }
        let distance = (u * a.z + v * b.z + w * c.z) / all;
        (distance > 0.0).then_some((distance, all < 0.0))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::random::Random;
    use rayon::prelude::*;

    fn triangle(corners: [Vec3; 3]) -> Triangle {
        Triangle {
            corners,
            color: Vec3::ONE,
        }
    }

    /// The twelve triangles of a box, whose fronts look out.
    pub(crate) fn box_of(min: Vec3, max: Vec3, color: Vec3) -> Vec<Triangle> {
        let mut all = Vec::new();
        for axis in 0..3 {
            for side in [0.0, 1.0] {
                let corner = |u: f32, v: f32| {
                    let mut at = Vec3::ZERO;
                    at[axis] = side;
                    at[(axis + 1) % 3] = u;
                    at[(axis + 2) % 3] = v;
                    min + at * (max - min)
                };
                let [a, b, c, d] = [
                    corner(0.0, 0.0),
                    corner(1.0, 0.0),
                    corner(1.0, 1.0),
                    corner(0.0, 1.0),
                ];
                let corners = match side > 0.5 {
                    true => [[a, c, b], [a, d, c]],
                    false => [[a, b, c], [a, c, d]],
                };
                all.extend(corners.map(|corners| Triangle { corners, color }));
            }
        }
        all
    }

    fn vector(random: &mut Random) -> Vec3 {
        Vec3::from([0; 3].map(|_| (random.part() * 2.0 - 1.0) as f32))
    }

    fn first_of_all(all: &[Triangle], from: DVec3, along: Vec3, until: f64) -> Option<Hit> {
        let ray = Ray::new(from, along);
        let hits = (0..).zip(all).filter_map(|(triangle, it)| {
            let (distance, front) = ray.meets(&it.corners)?;
            let hit = Hit {
                triangle,
                distance,
                front,
            };
            (distance <= until).then_some(hit)
        });
        let hits: Vec<Hit> = hits.collect();
        let nearest = hits.iter().map(|it| it.distance).min_by(f64::total_cmp)?;
        hits.into_iter().find(|it| it.distance <= nearest + SAME)
    }

    /// Boxes that touch and lie in each other, a fine surface, long thin triangles, and some
    /// without an area or twice in the same place.
    fn all_sorts(random: &mut Random) -> Vec<Triangle> {
        let mut all = Vec::new();
        for _ in 0..40 {
            let at = (vector(random) * 8.0).round();
            let size = (vector(random) * 3.0).abs().ceil();
            all.extend(box_of(at, at + size, Vec3::ONE));
        }
        let height = |x: i32, y: i32| ((x * 7 + y * 13) % 5) as f32 * 0.1 - 9.0;
        for (x, y) in (-20..20).flat_map(|y| (-20..20).map(move |x| (x, y))) {
            let at = |x, y| Vec3::new(x as f32 * 0.5, y as f32 * 0.5, height(x, y));
            let [a, b, c, d] = [at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)];
            all.extend([[a, c, b], [a, d, c]].map(triangle));
        }
        for _ in 0..300 {
            let (at, along) = (vector(random) * 9.0, vector(random) * 9.0);
            all.push(triangle([at, at + along, at + vector(random) * 0.02]));
        }
        let at = vector(random);
        all.push(triangle([at, at, at + Vec3::X]));
        all.push(triangle([at; 3]));
        all.extend([triangle([at, at + Vec3::X, at + Vec3::Y]); 40]);
        all
    }

    #[test]
    fn the_tree_finds_what_going_through_every_triangle_finds() {
        let random = &mut Random::new(20);
        let all = all_sorts(random);
        let tree = Tree::new(all.clone());
        let hits = (0..100_000usize).into_par_iter().filter(|&i| {
            let random = &mut Random::new(i as u64);
            let mut from = vector(random) * 12.0;
            let mut along = vector(random);
            match i % 4 {
                // Along the axes, over whole numbers: in the sides of the boxes and along
                // their edges.
                0 => {
                    from = from.round();
                    along = Vec3::AXES[i / 4 % 3] * if i % 8 < 4 { 1.0 } else { -1.0 };
                }
                // Through a corner.
                1 => along = all[i % all.len()].corners[i % 3] - from,
                _ => {}
            }
            let until = if i % 3 == 0 { 5.0 } else { f64::INFINITY };
            let from = from.as_dvec3();
            let expected = first_of_all(&all, from, along, until);
            assert_eq!(tree.first_hit(from, along, until), expected, "ray {i}");
            assert_eq!(tree.is_hit(from, along, until), expected.is_some());
            expected.is_some()
        });
        let hits = hits.count();
        println!("{hits} hits");
        assert!((20_000..80_000).contains(&hits));
    }

    /// Their distances differ in the last bit.
    #[test]
    fn of_two_in_one_plane_the_first_in_the_list_counts() {
        let all = [3.0, 1.0].map(|far| triangle([Vec3::ZERO, Vec3::Y, Vec3::X * far]));
        let from = Vec3::new(0.25, 0.25, 0.1).as_dvec3();
        for all in [all, [all[1], all[0]]] {
            let hit = Tree::new(all.to_vec()).first_hit(from, -Vec3::Z, 1.0);
            assert_eq!(hit.map(|it| it.triangle), Some(0));
        }
    }

    /// One before them in the list that is a hair too far, though at the same place.
    #[test]
    fn nothing_beyond_the_end_counts() {
        let at = |x: f32| {
            triangle([Vec3::ZERO, Vec3::Y * 4.0, Vec3::Z * 4.0].map(|it| it + Vec3::X * x))
        };
        let all = vec![at(5.000_001), at(5.0), at(5.0)];
        let from = DVec3::new(0.0, 1.0, 1.0);
        for (until, expected) in [(5.0, 1), (6.0, 0)] {
            let hit = Tree::new(all.clone()).first_hit(from, Vec3::X, until);
            assert_eq!(hit, first_of_all(&all, from, Vec3::X, until));
            assert_eq!(hit.map(|it| it.triangle), Some(expected));
        }
    }

    #[test]
    fn nothing_gets_out_of_a_closed_surface() {
        let random = &mut Random::new(3);
        // A ball with 16 x 32 sides, in which many triangles share their edges and corners.
        let at = |up: usize, around: usize| {
            let (up, around) = (up as f32 / 16.0, (around % 32) as f32 / 16.0);
            let (side, height) = match up {
                0.0 | 1.0 => (0.0, 1.0 - 2.0 * up),
                _ => (up * std::f32::consts::PI).sin_cos(),
            };
            let (sin, cos) = (around * std::f32::consts::PI).sin_cos();
            Vec3::new(side * cos, side * sin, height) * 3.3 + Vec3::new(400.0, -700.0, 20.0)
        };
        let mut all = Vec::new();
        for (up, around) in (0..16).flat_map(|up| (0..32).map(move |around| (up, around))) {
            let [a, b] = [at(up, around), at(up, around + 1)];
            let [c, d] = [at(up + 1, around), at(up + 1, around + 1)];
            all.extend([[a, c, b], [b, c, d]].map(triangle));
        }
        let tree = Tree::new(all.clone());
        let middle = DVec3::new(400.0, -700.0, 20.0);
        for i in 0..200_000 {
            let from = middle + (vector(random) * 1.5).as_dvec3();
            // To a corner, to the middle of an edge, and anywhere.
            let [a, b, _] = all[i % all.len()].corners.map(|it| it.as_dvec3());
            let along = match i % 3 {
                0 => (a - from).as_vec3(),
                1 => ((a + b) / 2.0 - from).as_vec3(),
                _ => vector(random),
            };
            if along != Vec3::ZERO {
                assert!(tree.is_hit(from, along, f64::INFINITY), "{i}: {along}");
            }
        }
    }

    #[test]
    fn a_front_is_where_the_corners_go_round_clockwise() {
        let tree = Tree::new(box_of(Vec3::ZERO, Vec3::ONE, Vec3::ONE));
        for axis in Vec3::AXES {
            for side in [1.0, -1.0] {
                let middle = DVec3::splat(0.5);
                let outside = middle - (axis * side * 3.0).as_dvec3();
                let to_it = tree.first_hit(outside, axis * side, 9.0).expect("there");
                assert!(to_it.front && (to_it.distance - 2.5).abs() < 1e-9);
                let normal = tree.triangles()[to_it.triangle as usize].across();
                assert!(normal
                    .normalize()
                    .abs_diff_eq((-axis * side).as_dvec3(), 1e-9));
                let from_inside = tree.first_hit(middle, axis * side, 9.0).expect("there");
                assert!(!from_inside.front);
                assert_eq!(tree.first_hit(outside, axis * side, 2.4), None);
            }
        }
        let nothing = Tree::new(Vec::new());
        assert_eq!(nothing.first_hit(DVec3::ZERO, Vec3::X, f64::INFINITY), None);
    }
}
