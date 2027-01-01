//! The sky's light on surfaces, held against sums over the sky that the CPU works out.

use super::points::Probe;
use super::sky::drawn;
use super::{some_entities, Stage, Thing, SIZE};
use crate::engine::camera::Camera3D;
use crate::engine::ecs::components::Sky;
use crate::engine::rendering::rendering_3d::material::Material;
use crate::engine::rendering::rendering_3d::{Atmosphere, DrawnSky, SkyLight};
use glam::{Mat4, Quat, Vec3};
use light_trace::{luminance, Point};
use std::f32::consts::TAU;

const SUN: Vec3 = Vec3::new(3.0, 2.5, 2.0);
const SAMPLES: u32 = 10_000;

fn sky_at(hour: f32) -> DrawnSky {
    drawn(
        Sky {
            hour,
            ..Sky::default()
        },
        SUN,
    )
}

/// Even over a square.
fn evenly() -> impl Iterator<Item = [f32; 2]> {
    (0..SAMPLES).map(|i| {
        let turned = i.reverse_bits() as f32 / 2f32.powi(32);
        [(i as f32 + 0.5) / SAMPLES as f32, turned]
    })
}

/// With `cos` to `axis`, and `turn` of a whole turn around it.
fn around(axis: Vec3, cos: f32, turn: f32) -> Vec3 {
    let (right, ahead) = axis.any_orthonormal_pair();
    let (y, x) = (turn * TAU).sin_cos();
    (right * x + ahead * y) * (1.0 - cos * cos).max(0.0).sqrt() + axis * cos
}

/// What a white surface that faces along `normal` sends back of the sky and the ground.
fn on_white(air: &Atmosphere, light: &SkyLight, normal: Vec3) -> Vec3 {
    let rays = evenly().map(|[share, turn]| around(normal, share.sqrt(), turn));
    rays.map(|ray| air.onto_surfaces(light, ray)).sum::<Vec3>() / SAMPLES as f32
}

/// What a white metal sends to an eye: the sum over `reflected` of `lighting.frag`, with the
/// rays where its highlight is.
fn on_metal(air: &Atmosphere, light: &SkyLight, normal: Vec3, eye: Vec3, rough: f32) -> Vec3 {
    let a2 = rough.max(0.045).powi(4);
    let k = (rough.max(0.045) + 1.0).powi(2) / 8.0;
    let open = |cos: f32| cos / (cos * (1.0 - k) + k);
    let cos_eye = normal.dot(eye);
    let mut sum = Vec3::ZERO;
    for [share, turn] in evenly() {
        let cos_half = ((1.0 - share) / (1.0 + (a2 - 1.0) * share)).sqrt();
        let half = around(normal, cos_half, turn);
        let ray = half * 2.0 * half.dot(eye) - eye;
        let cos_light = normal.dot(ray);
        if cos_light <= 0.0 {
            continue;
        }
        // The spread of the highlight is in how often a ray comes. What is left of the model:
        let share = open(cos_eye) * open(cos_light) * half.dot(eye) / (cos_eye * cos_half);
        sum += air.onto_surfaces(light, ray) * share;
    }
    sum / SAMPLES as f32
}

/// What a function gives for each, on a few threads.
fn in_parallel<T: Sync, R: Send>(items: &[T], of: impl Fn(&T) -> R + Sync) -> Vec<R> {
    std::thread::scope(|scope| {
        let parts = items.chunks(items.len().div_ceil(6));
        let parts = parts.map(|part| scope.spawn(|| part.iter().map(&of).collect::<Vec<R>>()));
        let parts: Vec<_> = parts.collect();
        let parts = parts.into_iter();
        parts.flat_map(|part| part.join().expect("done")).collect()
    })
}

const SIDES: [Vec3; 6] = [
    Vec3::Z,
    Vec3::NEG_Z,
    Vec3::X,
    Vec3::NEG_X,
    Vec3::Y,
    Vec3::NEG_Y,
];

#[test]
fn a_white_surface_gets_the_sum_over_the_sky() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let probe = Probe::new(&stage);
    let tilted = [Vec3::new(0.48, 0.64, 0.6), Vec3::new(-0.6, 0.0, -0.8)];
    let normals: Vec<_> = SIDES.into_iter().chain(tilted).collect();
    let camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
    let mut wrong = Vec::new();
    for hour in [0.0, 6.0, 7.0, 9.0, 12.0, 15.0, 17.5, 18.0, 18.5] {
        let sky = sky_at(hour);
        let (light, air) = (sky.light, sky.air.clone());
        stage.sky = Some(sky);
        stage.draw(&camera.view(), &[]);
        let points: Vec<_> = normals
            .iter()
            .map(|normal| Point {
                position: Vec3::ZERO,
                normal: *normal,
            })
            .collect();
        let shades = probe.shades(&stage, &points);
        let flat = (shades[0].indirect / light.above - 1.0).abs().max_element();
        for (shade, normal) in shades.iter().zip(&normals) {
            let expected = on_white(&air, &light, *normal);
            let off = (shade.indirect / expected - 1.0).abs().max_element();
            eprintln!("{hour} {normal}: {off:.4}; above, next to the sum of before {flat:.4}");
            if off > 0.02 {
                wrong.push((hour, *normal, off));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn metal_mirrors_the_sum_over_its_surface_model() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    stage.light.directional_light_intensity = 0.0;
    let cube = stage.cubes(&[(Vec3::ZERO, 0)]);
    let [entity] = some_entities();
    // All around, and straight up.
    let normals: Vec<Vec3> = (0..12)
        .map(|i| around(Vec3::Z, 1.0 - 2.0 * i as f32 / 12.0, i as f32 * 0.382))
        .collect();
    let mut wrong = Vec::new();
    for rough in [0.1, 0.3, 0.5, 0.7, 1.0f32] {
        let material = Material {
            roughness_factor: rough,
            metallic_factor: 1.0,
            ..stage.materials.fallback().clone()
        };
        stage.wear(material);
        // As the target holds it.
        let rough = (rough * 255.0).round() / 255.0;
        for hour in [7.0, 12.0, 17.5] {
            let sky = sky_at(hour);
            let (light, air) = (sky.light, sky.air.clone());
            stage.sky = Some(sky);
            let mut seen = Vec::new();
            for (nth, normal) in (0..).zip(normals.iter().copied()) {
                let wall = Thing {
                    entity,
                    mesh: &cube,
                    model: Mat4::from_quat(Quat::from_rotation_arc(Vec3::Z, normal))
                        * Mat4::from_scale(Vec3::new(50.0, 50.0, 1.0)),
                    palette: &[],
                };
                for degrees in [3.0, 25.0, 45.0] {
                    let turn = nth as f32 * 0.27 + degrees / 100.0;
                    let eye = around(normal, f32::to_radians(degrees).cos(), turn);
                    let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
                    camera.look_at(normal * 0.5 + eye * 5.0, normal * 0.5);
                    stage.draw(&camera.view(), &[wall]);
                    let pixel = (SIZE[1] / 2 * SIZE[0] + SIZE[0] / 2) as usize;
                    seen.push((luminance(stage.hdr()[pixel]), normal, eye));
                }
            }
            let sum = |(_, normal, eye): &(f32, Vec3, Vec3)| {
                luminance(on_metal(&air, &light, *normal, *eye, rough))
            };
            let expected = in_parallel(&seen, sum);
            let mean = expected.iter().sum::<f32>() / expected.len() as f32;
            let off = expected.iter().zip(&seen);
            let off = off.map(|(expected, seen)| (seen.0 - expected).abs() / mean);
            let mut off: Vec<f32> = off.collect();
            off.sort_by(f32::total_cmp);
            let average = off.iter().sum::<f32>() / off.len() as f32;
            // The rest looks along the horizon, where one side is the ground and the other a
            // low sun's glow: one patch of the sky cannot be both.
            let nine_of_ten = off[off.len() * 9 / 10];
            let most = off[off.len() - 1];
            eprintln!(
                "{rough:.2} at {hour}: off by {average:.4} of the mean, 9 of 10 by less than \
                 {nine_of_ten:.4}, at most {most:.4}"
            );
            if average > 0.05 || nine_of_ten > 0.1 {
                wrong.push((rough, hour, average, nine_of_ten));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// The sums over few directions that the CPU does in each frame.
#[test]
fn the_cpu_knows_the_light_from_above_and_the_mean() {
    for hour in [0.0, 6.0, 7.0, 9.0, 12.0, 15.0, 17.5, 18.5] {
        let DrawnSky { light, air, .. } = sky_at(hour);
        let rays = evenly().map(|[share, turn]| around(Vec3::Z, share * 2.0 - 1.0, turn));
        let all = rays.map(|ray| air.onto_surfaces(&light, ray)).sum::<Vec3>() / SAMPLES as f32;
        let above = on_white(&air, &light, Vec3::Z);
        for (found, expected) in [(light.all, all), (light.above, above)] {
            let off = (found / expected - 1.0).abs().max_element();
            assert!(off < 0.03, "{hour}: {found}, not {expected}");
        }
    }
}
