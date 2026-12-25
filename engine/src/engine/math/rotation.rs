//! Rotations, computed in one fixed way.
//!
//! glam has all of these, but with other formulas: the last bits differ, and
//! for a quaternion that is not of unit length so does the result. The golden
//! images, the cooked collision and the angles in the Inspector are exact, and
//! scenes, prefabs and graph scripts may hold such quaternions, so the engine
//! rotates with these functions.

use glam::{Mat3, Quat, Vec3};

/// A quaternion of length `s` gives the rotation scaled by `s²`.
pub fn quat_to_mat3(q: Quat) -> Mat3 {
    let (i, j, k, w) = (q.x, q.y, q.z, q.w);
    let (ww, ii, jj, kk) = (w * w, i * i, j * j, k * k);
    let ij = i * j * 2.0;
    let wk = w * k * 2.0;
    let wj = w * j * 2.0;
    let ik = i * k * 2.0;
    let jk = j * k * 2.0;
    let wi = w * i * 2.0;
    Mat3::from_cols(
        Vec3::new(ww + ii - jj - kk, wk + ij, ik - wj),
        Vec3::new(ij - wk, ww - ii + jj - kk, wi + jk),
        Vec3::new(wj + ik, jk - wi, ww - ii - jj + kk),
    )
}

/// `v` turned by `q`.
pub fn rotate(q: Quat, v: Vec3) -> Vec3 {
    let axis = Vec3::new(q.x, q.y, q.z);
    let t = axis.cross(v) * 2.0;
    t * q.w + axis.cross(t) + v
}

/// `a * b`: first `b`, then `a`.
pub fn quat_mul(a: Quat, b: Quat) -> Quat {
    Quat::from_xyzw(
        a.w * b.x + a.x * b.w + a.y * b.z - a.z * b.y,
        a.w * b.y - a.x * b.z + a.y * b.w + a.z * b.x,
        a.w * b.z + a.x * b.y - a.y * b.x + a.z * b.w,
        a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z,
    )
}

/// The angles about Z, Y and X, in that order, in radians. At a pitch of
/// ±90° the angle about Z is 0 and the one about X holds both.
pub fn euler_angles_zyx(q: Quat) -> [f32; 3] {
    let m = quat_to_mat3(q);
    let (x, y, z) = (m.x_axis, m.y_axis, m.z_axis);
    if x.z.abs() < 1.0 {
        let pitch = -x.z.asin();
        let c = pitch.cos();
        [(x.y / c).atan2(x.x / c), pitch, (y.z / c).atan2(z.z / c)]
    } else if x.z <= -1.0 {
        [0.0, std::f32::consts::FRAC_PI_2, y.x.atan2(z.x)]
    } else {
        [0.0, -std::f32::consts::FRAC_PI_2, (-y.x).atan2(-z.x)]
    }
}

/// The new functions against the library they replace, bit for bit.
#[cfg(test)]
mod against_nalgebra {
    use super::*;
    use crate::engine::adapters::render_adapter::world_matrix_to_render;
    use crate::engine::ecs::components::Transform;
    use glam::Mat4;
    use nalgebra_glm as glm;

    const INPUTS: usize = 200_000;

    /// SplitMix64, as a number in -1..1.
    struct Random(u64);

    impl Random {
        fn unit(&mut self) -> f32 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 23) as f32 - 1.0
        }
        fn vec3(&mut self, size: f32) -> Vec3 {
            Vec3::new(self.unit(), self.unit(), self.unit()) * size
        }
        /// Unit length, nearly unit length, or a pitch near ±90°.
        fn quat(&mut self, i: usize) -> Quat {
            if i.is_multiple_of(5) {
                let pitch = std::f32::consts::FRAC_PI_2 + self.unit() * 1e-3;
                let pitch = if i.is_multiple_of(2) { pitch } else { -pitch };
                return Quat::from_rotation_z(self.unit() * 3.0)
                    * Quat::from_rotation_y(pitch)
                    * Quat::from_rotation_x(self.unit() * 3.0);
            }
            let (a, b, c, d) = (self.unit(), self.unit(), self.unit(), self.unit());
            let q = Quat::from_xyzw(a, b, c, d + 1e-3).normalize();
            if i.is_multiple_of(3) {
                q * (1.0 + self.unit() * 1e-2)
            } else {
                q
            }
        }
    }

    fn old_quat(q: Quat) -> glm::Quat {
        glm::quat(q.x, q.y, q.z, q.w)
    }
    fn old_vec3(v: Vec3) -> glm::Vec3 {
        glm::vec3(v.x, v.y, v.z)
    }
    #[track_caller]
    fn same(new: &[f32], old: &[f32]) {
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(new), bits(old), "{new:?} is not {old:?}");
    }

    #[test]
    fn rotations_are_the_same() {
        let mut random = Random(1);
        for i in 0..INPUTS {
            let (a, b, v) = (random.quat(i), random.quat(i + 1), random.vec3(10.0));
            let (old_a, old_b) = (old_quat(a), old_quat(b));
            same(
                &quat_to_mat3(a).to_cols_array(),
                glm::quat_to_mat3(&old_a).as_slice(),
            );
            same(
                &rotate(a, v).to_array(),
                glm::quat_rotate_vec3(&old_a, &old_vec3(v)).as_slice(),
            );
            same(
                &quat_mul(a, b).to_array(),
                (old_a * old_b).coords.as_slice(),
            );
            same(
                &euler_angles_zyx(a),
                glm::quat_euler_angles(&old_a).as_slice(),
            );
            same(
                &a.normalize().to_array(),
                glm::quat_normalize(&old_a).coords.as_slice(),
            );
            let angle = random.unit() * 7.0;
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                same(
                    &Quat::from_axis_angle(axis, angle).to_array(),
                    glm::quat_angle_axis(angle, &old_vec3(axis))
                        .coords
                        .as_slice(),
                );
            }
        }
    }

    #[test]
    fn vectors_and_matrices_are_the_same() {
        // `render_adapter`'s basis, by rows.
        let old_basis = glm::mat4(
            0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        );
        let mut random = Random(2);
        let mut parent = (Mat4::IDENTITY, glm::identity::<f32, 4>());
        for i in 0..INPUTS {
            let (position, rotation) = (random.vec3(100.0), random.quat(i));
            let scale = random.vec3(3.0);
            let new = Transform {
                position,
                rotation,
                scale,
            }
            .local_matrix_zup();
            let old = glm::translation(&old_vec3(position))
                * glm::quat_to_mat4(&old_quat(rotation))
                * glm::scaling(&old_vec3(scale));
            same(&new.to_cols_array(), old.as_slice());
            same(
                &world_matrix_to_render(&new).to_cols_array(),
                (old_basis * old * glm::transpose(&old_basis)).as_slice(),
            );
            let world = (parent.0 * new, parent.1 * old);
            same(&world.0.to_cols_array(), world.1.as_slice());
            parent = (new, old);

            let (a, b) = (random.vec3(10.0), random.vec3(10.0));
            let (old_a, old_b) = (old_vec3(a), old_vec3(b));
            same(
                &(new * a.extend(1.0)).to_array(),
                (old * glm::vec4(a.x, a.y, a.z, 1.0)).as_slice(),
            );
            same(
                &(quat_to_mat3(rotation) * a).to_array(),
                (glm::quat_to_mat3(&old_quat(rotation)) * old_a).as_slice(),
            );
            same(&[a.length()], &[glm::length(&old_a)]);
            same(&[a.dot(b)], &[glm::dot(&old_a, &old_b)]);
            same(
                &(a / a.length()).to_array(),
                glm::normalize(&old_a).as_slice(),
            );
            same(
                &[a.truncate().length()],
                &[glm::length(&glm::vec2(a.x, a.y))],
            );
        }
    }
}
