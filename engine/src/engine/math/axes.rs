//! The engine's axes: X forward, Y right, Z up, which is left-handed.

use glam::{Mat3, Vec3};

/// From the axes of glTF, OBJ and (through ufbx) FBX to the game's: X right,
/// Y up, -Z forward becomes X forward, Y right, Z up. Axes change in two places:
/// here, when a model loads, and in [`camera::view_matrix`].
///
/// It mirrors: the source is right-handed and the game's axes are left-handed.
///
/// [`camera::view_matrix`]: crate::engine::camera::view_matrix
pub const FROM_Y_UP: Mat3 = Mat3::from_cols(Vec3::Y, Vec3::Z, Vec3::NEG_X);

/// For a file whose Z is up and Y forward although its format is read as Y-up:
/// turns what [`FROM_Y_UP`] made of it the right way up.
pub const FROM_Z_UP_READ_AS_Y_UP: Mat3 = Mat3::from_cols(Vec3::NEG_Z, Vec3::Y, Vec3::X);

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
    fn a_turn_or_a_scale_does_not_pass_for_a_swap_of_axes() {
        assert!(swaps_axes(FROM_Y_UP) && swaps_axes(FROM_Z_UP_READ_AS_Y_UP));
        assert!(!swaps_axes(Mat3::from_rotation_z(0.3)));
        assert!(!swaps_axes(Mat3::from_diagonal(Vec3::splat(2.0))));
        assert!(!swaps_axes(Mat3::ZERO));
    }
}
