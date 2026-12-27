//! The engine's axes: X forward, Y right, Z up, which is left-handed.

use glam::{Mat3, Vec3};

/// From the axes of glTF, OBJ and (through ufbx) FBX to the game's: X right,
/// Y up, -Z forward becomes X forward, Y right, Z up. The one place where the
/// engine changes axes is a model on its way in.
///
/// It mirrors: the source is right-handed and the game's axes are left-handed.
pub const FROM_Y_UP: Mat3 = Mat3::from_cols(Vec3::Y, Vec3::Z, Vec3::NEG_X);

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
}
