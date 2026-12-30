//! Point and spot lights on a floor, held against the formula.

use super::{front, some_entities, DebugView, Stage, Thing, PLACE, SIZE};
use crate::engine::camera::{Camera3D, CameraView};
use crate::engine::ecs::components::{LightFalloff, PointLight, SpotLight};
use crate::engine::rendering::rendering_3d::material::Material;
use crate::engine::rendering::rendering_3d::{LocalLight, MAX_LOCAL_LIGHTS};
use glam::{Mat4, Vec2, Vec3, Vec4};
use std::f32::consts::PI;

pub(super) const ROUGHNESS: f32 = 0.6;
const COLOR: Vec3 = Vec3::new(1.0, 0.5, 0.25);
const INTENSITY: f32 = 8.0;
const RADIUS: f32 = 4.0;

/// The point of the floor that a pixel shows, relative to the camera.
pub(super) fn on_floor(camera: &Camera3D, floor: f32, pixel: usize) -> Vec3 {
    let [x, y] = [pixel as u32 % SIZE[0], pixel as u32 / SIZE[0]];
    let ndc = |at: u32, size: u32| (at as f32 + 0.5) / size as f32 * 2.0 - 1.0;
    let mut rotation = camera.view_matrix();
    rotation.w_axis = Vec4::W;
    let relative_from_clip = (camera.projection_matrix() * rotation).inverse();
    let ray = relative_from_clip.project_point3(Vec3::new(ndc(x, SIZE[0]), ndc(y, SIZE[1]), 0.5));
    ray * ((floor - camera.position.z) / ray.z)
}

/// What a white surface that faces along `normal` sends back of a light: the surface
/// model of the sun (Cook and Torrance).
pub(super) fn reflected(normal: Vec3, eye: Vec3, to_light: Vec3) -> f32 {
    let half = (eye + to_light).normalize();
    let (cos_eye, cos_light) = (normal.dot(eye).max(0.0), normal.dot(to_light).max(0.0));
    let cos_half = normal.dot(half).max(0.0);
    let a2 = ROUGHNESS.powi(4);
    let spread = a2 / (PI * (cos_half * cos_half * (a2 - 1.0) + 1.0).powi(2));
    let k = (ROUGHNESS + 1.0).powi(2) / 8.0;
    let open = |cos: f32| cos / (cos * (1.0 - k) + k);
    let mirrored = 0.04 + 0.96 * (1.0 - half.dot(eye)).powi(5);
    let specular =
        spread * open(cos_eye) * open(cos_light) * mirrored / (4.0 * cos_eye * cos_light + 0.0001);
    ((1.0 - mirrored) / PI + specular) * cos_light
}

fn distance_share(falloff: LightFalloff, distance: f32) -> f32 {
    let x = distance / RADIUS;
    if x >= 1.0 {
        return 0.0;
    }
    match falloff {
        LightFalloff::Linear => 1.0 - x,
        LightFalloff::Quadratic => (1.0 - x).powi(2),
        LightFalloff::InverseSquare => (1.0 - x.powi(4)).powi(2) / (1.0 + distance.powi(2)),
    }
}

#[test]
fn a_light_on_a_floor_is_what_the_formula_says() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let material = Material {
        roughness_factor: ROUGHNESS,
        metallic_factor: 0.0,
        ..stage.materials.fallback().clone()
    };
    stage.materials.insert("a", Some(material), Vec::new());
    stage.materials.update().expect("a table");
    stage.material = stage.materials.index("a").expect("in the table");
    stage.light.directional_light_intensity = 0.0;
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let [floor] = some_entities();

    let falloffs = [
        LightFalloff::Linear,
        LightFalloff::Quadratic,
        LightFalloff::InverseSquare,
    ];
    // Shines down at an angle. The last cone has a hard edge.
    let axis = Vec3::new(0.6, 0.0, -0.8);
    // As an 8-bit screen shows it, to compare the far places with the origin.
    let shown = |color: Vec3| color.clamp(Vec3::ZERO, Vec3::ONE).powf(1.0 / 2.2) * 255.0;
    let mut at_origin = Vec::new();
    let cones = [None, Some((20.0f32, 35.0f32)), Some((25.0, 25.0))];
    for (place, falloff) in [Vec3::ZERO, PLACE, Vec3::X * 4000.0]
        .into_iter()
        .flat_map(|place| falloffs.map(|falloff| (place, falloff)))
    {
        let mut camera = front();
        (camera.position, camera.target) = (place + Vec3::new(-4.0, 0.0, 7.0), place);
        let ground = Thing {
            entity: floor,
            mesh: &cube,
            model: Mat4::from_translation(place - Vec3::Z * 0.5)
                * Mat4::from_scale(Vec3::new(100.0, 100.0, 1.0)),
            palette: &[],
        };
        let position = place + Vec3::new(-0.5, 0.25, 2.0);
        let relative = position - camera.position;
        for (nth, cone) in cones.into_iter().enumerate() {
            let light = match cone {
                None => LocalLight::point(
                    &PointLight {
                        color: COLOR,
                        intensity: INTENSITY,
                        radius: RADIUS,
                        falloff,
                        ..PointLight::default()
                    },
                    position,
                ),
                Some((inner_angle, outer_angle)) => LocalLight::spot(
                    &SpotLight {
                        color: COLOR,
                        intensity: INTENSITY,
                        radius: RADIUS,
                        inner_angle,
                        outer_angle,
                        falloff,
                    },
                    position,
                    axis,
                ),
            };
            stage.local_lights = vec![light];
            stage.draw(&camera.view(), &[ground]);

            let (mut lit, mut faint, mut dark, mut worst) = (0, 0, 0, 0.0f32);
            let image = stage.hdr();
            if place == Vec3::ZERO {
                at_origin.push(image.clone());
            }
            let there = &at_origin[falloff as usize * cones.len() + nth];
            let moved = |(a, b): (&Vec3, &Vec3)| (shown(*a) - shown(*b)).abs().max_element() > 2.0;
            let moved = image.iter().zip(there).filter(|pair| moved(*pair)).count();
            for (pixel, seen) in image.into_iter().enumerate() {
                let point = on_floor(&camera, place.z, pixel);
                let distance = relative.distance(point);
                let to_light = (relative - point) / distance;
                let angle = (-to_light).dot(axis).clamp(-1.0, 1.0).acos().to_degrees();
                // On a hard edge a pixel is on either side.
                if cone.is_some_and(|(inner, outer)| inner == outer && (angle - outer).abs() < 0.05)
                {
                    continue;
                }
                let of_cone = cone.map_or(1.0, |(inner, outer)| {
                    let [angle, inner, outer] =
                        [angle, inner, outer].map(|angle| angle.to_radians().cos());
                    let share = (angle - outer) / (inner - outer);
                    share.clamp(0.0, 1.0).powi(2)
                });
                let share = distance_share(falloff, distance) * of_cone;
                let expected =
                    COLOR * INTENSITY * share * reflected(Vec3::Z, -point.normalize(), to_light);
                let off = (seen - expected).abs().max_element();
                worst = worst.max(off / (expected.max_element() + 0.01));
                match share {
                    0.0 => dark += 1,
                    ..0.01 => faint += 1,
                    _ => lit += 1,
                }
                let clearly_out = distance > RADIUS * 1.0001
                    || cone.is_some_and(|(_, outer)| angle > outer + 0.05);
                assert!(!clearly_out || seen == Vec3::ZERO, "{pixel}: {seen}");
            }
            eprintln!(
                "{place} {falloff:?} {cone:?}: {lit} lit, {faint} faint, {dark} dark pixels, \
                 samples off by {worst} at most, {moved} unlike at the origin"
            );
            // The tolerance of the goldens.
            assert!(moved * 2000 <= there.len(), "{falloff:?} {cone:?}: {moved}");
            assert!(worst < 0.01, "{falloff:?} {cone:?}: {worst}");
            assert!(lit > 1000 && dark > 1000, "{lit} lit, {dark} dark");
        }
    }
}

/// Each light adds its own, and an unlit scene stays as it is.
#[test]
fn lights_add_up() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let [floor] = some_entities();
    let mut camera = front();
    camera.position = PLACE + Vec3::new(-4.0, 0.0, 7.0);
    let ground = Thing {
        entity: floor,
        mesh: &cube,
        model: Mat4::from_translation(PLACE - Vec3::Z * 0.5)
            * Mat4::from_scale(Vec3::new(100.0, 100.0, 1.0)),
        palette: &[],
    };
    let at = |y: f32| PLACE + Vec3::new(0.0, y, 1.0);
    let point = LocalLight::point(&PointLight::default(), at(-1.0));
    let spot = LocalLight::spot(&SpotLight::default(), at(1.0), Vec3::NEG_Z);
    let mut hdr = |lights: &[LocalLight]| {
        stage.local_lights = lights.to_vec();
        stage.draw(&camera.view(), &[ground]);
        stage.hdr()
    };
    let [none, first, second, both] = [&[][..], &[point], &[spot], &[point, spot]].map(&mut hdr);
    let mut changed = 0;
    for pixel in 0..none.len() {
        let sum = first[pixel] + second[pixel] - none[pixel];
        assert!(both[pixel].abs_diff_eq(sum, 0.003), "pixel {pixel}");
        changed += u32::from(first[pixel] != none[pixel] && second[pixel] != none[pixel]);
    }
    assert!(changed > 1000, "{changed}");
    assert!(hdr(&[]) == none);
}

/// The picture is that of the loop over every light, to the last bit, and no pixel gets
/// light that its cluster does not know of.
#[test]
fn clusters_give_the_picture_of_every_light() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    stage.light.directional_light_intensity = 0.05;
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let entities = some_entities::<40>();
    // Boxes on a floor, up to 200 m away.
    let boxes: Vec<_> = (0..)
        .zip(entities)
        .map(|(i, entity)| {
            let at = Vec3::new((i * i) as f32 / 8.0 - 3.0, (i * 7 % 11) as f32 - 5.0, 0.0);
            let (at, size) = match i {
                0 => (Vec3::Z * -0.5, Vec3::new(500.0, 500.0, 1.0)),
                // Beside the eye, for the lights there.
                1 => (Vec3::new(-5.3, 0.3, 1.8), Vec3::splat(0.2)),
                _ => (at, Vec3::new(1.0, 1.0, 2.0)),
            };
            Thing {
                entity,
                mesh: &cube,
                model: Mat4::from_translation(PLACE + at) * Mat4::from_scale(size),
                palette: &[],
            }
        })
        .collect();
    let mut eye = front();
    (eye.position, eye.target) = (PLACE + Vec3::new(-6.0, 0.0, 2.0), PLACE + Vec3::X * 4.0);
    let camera = eye.view();
    let point = |at: Vec3, radius: f32| {
        let light = PointLight {
            radius,
            ..PointLight::default()
        };
        LocalLight::point(&light, PLACE + at)
    };
    // Every angle from 5 to 90 degrees, in all directions, from small to large.
    let mixed = |count: usize| -> Vec<LocalLight> {
        (0..count)
            .map(|i| {
                let turn = i as f32 * 2.4;
                let at = Vec3::new((i * 13 % 97) as f32, 8.0 * turn.sin(), (i % 7) as f32 * 0.7);
                let outer_angle = 5.0 + (i * 17 % 86) as f32;
                let light = SpotLight {
                    radius: 1.0 + (i % 9) as f32,
                    inner_angle: outer_angle / 2.0,
                    outer_angle,
                    ..SpotLight::default()
                };
                let direction = Vec3::new(turn.cos(), turn.sin(), (i % 5) as f32 / 2.0 - 1.5);
                match i % 3 {
                    0 => point(at, light.radius),
                    _ => LocalLight::spot(&light, PLACE + at, direction.normalize()),
                }
            })
            .collect()
    };
    let jittered = CameraView {
        jitter: Vec2::new(0.4, -0.3),
        ..camera
    };
    let at_the_camera = camera.position - PLACE;
    let ahead = eye.target - eye.position;
    for (what, lights, camera, size) in [
        ("no light", vec![], camera, SIZE),
        (
            "around the camera",
            vec![point(at_the_camera, 5.0)],
            camera,
            SIZE,
        ),
        (
            "across the near plane",
            vec![point(at_the_camera + ahead.normalize() * 0.5, 0.6)],
            camera,
            SIZE,
        ),
        ("many in one", vec![point(Vec3::Z, 3.0); 65], camera, SIZE),
        (
            "as many as there can be",
            mixed(MAX_LOCAL_LIGHTS),
            camera,
            SIZE,
        ),
        ("a jitter", mixed(300), jittered, SIZE),
        ("another size", mixed(300), camera, [311, 173]),
    ] {
        stage.renderer.resize(size[0], size[1]).expect("resized");
        stage.target = Stage::target(&stage.gpu, size);
        stage.local_lights = lights;
        stage.every_light = false;
        stage.draw(&camera, &boxes);
        let most = stage.last.as_ref().and_then(|(frame, ..)| {
            let lights = stage.local_lights.iter();
            let lights: Vec<_> = lights.map(|l| l.relative_to(camera.position)).collect();
            let clusters = frame.clusters.as_ref()?;
            let checked = clusters.check(&stage.gpu, &lights).expect(what);
            assert!(checked.pixels > 0, "{what}: nothing drawn");
            Some(checked.most_lights)
        });
        let clustered = stage.hdr();
        stage.every_light = true;
        stage.draw(&camera, &boxes);
        assert!(clustered == stage.hdr(), "{what}");

        let all = stage.local_lights.len();
        eprintln!("{what}: at most {most:?} of {all} lights in a cluster, samples");
        assert_eq!(most.is_none(), all == 0, "{what}");
        assert!(all < 100 || most < Some(all as u32 / 2), "{what}: {most:?}");
        assert!(what != "many in one" || most == Some(65), "{most:?}");
        stage.local_lights.clear();
        stage.draw(&camera, &boxes);
        assert_eq!(
            clustered == stage.hdr(),
            all == 0,
            "{what} lights something"
        );
    }
}

/// Where rounding is large next to what is lit: very far away, at the edge of a very wide
/// view, and at the tip of a very long cone.
#[test]
fn clusters_lose_no_light_at_extreme_sizes() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    stage.light.directional_light_intensity = 0.0;
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let [entity] = some_entities();
    let eye = |fov: f32, planes: [f32; 2], target: Vec3, size: [u32; 2]| {
        let mut eye = Camera3D::new(size[0] as f32, size[1] as f32);
        (eye.position, eye.target) = (Vec3::ZERO, target);
        (eye.fov, [eye.near, eye.far]) = (fov.to_radians(), planes);
        eye
    };
    let point = |at: Vec3, radius: f32| {
        let light = PointLight {
            radius,
            intensity: 5.0,
            ..PointLight::default()
        };
        LocalLight::point(&light, at)
    };
    // At the edge of so wide a view, 1 m ahead is 200 m away, and what a GPU rounds in a
    // pixel's depth or place on the screen moves it along its ray. So the lights are in
    // a row along the ray, without a gap: some of them reach the pixel on every GPU.
    let row = |at: Vec3, radius: f32| -> Vec<LocalLight> {
        let along = |i: i32| at + at.normalize() * (i - 500) as f32 * radius;
        (0..1000).map(|i| point(along(i), radius)).collect()
    };
    let axis = Vec3::new(4.0, 1.0, 1.0).normalize();
    let long_cone = |radius: f32| {
        let light = SpotLight {
            radius,
            intensity: 5.0,
            inner_angle: 20.0,
            outer_angle: 30.0,
            ..SpotLight::default()
        };
        LocalLight::spot(&light, axis * 0.9997, axis)
    };
    let facing_x = |x: f32, width: f32| {
        Mat4::from_translation(Vec3::X * (x + 0.5)) * Mat4::from_scale(Vec3::new(1.0, width, width))
    };
    // Across the view, this far ahead.
    let across = |eye: &Camera3D, ahead: f32| {
        eye.view_matrix().inverse()
            * Mat4::from_translation(Vec3::NEG_Z * (ahead + 0.5))
            * Mat4::from_scale(Vec3::new(4000.0, 10.0, 1.0))
    };
    let (size, wide) = ([321, 181], [2040, 15]);
    let far = eye(45.0, [2.0, 200_000.0], Vec3::X, size);
    let wide_a = eye(120.0, [0.1, 1000.0], Vec3::new(4.0, 1.0, 1.0), wide);
    let wide_b = eye(120.0, [0.1, 1000.0], Vec3::new(17.0, 2.0, 33.0), wide);
    let near = eye(45.0, [0.1, 1000.0], Vec3::new(4.0, 1.0, 1.0), size);
    let tip = facing_x(0.99995 * axis.x, 20.0);
    let (at_a, at_b) = (
        Vec3::new(50.932545, -199.72403, 0.2356547),
        Vec3::new(24.53987, -204.64848, 0.8875983),
    );
    for (what, eye, wall, lights, size) in [
        (
            "120 km away",
            &far,
            facing_x(120_000.0, 200_000.0),
            vec![point(Vec3::X * 119_000.0, 5000.0)],
            size,
        ),
        (
            "a border of a wide view",
            &wide_a,
            across(&wide_a, 1.0),
            row(at_a, 0.0004),
            wide,
        ),
        (
            "another border",
            &wide_b,
            across(&wide_b, 1.00001),
            row(at_b, 0.0002),
            wide,
        ),
        ("a cone of 5 km", &near, tip, vec![long_cone(5002.0)], size),
        (
            "a cone of 100 km",
            &near,
            tip,
            vec![long_cone(100_000.0)],
            size,
        ),
    ] {
        stage.renderer.resize(size[0], size[1]).expect("resized");
        stage.target = Stage::target(&stage.gpu, size);
        stage.local_lights = lights;
        let thing = Thing {
            entity,
            mesh: &cube,
            model: wall,
            palette: &[],
        };
        stage.every_light = false;
        stage.draw(&eye.view(), &[thing]);
        let lights = stage.local_lights.iter();
        let lights: Vec<_> = lights
            .map(|light| light.relative_to(eye.position))
            .collect();
        let clusters = stage
            .last
            .as_ref()
            .and_then(|last| last.0.clusters.as_ref());
        let checked = clusters.expect("drawn").check(&stage.gpu, &lights);
        let checked = checked.expect(what);
        assert!(checked.most_lights > 0, "{what}: no light in any cluster");
        assert!(checked.pixels > 0, "{what}: nothing drawn");
        let clustered = stage.hdr();
        stage.every_light = true;
        stage.draw(&eye.view(), &[thing]);
        let every = stage.hdr();
        let lit = every.iter().filter(|color| color.max_element() > 0.0);
        assert!(lit.count() > 0, "{what}: the light reaches nothing");
        assert!(clustered == every, "{what}");
    }
}

#[test]
fn the_debug_view_counts_the_lights_of_a_cluster() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    stage.debug_view = DebugView::Lights;
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let [entity] = some_entities();
    let wall = Thing {
        entity,
        mesh: &cube,
        model: Mat4::from_translation(PLACE) * Mat4::from_scale(Vec3::new(1.0, 4.0, 4.0)),
        palette: &[],
    };
    let light = LocalLight::point(&PointLight::default(), PLACE);
    let middle = (SIZE[1] / 2 * SIZE[0] + SIZE[0] / 2) as usize;
    // Blue, green, red.
    for (lights, color) in [
        (0, [0, 0, 0]),
        (16, [255, 0, 0]),
        (32, [0, 255, 0]),
        (48, [0, 0, 255]),
        (200, [255, 255, 255]),
    ] {
        stage.local_lights = vec![light; lights];
        stage.draw(&front().view(), &[wall]);
        let picture = stage.picture();
        assert_eq!(picture[middle][..3], color, "{lights}");
        assert_eq!(picture[0][..3], [0; 3], "where nothing is");
    }
}
