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

/// With the sun straight above, in the air of the default sky and in haze alone.
fn overhead() -> [(f32, DrawnSky); 2] {
    [(1.0, 1.0), (0.0, 5.0)].map(|(air, haze)| {
        let high = Sky {
            hour: 12.0,
            tilt: 0.0,
            air,
            haze,
            ..Sky::default()
        };
        (high.hour, drawn(high, SUN))
    })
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

/// What a surface mirrors to an eye: the sum over the highlight of `reflected` in
/// `lighting.frag`, with the rays where that is. `straight` is how much it mirrors at right
/// angles: 1 for white metal, 0.04 for paint.
fn mirrored(
    (air, light): (&Atmosphere, &SkyLight),
    (normal, eye): (Vec3, Vec3),
    rough: f32,
    straight: f32,
) -> Vec3 {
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
        let share = share * (straight + (1.0 - straight) * (1.0 - half.dot(eye)).powi(5));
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
    let hours = [0.0, 6.0, 7.0, 9.0, 12.0, 15.0, 17.5, 18.0, 18.5];
    for (hour, sky) in hours
        .map(|hour| (hour, sky_at(hour)))
        .into_iter()
        .chain(overhead())
    {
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
        for (shade, normal) in shades.iter().zip(&normals) {
            let expected = on_white(&air, &light, *normal);
            let off = (shade.indirect / expected - 1.0).abs().max_element();
            eprintln!("{hour} {normal}: {off:.4}");
            assert!(shade.indirect.is_finite());
            if off > 0.02 {
                wrong.push((hour, *normal, off));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// The pictures of the sky hold no more than 65,504.
#[test]
fn the_brightest_sun_gives_as_many_times_the_light() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let probe = Probe::new(&stage);
    let camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
    let points = SIDES.map(|normal| Point {
        position: Vec3::ZERO,
        normal,
    });
    for clear in [1.0, 0.0] {
        let sky = Sky {
            hour: 12.0,
            air: clear,
            haze: clear,
            ..Sky::default()
        };
        let [dim, bright] = [1.0, 1e6].map(|sun| {
            stage.sky = Some(drawn(sky, Vec3::splat(sun)));
            stage.draw(&camera.view(), &[]);
            let shades = probe.shades(&stage, &points).into_iter();
            shades.map(|it| it.indirect / sun).collect::<Vec<_>>()
        });
        for (dim, bright) in dim.iter().zip(&bright) {
            assert!(
                dim.abs_diff_eq(*bright, dim.max_element() * 0.01),
                "{dim} {bright}"
            );
        }
    }
}

/// What white paint sends to an eye beside that: what it does not mirror.
fn scattered((air, light): (&Atmosphere, &SkyLight), (normal, eye): (Vec3, Vec3)) -> Vec3 {
    let rays = evenly().map(|[share, turn]| around(normal, share.sqrt(), turn));
    let all = rays.map(|ray| {
        let mirrors = 0.04 + 0.96 * (1.0 - (ray + eye).normalize().dot(eye)).powi(5);
        air.onto_surfaces(light, ray) * (1.0 - mirrors)
    });
    all.sum::<Vec3>() / SAMPLES as f32
}

/// White metal, black paint and white paint, each against the sum over the surface model.
#[test]
fn surfaces_send_the_sum_over_the_suns_surface_model() {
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
    // Two of them have no more than one part of the light each, so that a mistake in one of
    // the parts cannot hide in the other.
    let kinds = [
        ("white metal", 1.0, 1.0),
        ("black paint", 0.0, 0.0),
        ("white paint", 1.0, 0.0),
    ];
    for ((kind, color, metal), rough) in kinds
        .into_iter()
        .flat_map(|kind| [0.1, 0.3, 0.5, 0.7, 1.0f32].map(|rough| (kind, rough)))
    {
        let material = Material {
            base_color_factor: [color, color, color, 1.0],
            roughness_factor: rough,
            metallic_factor: metal,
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
                    let color = stage.hdr()[pixel];
                    assert!(color.is_finite());
                    seen.push((color, normal, eye));
                }
            }
            let sum = |&(_, normal, eye): &(Vec3, Vec3, Vec3)| {
                let (sky, place) = ((&*air, &light), (normal, eye));
                let straight = if metal == 1.0 { 1.0 } else { 0.04 };
                let scatters = color * (1.0 - metal);
                let mut all = mirrored(sky, place, rough, straight);
                if scatters > 0.0 {
                    all += scattered(sky, place) * scatters;
                }
                all
            };
            let expected = in_parallel(&seen, sum);
            assert!(expected.iter().all(|color| color.is_finite()));
            let mean = expected.iter().sum::<Vec3>() / expected.len() as f32;
            let pairs = expected.iter().zip(&seen);
            let off = pairs.map(|(expected, seen)| {
                (luminance(seen.0) - luminance(*expected)).abs() / luminance(mean)
            });
            let mut off: Vec<f32> = off.collect();
            off.sort_by(f32::total_cmp);
            let average = off.iter().sum::<f32>() / off.len() as f32;
            // The rest looks along the horizon, where one side is the ground and the other a
            // low sun's glow: one patch of the sky cannot be both.
            let nine_of_ten = off[off.len() * 9 / 10];
            let most = off[off.len() - 1];
            // All together, in each color.
            let tint = seen.iter().map(|seen| seen.0).sum::<Vec3>() / seen.len() as f32 / mean;
            eprintln!(
                "{kind}, {rough:.2} at {hour}: off by {average:.4} of the mean, 9 of 10 by less \
                 than {nine_of_ten:.4}, at most {most:.4}; all together {tint}"
            );
            let tinted = (tint - 1.0).abs().max_element() > 0.05;
            if average > 0.05 || nine_of_ten > 0.11 || tinted {
                wrong.push((kind, rough, hour, average, nine_of_ten, tint));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// The sums over few directions that the CPU does in each frame.
#[test]
fn the_cpu_knows_the_light_from_above_and_the_mean() {
    let hours = [0.0, 6.0, 7.0, 9.0, 12.0, 15.0, 17.5, 18.5];
    let [high, in_haze] = overhead();
    // Few cells miss some of the small glow overhead that haze without air has.
    let skies = hours.map(|hour| (hour, sky_at(hour), 0.03)).into_iter();
    for (hour, sky, limit) in skies.chain([(high.0, high.1, 0.03), (in_haze.0, in_haze.1, 0.15)]) {
        let DrawnSky { light, air, .. } = sky;
        let rays = evenly().map(|[share, turn]| around(Vec3::Z, share * 2.0 - 1.0, turn));
        let all = rays.map(|ray| air.onto_surfaces(&light, ray)).sum::<Vec3>() / SAMPLES as f32;
        let above = on_white(&air, &light, Vec3::Z);
        for (found, expected) in [(light.all, all), (light.above, above)] {
            assert!(found.is_finite() && expected.is_finite());
            let off = (found / expected - 1.0).abs().max_element();
            assert!(off < limit, "{hour}: {found}, not {expected}");
        }
    }
}
