use super::CameraView;
use glam::Vec3;

/// Why a world position has no pixel on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OffScreen {
    BehindCamera,
    OutsideView,
}

impl std::fmt::Display for OffScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            OffScreen::BehindCamera => "the position is behind the camera",
            OffScreen::OutsideView => "the position is outside the view",
        })
    }
}

impl std::error::Error for OffScreen {}

/// A world position as pixels inside `rect` (`[x, y, width, height]`),
/// through a camera (Y down in clip space, as
/// [`scene_projection`](super::scene_projection) has it).
pub fn world_to_screen(
    camera: &CameraView,
    world: Vec3,
    rect: [f32; 4],
) -> Result<[f32; 2], OffScreen> {
    let clip = camera.clip_from_relative() * (world - camera.position).extend(1.0);
    if clip.w <= 0.0 {
        return Err(OffScreen::BehindCamera);
    }
    let ndc = clip.truncate() / clip.w;
    if ndc.x.abs() > 1.0 || ndc.y.abs() > 1.0 {
        return Err(OffScreen::OutsideView);
    }
    Ok([
        rect[0] + (ndc.x * 0.5 + 0.5) * rect[2],
        rect[1] + (ndc.y * 0.5 + 0.5) * rect[3],
    ])
}

#[cfg(test)]
mod tests {
    use super::super::Camera3D;
    use super::*;

    #[test]
    fn a_world_point_lands_inside_the_screen_rectangle() {
        let mut camera = Camera3D::new(800.0, 400.0);
        camera.look_at(Vec3::NEG_X * 5.0, Vec3::ZERO);
        let camera = &camera.view();
        let rect = [300.0, 100.0, 800.0, 400.0];

        assert_eq!(
            world_to_screen(camera, Vec3::ZERO, rect),
            Ok([700.0, 300.0])
        );
        // +Y is to the right and +Z towards the top of the screen.
        let [x, y] = world_to_screen(camera, Vec3::new(0.0, 1.0, 1.0), rect).expect("in view");
        assert!(x > 700.0 && y < 300.0, "{x}, {y}");
        assert!(x < 1100.0 && y > 100.0, "{x}, {y}");
        // Further along +X is deeper into the view, at the same pixel.
        assert_eq!(
            world_to_screen(camera, Vec3::new(20.0, 0.0, 0.0), rect),
            Ok([700.0, 300.0])
        );
        assert_eq!(
            world_to_screen(camera, Vec3::new(-9.0, 0.0, 0.0), rect),
            Err(OffScreen::BehindCamera)
        );
        assert_eq!(
            world_to_screen(camera, Vec3::new(0.0, 50.0, 0.0), rect),
            Err(OffScreen::OutsideView)
        );
    }
}
