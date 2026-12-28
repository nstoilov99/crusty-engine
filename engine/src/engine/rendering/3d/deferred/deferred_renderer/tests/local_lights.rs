//! Point and spot lights on a floor, held against the formula.

use super::{front, some_entities, Stage, Thing, PLACE, SIZE};
use crate::engine::camera::Camera3D;
use crate::engine::ecs::components::{LightFalloff, PointLight, SpotLight};
use crate::engine::rendering::rendering_3d::material::Material;
use crate::engine::rendering::rendering_3d::LocalLight;
use glam::{Mat4, Vec3, Vec4};
use std::f32::consts::PI;

const ROUGHNESS: f32 = 0.6;
const COLOR: Vec3 = Vec3::new(1.0, 0.5, 0.25);
const INTENSITY: f32 = 8.0;
const RADIUS: f32 = 4.0;

/// The point of the floor that a pixel shows, relative to the camera.
fn on_floor(camera: &Camera3D, floor: f32, pixel: usize) -> Vec3 {
    let [x, y] = [pixel as u32 % SIZE[0], pixel as u32 / SIZE[0]];
    let ndc = |at: u32, size: u32| (at as f32 + 0.5) / size as f32 * 2.0 - 1.0;
    let mut rotation = camera.view_matrix();
    rotation.w_axis = Vec4::W;
    let relative_from_clip = (camera.projection_matrix() * rotation).inverse();
    let ray = relative_from_clip.project_point3(Vec3::new(ndc(x, SIZE[0]), ndc(y, SIZE[1]), 0.5));
    ray * ((floor - camera.position.z) / ray.z)
}

/// What a white surface that faces up sends back of a light: the surface model of
/// the sun (Cook and Torrance).
fn reflected(eye: Vec3, to_light: Vec3) -> f32 {
    let half = (eye + to_light).normalize();
    let (cos_eye, cos_light) = (eye.z, to_light.z.max(0.0));
    let a2 = ROUGHNESS.powi(4);
    let spread = a2 / (PI * (half.z * half.z * (a2 - 1.0) + 1.0).powi(2));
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
                let expected = COLOR * INTENSITY * share * reflected(-point.normalize(), to_light);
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
