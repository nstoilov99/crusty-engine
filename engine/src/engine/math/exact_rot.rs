//! Rotations of `Transform`s, computed in one fixed way.
//!
//! glam has all of these, but with other formulas: the last bits differ, and
//! for a quaternion that is not of unit length so does the result. The golden
//! images, the cooked collision and the angles in the Inspector were made with
//! these, and scenes, prefabs and graph scripts may hold such quaternions.
//!
//! Not for the pose math in `animation`: that has always used glam's.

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

/// `v` turned by `q`, which should be of unit length: this one does not scale
/// as [`quat_to_mat3`] does.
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

/// The turn of `q` at unit length. One that is no turn, as (0, 0, 0, 0), gives none.
pub fn unit(q: Quat) -> Quat {
    let length = (q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w).sqrt();
    if length > 1e-6 && length.is_finite() {
        Quat::from_xyzw(q.x / length, q.y / length, q.z / length, q.w / length)
    } else {
        Quat::IDENTITY
    }
}

/// The angles whose turns about X, then Y, then Z give `q`, in radians: `x` is
/// the angle about X. At a pitch of ±90° `z` is 0 and `x` holds both.
pub fn euler_angles_zyx(q: Quat) -> Vec3 {
    let m = quat_to_mat3(q);
    let (x, y, z) = (m.x_axis, m.y_axis, m.z_axis);
    if x.z.abs() < 1.0 {
        let pitch = -x.z.asin();
        let c = pitch.cos();
        Vec3::new((y.z / c).atan2(z.z / c), pitch, (x.y / c).atan2(x.x / c))
    } else if x.z <= -1.0 {
        Vec3::new(y.x.atan2(z.x), std::f32::consts::FRAC_PI_2, 0.0)
    } else {
        Vec3::new((-y.x).atan2(-z.x), -std::f32::consts::FRAC_PI_2, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::components::Transform;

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
        /// Length 1 to within 1%.
        fn quat(&mut self) -> Quat {
            let (x, y, z, w) = (self.unit(), self.unit(), self.unit(), self.unit());
            Quat::from_xyzw(x, y, z, w).normalize() * (1.0 + self.unit() * 1e-2)
        }
    }

    /// FNV-1a over the bits of every result.
    fn checksum(mut result: impl FnMut(&mut Random) -> Vec<f32>) -> u64 {
        let mut random = Random(1);
        (0..100_000)
            .flat_map(|_| result(&mut random))
            .flat_map(|value| value.to_bits().to_le_bytes())
            .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
            })
    }

    /// The numbers are what nalgebra-glm 0.18 gave, which the goldens and the
    /// cooked collision were made with. If one changes, so do they. On x86-64
    /// only: glam's matrix product and `normalize` round differently on ARM.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn results_are_the_same_to_the_last_bit() {
        let matrix = checksum(|r| quat_to_mat3(r.quat()).to_cols_array().to_vec());
        let rotated = checksum(|r| rotate(r.quat(), r.vec3(10.0)).to_array().to_vec());
        let product = checksum(|r| quat_mul(r.quat(), r.quat()).to_array().to_vec());
        let transform = checksum(|r| {
            let transform = Transform {
                position: r.vec3(100.0),
                rotation: r.quat(),
                scale: r.vec3(3.0),
            };
            transform.local_matrix().to_cols_array().to_vec()
        });
        assert_eq!(matrix, 0xf35c_9faa_8b5d_475b, "quat_to_mat3");
        assert_eq!(rotated, 0x7fe9_2385_1656_9fda, "rotate");
        assert_eq!(product, 0xc704_1f75_9934_5302, "quat_mul");
        assert_eq!(transform, 0x8aee_3a08_ab50_f293, "Transform::local_matrix");
    }

    #[test]
    fn a_longer_quaternion_scales() {
        let q = Quat::from_axis_angle(Vec3::Z, 0.7) * 1.1;
        let scaled = quat_to_mat3(q) * Vec3::X;
        assert!((scaled.length() - 1.21).abs() < 1e-6, "{scaled}");
        assert_eq!(
            quat_to_mat3(Quat::from_xyzw(0.0, 0.0, 0.0, 0.0)),
            Mat3::ZERO
        );
    }

    /// Not checksums: `asin` and `atan2` are the system's.
    #[test]
    fn euler_angles_away_from_and_at_the_pole() {
        let turn = |z: f32, y: f32, x: f32| {
            quat_mul(
                quat_mul(
                    Quat::from_axis_angle(Vec3::Z, z.to_radians()),
                    Quat::from_axis_angle(Vec3::Y, y.to_radians()),
                ),
                Quat::from_axis_angle(Vec3::X, x.to_radians()),
            )
        };
        for (q, expected) in [
            (turn(20.0, 30.0, 40.0), [40.0, 30.0, 20.0]),
            (turn(-120.0, -60.0, 170.0), [170.0, -60.0, -120.0]),
            // Exactly ±90° of pitch: these two have no rounding.
            (Quat::from_xyzw(0.5, 0.5, -0.5, 0.5), [90.0, 90.0, 0.0]),
            (Quat::from_xyzw(0.5, -0.5, 0.5, 0.5), [90.0, -90.0, 0.0]),
        ] {
            let angles = euler_angles_zyx(q).to_array().map(f32::to_degrees);
            for (angle, expected) in angles.iter().zip(expected) {
                assert!(
                    (angle - expected).abs() < 0.01,
                    "{angles:?}, not {expected}"
                );
            }
        }
    }
}
