//! 16 km from the origin, where an `f32` steps by a millimetre, the picture is the same.

use super::{Stage, SIZE};
use crate::engine::camera::Camera3D;
use glam::Vec3;

/// Many times the grid's 10 m, which is where its bold lines are.
const FAR: Vec3 = Vec3::new(15_000.0, 15_000.0, 0.0);

#[test]
fn the_grid_has_its_lines_in_the_same_places() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    stage.grid = true;
    // Past the lines through the origin, which are there only.
    let near = Vec3::new(1000.25, 1000.75, 0.5);
    let mut picture = |from: Vec3| {
        let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
        camera.position = from;
        camera.direction = Vec3::new(1.0, 0.2, -0.3).normalize();
        stage.draw(&camera.view(), &[]);
        stage.picture()
    };
    let (at_home, far) = (picture(near), picture(near + FAR));
    let lines = at_home.iter().filter(|p| p[0] > 8).count();
    assert!((500..50_000).contains(&lines), "{lines} pixels have a line");
    let off = |(a, b): (&[u8; 4], &[u8; 4])| (0..3).map(|i| a[i].abs_diff(b[i])).max();
    let most = at_home.iter().zip(&far).filter_map(off).max();
    assert!(most <= Some(2), "off by {most:?}");
}
