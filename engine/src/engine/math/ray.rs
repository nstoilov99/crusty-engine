use glam::{DVec3, Mat4, Vec3};

use super::Aabb;

/// A line from the camera through a point of the picture. What it meets is asked in the
/// space of each object: 16 km from the origin an `f32` steps by a millimetre, which is
/// more than a thin thing is wide.
#[derive(Debug, Clone, Copy)]
pub struct WorldRay {
    /// The camera's own place. What it sees begins at `start`.
    pub origin: DVec3,
    /// Of any length: distances along the ray are counted in it.
    pub direction: Vec3,
    /// From where on the camera sees, along the ray.
    pub start: f32,
    /// How far it sees.
    pub reach: f32,
}

impl WorldRay {
    /// The same ray in the space that `to_world` leads out of. Distances along
    /// it stay the same. `None` for an entity that is flat to nothing.
    pub fn into_space_of(self, to_world: Mat4) -> Option<Ray> {
        let into = to_world.inverse();
        // The difference first: far from the origin the inverse's own translation is a
        // large number, which would round away what is close to the camera.
        let from = self.origin - to_world.w_axis.truncate().as_dvec3();
        into.is_finite().then(|| Ray {
            origin: into.transform_vector3(from.as_vec3()),
            direction: into.transform_vector3(self.direction),
            start: self.start,
            reach: self.reach,
        })
    }

    /// The same ray, with the camera as the origin.
    pub fn around_the_camera(self) -> Ray {
        Ray {
            origin: Vec3::ZERO,
            direction: self.direction,
            start: self.start,
            reach: self.reach,
        }
    }

    /// `to_world` with the camera as the origin.
    pub fn seen_from_camera(self, mut to_world: Mat4) -> Mat4 {
        let from = to_world.w_axis.truncate().as_dvec3() - self.origin;
        to_world.w_axis = from.as_vec3().extend(1.0);
        to_world
    }
}

/// A [`WorldRay`] in the space of an object.
#[derive(Debug, Clone, Copy)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
    pub start: f32,
    pub reach: f32,
}

impl Ray {
    /// Where the ray enters a box, `start` from inside it.
    pub fn enters(&self, Aabb { min, max }: &Aabb) -> Option<f32> {
        let (mut enter, mut leave) = (self.start, self.reach);
        for axis in 0..3 {
            let (from, along) = (self.origin[axis], self.direction[axis]);
            if along == 0.0 {
                if from < min[axis] || from > max[axis] {
                    return None;
                }
                continue;
            }
            let (a, b) = ((min[axis] - from) / along, (max[axis] - from) / along);
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
        }
        (enter <= leave).then_some(enter)
    }

    /// Möller and Trumbore's test, from both sides.
    pub fn meets_triangle(&self, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
        let (ab, ac) = (b - a, c - a);
        let p = self.direction.cross(ac);
        let det = ab.dot(p);
        if det == 0.0 {
            return None;
        }
        let from_a = self.origin - a;
        let u = from_a.dot(p) / det;
        let q = from_a.cross(ab);
        let v = self.direction.dot(q) / det;
        let t = ac.dot(q) / det;
        (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t >= self.start && t <= self.reach).then_some(t)
    }
}
