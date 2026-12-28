//! The drawn sky, held against the one the CPU works out.

use super::{some_entities, Stage, Thing, FRAME_SLOTS, SIZE};
use crate::engine::camera::Camera3D;
use crate::engine::ecs::components::Sky;
use crate::engine::rendering::rendering_3d::{Atmosphere, DrawnSky};
use glam::{Mat4, Vec3, Vec4};
use std::sync::Arc;

fn drawn(sky: Sky, sun: Vec3) -> DrawnSky {
    let air = Arc::new(Atmosphere::new(&sky));
    let light = air.light(&sky, sun);
    DrawnSky { air, light }
}

fn looking(towards: Vec3) -> Camera3D {
    let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
    // High up and far away: neither may change the sky.
    camera.position = Vec3::new(3000.0, -2000.0, 150.0);
    // Never straight up, where the camera has no right side.
    camera.target = camera.position + towards + Vec3::X * 0.002;
    camera
}

/// Where each pixel looks.
fn directions(camera: &Camera3D) -> impl Iterator<Item = Vec3> {
    let mut rotation = camera.view_matrix();
    rotation.w_axis = Vec4::W;
    let relative_from_clip = (camera.projection_matrix() * rotation).inverse();
    let ndc = |at: u32, size: u32| (at as f32 + 0.5) / size as f32 * 2.0 - 1.0;
    (0..SIZE[0] * SIZE[1]).map(move |i| {
        let [x, y] = [ndc(i % SIZE[0], SIZE[0]), ndc(i / SIZE[0], SIZE[1])];
        let near = relative_from_clip.project_point3(Vec3::new(x, y, 0.5));
        near.normalize()
    })
}

#[test]
fn the_drawn_sky_is_the_one_the_cpu_works_out() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let sun = Vec3::new(3.0, 2.5, 2.0);
    let (mut most, mut discs) = (0.0f32, 0);
    // The last number is how far off it may be.
    for (hour, tilt, air, haze, limit) in [
        (12.0, 30.0, 1.0, 1.0, 0.03),
        (12.0, 0.0, 1.0, 1.0, 0.03),
        (17.7, 30.0, 1.0, 1.0, 0.03),
        (18.3, 30.0, 1.0, 1.0, 0.03),
        (15.0, 50.0, 2.0, 4.0, 0.03),
        (18.08, 30.0, 1.0, 1.0, 0.03),
        // In thin air the edge of the ground's shadow is half a degree of the sky.
        (18.04, 30.0, 0.1, 0.1, 0.12),
        (0.0, 30.0, 1.0, 1.0, 0.03),
    ] {
        let sky = Sky {
            hour,
            tilt,
            air,
            haze,
            ..Sky::default()
        };
        let sky = drawn(sky, sun);
        let (light, air) = (sky.light, sky.air.clone());
        stage.sky = Some(sky);
        let to_sun = light.path.to_sun;
        for towards in [
            to_sun,
            Vec3::new(-to_sun.x, -to_sun.y, 0.3),
            Vec3::new(-to_sun.x, -to_sun.y, 0.0),
            Vec3::new(0.6, 0.3, 0.1),
            Vec3::new(0.02, 0.01, 1.0),
            Vec3::new(0.5, -0.8, -0.4),
        ] {
            let camera = looking(towards);
            stage.draw(&camera.view(), &[]);
            for (color, towards) in stage.hdr().into_iter().zip(directions(&camera)) {
                let away = towards.distance(to_sun);
                let expected = air.color(&light, towards);
                match away {
                    // The edge of the disc.
                    0.0042..0.0052 => continue,
                    0.0..0.0042 if towards.z > 0.0 => {
                        discs += 1;
                        let disc = expected + light.disc;
                        let off = (color - disc).abs() / disc;
                        assert!(off.max_element() < 0.02, "{hour} {towards}: {color}");
                    }
                    _ => {
                        let off = (color - expected).abs() / (expected + 1e-4);
                        most = most.max(off.max_element() / limit);
                        assert!(
                            off.max_element() < limit,
                            "{hour} {towards}: {color}, not {expected}"
                        );
                    }
                }
            }
        }
    }
    eprintln!("[{most} of the limit at most, {discs} pixels of the sun");
    assert!(discs > 5, "{discs}");
}

/// It is behind everything, and a scene without one has none.
#[test]
fn the_sky_is_only_where_nothing_is_drawn() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    stage.light.directional_light_intensity = 0.0;
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let [entity] = some_entities();
    let camera = looking(Vec3::X);
    let wall = Thing {
        entity,
        mesh: &cube,
        model: Mat4::from_translation(camera.position + Vec3::new(10.0, 0.0, -5.0))
            * Mat4::from_scale(Vec3::new(1.0, 100.0, 10.0)),
        palette: &[],
    };
    stage.draw(&camera.view(), &[wall]);
    assert!(stage.hdr().iter().all(|color| *color == Vec3::ZERO));
    stage.sky = Some(drawn(Sky::default(), Vec3::ONE));
    stage.draw(&camera.view(), &[wall]);
    let hdr = stage.hdr();
    let (above, below) = hdr.split_at(hdr.len() / 2);
    assert!(above.iter().all(|color| color.min_element() > 0.0));
    assert!(below.iter().all(|color| *color == Vec3::ZERO));
}

/// Each slot of the frames in flight has a sky of its own.
#[test]
fn a_sky_changes_and_goes_in_every_slot() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let camera = looking(Vec3::new(1.0, 0.0, 0.2));
    let hazy = Sky {
        haze: 4.0,
        ..Sky::default()
    };
    let pictures = [Some(Sky::default()), Some(hazy), None].map(|sky| {
        stage.sky = sky.map(|sky| drawn(sky, Vec3::ONE));
        let pictures = [(); FRAME_SLOTS + 1].map(|()| {
            stage.draw(&camera.view(), &[]);
            stage.hdr()
        });
        assert!(pictures.iter().all(|picture| *picture == pictures[0]));
        pictures.into_iter().next().expect("a picture")
    });
    assert!(pictures[0] != pictures[1]);
    assert!(pictures[2].iter().all(|color| *color == Vec3::ZERO));
}

/// Bloom adds up its sizes, and the picture of the sun is still one.
#[test]
fn a_sun_that_is_too_bright_is_white() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    stage.settings.bloom_enabled = true;
    stage.settings.bloom_intensity = 1.0;
    let sky = drawn(Sky::default(), Vec3::splat(1e6));
    let mut camera = looking(sky.light.path.to_sun);
    camera.fov = 0.02;
    stage.sky = Some(sky);
    stage.draw(&camera.view(), &[]);
    assert!(stage.hdr().iter().all(|color| color.is_finite()));
    let [b, g, r, _] = stage.picture()[(SIZE[0] * (SIZE[1] + 1) / 2) as usize];
    assert_eq!([r, g, b], [255; 3]);
}
