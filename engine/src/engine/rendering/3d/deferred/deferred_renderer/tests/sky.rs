//! The drawn sky, held against the one the CPU works out.

use super::{some_entities, Stage, Thing, FRAME_SLOTS, SIZE};
use crate::engine::camera::Camera3D;
use crate::engine::ecs::components::Sky;
use crate::engine::rendering::rendering_3d::deferred::sky_pass::Fog;
use crate::engine::rendering::rendering_3d::{Atmosphere, DrawnSky, GpuMesh};
use glam::{Mat4, Vec3, Vec4};
use std::sync::Arc;

fn drawn(sky: Sky, sun: Vec3) -> DrawnSky {
    DrawnSky::new(Arc::new(Atmosphere::new(&sky)), &sky, sun)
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
fn directions(camera: &Camera3D, size: [u32; 2]) -> impl Iterator<Item = Vec3> {
    let mut rotation = camera.view_matrix();
    rotation.w_axis = Vec4::W;
    let relative_from_clip = (camera.projection_matrix() * rotation).inverse();
    let ndc = |at: u32, size: u32| (at as f32 + 0.5) / size as f32 * 2.0 - 1.0;
    (0..size[0] * size[1]).map(move |i| {
        let [x, y] = [ndc(i % size[0], size[0]), ndc(i / size[0], size[1])];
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
            for (color, towards) in stage.hdr().into_iter().zip(directions(&camera, SIZE)) {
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

/// A black wall across the view, `away` metres along an axis.
fn wall<'a>(mesh: &'a GpuMesh, camera: &Camera3D, axis: Vec3, away: f32) -> Thing<'a> {
    let [entity] = some_entities();
    let size = Vec3::splat(2000.0) * (Vec3::ONE - axis.abs()) + axis.abs();
    Thing {
        entity,
        mesh,
        model: Mat4::from_translation(camera.position + axis * (away + 0.5))
            * Mat4::from_scale(size),
        palette: &[],
    }
}

/// The formula of the shader against a sum of small steps, over and under the base.
#[test]
fn the_fog_is_what_many_small_steps_add_up_to() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    // With a row in the middle, which looks level.
    let size = [SIZE[0] + 1, SIZE[1] + 1];
    stage.renderer.resize(size[0], size[1]).expect("resized");
    stage.target = Stage::target(&stage.gpu, size);
    stage.light.directional_light_intensity = 0.0;
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let air = Arc::new(Atmosphere::new(&Sky::default()));
    let [mut least, mut most, mut level] = [1.0f32, 0.0, 0.0];
    for (axis, away) in [(Vec3::X, 300.0), (Vec3::Z, 100.0), (Vec3::NEG_Z, 100.0)] {
        let camera = looking(axis);
        let start = f64::from(camera.position.z);
        // The camera is over the base, under it, and a little of each.
        for over in [-90.0, -1.0, 20.0, 250.0] {
            for height in [1.0, 40.0, 1e5] {
                let sky = Sky {
                    hour: 7.0,
                    fog: 5.0,
                    fog_base: camera.position.z + over,
                    fog_height: height,
                    ..Sky::default()
                };
                let (thickness, base) =
                    (f64::from(Fog::new(&sky).thickness), f64::from(sky.fog_base));
                stage.sky = Some(DrawnSky::new(air.clone(), &sky, Vec3::ONE));
                stage.draw(&camera.view(), &[]);
                let clear = stage.hdr();
                stage.draw(&camera.view(), &[wall(&cube, &camera, axis, away)]);
                let pixels = stage
                    .hdr()
                    .into_iter()
                    .zip(clear)
                    .zip(directions(&camera, size));
                // One of them is the middle of the picture.
                for ((color, clear), towards) in pixels.step_by(830) {
                    level += f32::from(towards.z == 0.0);
                    let ray = towards.as_dvec3() * f64::from(away / towards.dot(axis));
                    let steps = 10_000;
                    let sum: f64 = (0..steps)
                        .map(|i| {
                            let up = start + ray.z * (f64::from(i) + 0.5) / f64::from(steps);
                            (-(up - base).max(0.0) / f64::from(height)).exp()
                        })
                        .sum();
                    let light = thickness * ray.length() * sum / f64::from(steps);
                    let expected = (1.0 - (-light).exp()) as f32;
                    let hides = color.z / clear.z;
                    [least, most] = [least.min(expected), most.max(expected)];
                    assert!(
                        (hides - expected).abs() < 0.01,
                        "{towards}, base {base}, height {height}: {hides}, not {expected}"
                    );
                }
            }
        }
    }
    assert!(least < 0.01 && most > 0.7, "{least} to {most}");
    assert_eq!(level, 12.0);
}

/// What is hidden has the colour that is there without it, so nothing has an outline.
#[test]
fn full_fog_hides_a_wall_and_the_sun() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let foggy = Sky {
        hour: 17.0,
        fog: 1000.0,
        fog_base: 1000.0,
        ..Sky::default()
    };
    let sky = drawn(foggy, Vec3::ONE);
    let (air, light) = (sky.air.clone(), sky.light);
    stage.sky = Some(sky);
    let thin = Some(drawn(Sky { fog: 1.0, ..foggy }, Vec3::ONE));
    for axis in [Vec3::X, Vec3::NEG_Z] {
        let camera = looking(axis);
        stage.draw(&camera.view(), &[]);
        let clear = stage.picture();
        let wall = wall(&cube, &camera, axis, 50.0);
        stage.draw(&camera.view(), &[wall]);
        for (color, clear) in stage.picture().iter().zip(&clear) {
            let far = color.iter().zip(clear).any(|(a, b)| a.abs_diff(*b) > 2);
            assert!(!far, "{color:?}, not {clear:?}");
        }
        // And there is a wall.
        let foggy = std::mem::replace(&mut stage.sky, thin.clone());
        stage.draw(&camera.view(), &[wall]);
        assert!(stage.picture() != clear);
        stage.sky = foggy;
    }
    let camera = looking(light.path.to_sun);
    stage.draw(&camera.view(), &[]);
    for (color, towards) in stage.hdr().into_iter().zip(directions(&camera, SIZE)) {
        let expected = air.color(&light, towards);
        assert!(color.abs_diff_eq(expected, expected.max_element() * 0.03));
    }
}
