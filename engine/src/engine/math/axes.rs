//! The engine's axes: X forward, Y right, Z up, which is left-handed.

use glam::{Mat3, Quat, Vec3};

/// From the axes of glTF, OBJ and (through ufbx) FBX to the game's: X right,
/// Y up, -Z forward becomes X forward, Y right, Z up. Axes change in three places:
/// here, when a model loads, in [`camera::view_matrix`], and where the audio engine
/// hands places to Kira, whose axes are those of glTF.
///
/// It mirrors: the source is right-handed and the game's axes are left-handed.
///
/// [`camera::view_matrix`]: crate::engine::camera::view_matrix
pub const FROM_Y_UP: Mat3 = Mat3::from_cols(Vec3::Y, Vec3::Z, Vec3::NEG_X);

/// For a file whose Z is up and Y forward although its format is read as Y-up:
/// turns what [`FROM_Y_UP`] made of it the right way up.
pub const FROM_Z_UP_READ_AS_Y_UP: Mat3 = Mat3::from_cols(Vec3::NEG_Z, Vec3::Y, Vec3::X);

/// A place or a direction in the axes that [`FROM_Y_UP`] comes from, for a library
/// that has those.
pub fn to_y_up(v: Vec3) -> Vec3 {
    FROM_Y_UP.transpose() * v
}

/// The same for a rotation. A mirrored frame turns the other way.
pub fn rotation_to_y_up(rotation: Quat) -> Quat {
    let axis = -to_y_up(rotation.xyz());
    Quat::from_xyzw(axis.x, axis.y, axis.z, rotation.w)
}

/// Whether `basis` only swaps and mirrors axes, which is what the functions
/// that change the axes of a model are written for.
pub fn swaps_axes(basis: Mat3) -> bool {
    let sizes = basis.abs().to_cols_array();
    sizes.iter().all(|size| [0.0, 1.0].contains(size))
        && basis * basis.transpose() == Mat3::IDENTITY
}

/// The direction to the right of someone who looks along `forward`.
pub fn right_of(forward: Vec3, up: Vec3) -> Vec3 {
    up.cross(forward).normalize()
}

/// Where a character faces whose source file has +Z in front, which is how
/// glTF and Mixamo files come.
pub const MODEL_FRONT: Vec3 = Vec3::NEG_X;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_front_of_a_model_is_the_files_z() {
        assert_eq!(FROM_Y_UP * Vec3::Z, MODEL_FRONT);
    }

    #[test]
    fn a_z_up_file_ends_up_with_its_y_to_the_front() {
        let basis = FROM_Z_UP_READ_AS_Y_UP * FROM_Y_UP;
        assert_eq!(basis * Vec3::Z, Vec3::Z);
        assert_eq!(basis * Vec3::Y, Vec3::X);
        assert_eq!(basis * Vec3::X, right_of(Vec3::X, Vec3::Z));
    }

    #[test]
    fn a_rotation_goes_to_y_up_with_what_it_turns() {
        assert_eq!(to_y_up(Vec3::X), Vec3::NEG_Z);
        assert_eq!(to_y_up(Vec3::Y), Vec3::X);
        assert_eq!(to_y_up(Vec3::Z), Vec3::Y);
        let turn = Quat::from_euler(glam::EulerRot::ZYX, 2.1, -0.7, 0.4);
        for v in [Vec3::X, Vec3::Y, Vec3::Z] {
            let (there, here) = (rotation_to_y_up(turn) * to_y_up(v), to_y_up(turn * v));
            assert!((there - here).length() < 1e-6, "{there} {here}");
        }
    }

    #[test]
    fn a_turn_or_a_scale_does_not_pass_for_a_swap_of_axes() {
        assert!(swaps_axes(FROM_Y_UP) && swaps_axes(FROM_Z_UP_READ_AS_Y_UP));
        assert!(!swaps_axes(Mat3::from_rotation_z(0.3)));
        assert!(!swaps_axes(Mat3::from_diagonal(Vec3::splat(2.0))));
        assert!(!swaps_axes(Mat3::ZERO));
    }
}
