//! Places to measure light at.

use crate::random::Random;
use crate::tree::Ray;
use crate::Tree;
use glam::Vec3;

/// A place on a surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub position: Vec3,
    /// Out of the surface, as long as 1.
    pub normal: Vec3,
}

impl Tree {
    /// Places on the fronts of these triangles, spread evenly: about one for every square whose
    /// sides are `apart` long. Not where something else covers the surface, as the ground under
    /// a house: everything has to be closed for that. Of several surfaces at the same place only
    /// the first in the list has any.
    pub fn points(&self, apart: f32) -> Vec<Point> {
        let random = &mut Random::new(5);
        let each = f64::from(apart).powi(2);
        // How much of a square was left over from the triangles before.
        let mut left = random.part();
        let mut points = Vec::new();
        for (triangle, number) in self.triangles().iter().zip(1..) {
            let out = triangle.across();
            left += out.length() / 2.0 / each;
            let [a, b, c] = triangle.corners;
            let normal = out.normalize_or_zero().as_vec3();
            let first = random.parts();
            for i in 0..left as u64 {
                // Steps that never come close to an earlier one (the "R2" sequence).
                let step = |part: f64, by: f64| (part + by * i as f64).fract() as f32;
                let [mut u, mut v] = [
                    step(first[0], 0.754_877_666_246_693),
                    step(first[1], 0.569_840_290_998_053),
                ];
                if u + v > 1.0 {
                    (u, v) = (1.0 - u, 1.0 - v);
                }
                let point = Point {
                    position: a + (b - a) * u + (c - a) * v,
                    normal,
                };
                if !self.is_covered(&point, number) && !self.is_double(&point, number) {
                    points.push(point);
                }
            }
            left = left.fract();
        }
        points
    }

    /// Spike: whether a place is inside of something closed.
    pub fn is_inside(&self, place: Vec3) -> bool {
        let point = Point {
            position: place,
            normal: Vec3::ZERO,
        };
        self.is_covered(&point, 77)
    }

    /// Whether a triangle before that with this number, counted from 1, has the same place.
    fn is_double(&self, point: &Point, number: u64) -> bool {
        let from = point.position.as_dvec3() + point.normal.as_dvec3() * 1e-4;
        let mut is_double = false;
        // As far to both sides, for the planes of two are not rounded alike.
        self.walk(&Ray::new(from, -point.normal), 2e-4, |hit| {
            is_double |= hit.front && u64::from(hit.triangle) + 1 < number;
            2e-4
        });
        is_double
    }

    /// Whether the front of a surface is inside of something there.
    fn is_covered(&self, point: &Point, seed: u64) -> bool {
        let from = point.position.as_dvec3() + point.normal.as_dvec3() * 1e-4;
        let random = &mut Random::new(seed);
        // Out of something that is closed a ray comes once more often than into it. Of three,
        // one may pass right through an edge.
        let inside = (0..3).filter(|_| {
            let along = [0; 3].map(|_| (random.part() * 2.0 - 1.0) as f32);
            let mut around = 0;
            self.walk(&Ray::new(from, along.into()), f64::INFINITY, |hit| {
                around += if hit.front { -1 } else { 1 };
                f64::INFINITY
            });
            around > 0
        });
        inside.count() >= 2
    }
}

#[cfg(test)]
mod tests {
    use crate::tree::tests::box_of;
    use crate::Tree;
    use glam::{EulerRot, Quat, Vec3};

    #[test]
    fn two_surfaces_in_one_plane_have_the_points_of_one() {
        let boxes = [[3.0, 1.0, 1.0], [2.0, 2.0, 1.0]];
        let boxes = boxes.map(|size| box_of(Vec3::ZERO, size.into(), Vec3::ONE));
        // Their corners are rounded, each box's in its own way.
        let turn = Quat::from_euler(EulerRot::XYZ, 0.1, 0.2, 0.7);
        let place = Vec3::new(211.3, -187.7, 31.9);
        for (turn, place) in [(Quat::IDENTITY, Vec3::ZERO), (turn, place)] {
            let mut all = boxes.concat();
            for corner in all.iter_mut().flat_map(|it| &mut it.corners) {
                *corner = turn * *corner + place;
            }
            let points = Tree::new(all).points(0.05);
            // The floor is 3 + 4 m² large, and 2 m² of that are in both.
            let down = turn * -Vec3::Z;
            let floor = points.iter().filter(|it| it.normal.dot(down) > 0.9);
            let count = floor.count() as f32;
            assert!((count / 400.0 - 5.0).abs() < 0.1, "{count}");
        }
    }

    #[test]
    fn points_are_spread_evenly_and_only_where_light_can_get() {
        // A room of 4 x 4 x 3 m on a large floor, whose walls stand in the floor and in each
        // other.
        let wall = |min: [f32; 3], max: [f32; 3]| box_of(min.into(), max.into(), Vec3::ONE);
        let all = [
            wall([-10.0, -10.0, -1.0], [10.0, 10.0, 0.0]),
            wall([-2.2, -2.2, -0.5], [-2.0, 2.2, 3.1]),
            wall([2.0, -2.2, -0.5], [2.2, 2.2, 3.1]),
            wall([-2.2, -2.2, -0.5], [2.2, -2.0, 3.1]),
            wall([-2.2, 2.0, -0.5], [2.2, 2.2, 3.1]),
            wall([-2.2, -2.2, 3.0], [2.2, 2.2, 3.2]),
        ];
        let tree = Tree::new(all.concat());
        let points = tree.points(0.1);
        let count = |fits: &dyn Fn(Vec3, Vec3) -> bool| {
            points
                .iter()
                .filter(|it| fits(it.position, it.normal))
                .count() as f32
        };
        let in_room = |at: Vec3| at.x.abs() < 2.1 && at.y.abs() < 2.1;
        for (what, found, area) in [
            (
                "the floor of the room",
                count(&|at, normal| in_room(at) && at.z == 0.0 && normal == Vec3::Z),
                16.0,
            ),
            (
                "its ceiling",
                count(&|at, normal| in_room(at) && normal == -Vec3::Z && at.z > 0.0),
                16.0,
            ),
            (
                "its walls",
                count(&|at, normal| in_room(at) && normal.z == 0.0 && at.z > 0.0),
                4.0 * 4.0 * 3.0,
            ),
            (
                "the floor around it",
                count(&|at, normal| !in_room(at) && at.z == 0.0 && normal == Vec3::Z),
                400.0 - 4.4 * 4.4,
            ),
            (
                "the roof",
                count(&|at, normal| at.z == 3.2 && normal == Vec3::Z),
                4.4 * 4.4,
            ),
        ] {
            let expected = area * 100.0;
            assert!(
                (found / expected - 1.0).abs() < 0.02,
                "{what}: {found}, not {expected}"
            );
        }
        for point in &points {
            let at = point.position;
            let on_an_edge = [2.0, 2.2]
                .iter()
                .any(|edge| [at.x, at.y].iter().any(|it| (it.abs() - edge).abs() < 1e-3));
            let in_a_wall = (2.0..2.2).contains(&at.x.abs().max(at.y.abs())) && at.z < 3.0;
            assert!(on_an_edge || !in_a_wall || at.z <= -1.0, "{point:?}");
        }
    }
}
