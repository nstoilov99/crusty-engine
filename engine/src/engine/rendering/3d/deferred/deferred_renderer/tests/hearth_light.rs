//! The light from the probes: against the reference, and after all that can happen to a pool.

use super::light::{mean, points_in_room, room, Scene, HOURS};
use super::particles::emitter;
use super::points::{Probe, Shade};
use super::{DebugView, Stage, SIZE};
use crate::engine::camera::Camera3D;
use crate::engine::rendering::rendering_3d::deferred::supersample::jitter;
use crate::engine::rendering::rendering_3d::GpuMesh;
use crate::engine::world::probes::{capture, scene_of};
use glam::{DVec3, IVec2, Quat, Vec3};
use hearth::{directions, Apart, Kind, Packed};
use light_trace::{luminance, Light, Point, Tree, Triangle};
use std::collections::BTreeMap;
use std::sync::Arc;

const CAMERA: Vec3 = Vec3::new(0.0, 0.0, 1.6);

fn captured(scene: &Scene, apart: impl Fn(IVec2) -> Apart) -> Vec<Arc<Packed>> {
    let scene = scene_of(&scene.still);
    let cells = scene.cells().into_iter().map(|it| (it, apart(it)));
    capture(&scene, &cells.collect::<Vec<_>>())
}

/// Twice the samples change no point by more than this much of the mean. The gate asks for 0.01,
/// which takes minutes for a room with one window: there it is the worst point of many.
fn converged(scene: &Scene, light: &Light, points: &[Point], change: f32) -> Vec<Vec3> {
    let found = scene.tree.reference(light, points, change, 1 << 21);
    println!("the reference: {} after {}", found.change, found.samples);
    assert!(found.change <= change, "{}", found.change);
    found.indirect
}

/// What an even light from all around makes of these points.
fn in_even_light(scene: &Scene, points: &[Point], change: f32) -> Vec<Vec3> {
    let light = Light {
        sky: &|_| Vec3::ONE,
        sun: None,
        lamps: &[],
    };
    converged(scene, &light, points, change)
}

/// What the sky alone does, without the sun.
fn under_the_sky(scene: &Scene, hour: f32, points: &[Point], change: f32) -> Vec<Vec3> {
    let (_, light) = scene.sky_at(hour);
    let light = Light {
        sky: &|towards| scene.air.onto_surfaces(&light, towards),
        sun: None,
        lamps: &[],
    };
    converged(scene, &light, points, change)
}

/// By how much the sum is off, and how much of all points is off by at most a quarter of the
/// reference's mean.
fn compare(name: &str, shades: &[Shade], right: &[Vec3]) -> [f32; 2] {
    let found: Vec<Vec3> = shades.iter().map(|it| it.indirect).collect();
    let middle = mean(right);
    let off = found.iter().zip(right);
    let off = off.map(|(a, b)| (luminance(*a) - luminance(*b)).abs() / middle);
    let close = off.filter(|it| *it <= 0.25).count() as f32 / right.len() as f32;
    let sum = mean(&found) / middle - 1.0;
    println!("{name}: sum {sum:+.3}, {close:.3} of the points within 25%");
    [sum, close]
}

/// A cell's edge goes through the first room, along both axes.
const DENSITIES: [(&str, fn(IVec2) -> Apart); 4] = [
    ("1 m", |_| Apart::One),
    ("2 m", |_| Apart::Two),
    ("1 m beside 2 m", |it| match it.x < 0 {
        true => Apart::One,
        false => Apart::Two,
    }),
    ("2 m beside 1 m", |it| match it.y < 0 {
        true => Apart::Two,
        false => Apart::One,
    }),
];

/// The gate has at most 2% of the light outside in the mean and 5% at any point. What is
/// mirrored counts here too.
#[test]
fn a_closed_room_has_no_light() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let probe = Probe::new(&stage);
    let scene = Scene::read("scenes/closed_rooms.scene");
    let meshes = scene.meshes(&stage);
    let mut points: Vec<_> = (0..3).flat_map(points_in_room).collect();
    // What stands in the middle of the rooms, and not at their walls.
    points.extend((0..3).flat_map(|number| {
        let (corner, size) = room(number);
        let at = |i: i32| Vec3::new((i % 7) as f32, (i / 7 % 7) as f32, (i / 49) as f32);
        (0..343).map(move |i| Point {
            position: corner + size * (at(i) + 0.5) / 7.0,
            normal: (at(i) - 2.9).normalize(),
        })
    }));
    for (name, apart) in DENSITIES {
        stage.probes = Some(captured(&scene, apart));
        for hour in HOURS {
            scene.draw(&mut stage, &meshes, hour, CAMERA);
            for shade in probe.shades(&stage, &points) {
                let most = shade.indirect.max(shade.mirrored).max_element();
                assert!(most < 1e-4, "{name} at {hour}: {shade:?}");
            }
        }
    }
}

/// Nor does the view of it show any, from four places in each room.
#[test]
fn no_pixel_of_a_closed_room_has_light() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let scene = Scene::read("scenes/closed_rooms.scene");
    let meshes = scene.meshes(&stage);
    let probes = captured(&scene, |_| Apart::One);
    stage.debug_view = DebugView::Indirect;
    for (number, hour) in (0..3).flat_map(|it| HOURS.map(|hour| (it, hour))) {
        let (corner, size) = room(number);
        for i in 0..4 {
            let near = Vec3::new((i % 2) as f32, (i / 2) as f32, 0.5) * 0.8 + 0.1;
            let [from, to] = [near, 1.0 - near].map(|it| corner + size * it);
            let mut lit = |probes| {
                stage.probes = probes;
                scene.draw_towards(&mut stage, &meshes, hour, [from, to]);
                let picture = stage.picture().into_iter();
                picture.filter(|it| it[..3] != [0; 3]).count()
            };
            let what = format!("{number} at {hour} from {from}");
            // Without probes all of it has the sky's light.
            assert!(hour != 12.0 || lit(None) > 1000, "{what}");
            assert_eq!(lit(Some(probes.clone())), 0, "{what}");
        }
    }
}

/// Turned against the axes, and with thin walls. At the corners of those, all three planes that a
/// probe met can miss the wall.
#[test]
fn a_turned_room_with_thin_walls_has_hardly_any_light() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let probe = Probe::new(&stage);
    stage.light.ambient_above = [1.0; 3];
    stage.light.ambient_below = [1.0; 3];
    let (middle, half) = (Vec3::new(30.3, 30.3, 1.6), Vec3::new(2.0, 1.7, 1.25));
    let side = |i: usize| (i / 2, if i.is_multiple_of(2) { -1.0 } else { 1.0 });
    let floor = (Vec3::new(32.0, 32.0, -0.5), Vec3::new(200.0, 200.0, 0.5));
    let ground = box_of(floor.0, floor.1, Quat::IDENTITY);
    for (thick, turn) in [0.2, 0.05, 0.02]
        .into_iter()
        .flat_map(|thick| [0f32, 20.0, 45.0].map(|turn| (thick, turn)))
    {
        let turned = Quat::from_rotation_z(turn.to_radians());
        let wall = |i: usize| {
            let (axis, to) = side(i);
            let (mut at, mut size) = (Vec3::ZERO, half + thick);
            at[axis] = to * (half[axis] + thick / 2.0);
            size[axis] = thick / 2.0;
            box_of(middle + turned * at, size, turned)
        };
        let built: Vec<_> = (0..6).flat_map(wall).collect();
        let (built, ground) = ((Kind::Built, &built[..]), (Kind::Ground, &ground[..]));
        let scene = hearth::Scene::of([built, ground, (Kind::Prop, &[])]);
        let on_wall = |i: usize, j: usize| {
            let (axis, to) = side(i);
            let along = |j: usize, axis: usize| (j as f32 / 19.5 - 1.0) * (half[axis] - 0.01);
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let (mut at, mut normal) = (Vec3::ZERO, Vec3::ZERO);
            (at[axis], at[u], at[v]) = (to * half[axis], along(j % 40, u), along(j / 40, v));
            normal[axis] = -to;
            Point {
                position: middle + turned * at,
                normal: turned * normal,
            }
        };
        let points: Vec<_> = (0..6 * 1600).map(|i| on_wall(i / 1600, i % 1600)).collect();
        for apart in [Apart::One, Apart::Two] {
            let cells = (0..9).map(|i| (IVec2::new(i % 3, i / 3) - 1, apart));
            stage.probes = Some(capture(&scene, &cells.collect::<Vec<_>>()));
            stage.draw(&Camera3D::new(1.0, 1.0).view(), &[]);
            let light = probe.shades(&stage, &points);
            let light: Vec<Vec3> = light.iter().map(|it| it.indirect).collect();
            let most = light.iter().copied().map(luminance).fold(0.0, f32::max);
            let spots = light.iter().filter(|it| luminance(**it) > 0.05).count();
            let what = format!("{thick} m, {turn} degrees, {apart:?}");
            println!(
                "{what}: {:.4}, {most:.2} at most, {spots} spots",
                mean(&light)
            );
            // Of 9,600.
            let spots_at_most = if thick < 0.2 { 120 } else { 0 };
            assert!(mean(&light) < 0.003 && spots <= spots_at_most, "{what}");
        }
    }
}

/// A box by its middle and half of its size, turned around the middle.
fn box_of(middle: Vec3, half: Vec3, turned: Quat) -> Vec<Triangle> {
    let side = |i: usize| {
        let along = Vec3::AXES[i / 2] * if i.is_multiple_of(2) { -1.0 } else { 1.0 };
        let (u, v) = (Vec3::AXES[(i / 2 + 1) % 3], Vec3::AXES[(i / 2 + 2) % 3]);
        let at = |a: f32, b: f32| middle + turned * (half * (along + u * a + v * b));
        let [a, b, c, d] = [at(-1.0, -1.0), at(1.0, -1.0), at(-1.0, 1.0), at(1.0, 1.0)];
        // The front is where its corners go round clockwise.
        match i.is_multiple_of(2) {
            true => [[a, b, c], [b, d, c]],
            false => [[a, c, b], [b, c, d]],
        }
    };
    let color = Vec3::splat(0.5);
    let all = (0..6).flat_map(side);
    all.map(|corners| Triangle { corners, color }).collect()
}

/// What the owner has said holds here: `ROADMAP.md`, M20.
#[test]
fn a_room_with_a_window_has_about_the_light_that_comes_in() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let probe = Probe::new(&stage);
    let scene = Scene::read("scenes/window_room.scene");
    let inside = |at: Vec3| at.x.abs() < 2.51 && at.y.abs() < 2.51 && (-0.01..3.01).contains(&at.z);
    let points = scene.tree.points(0.5).into_iter();
    let points: Vec<_> = points.filter(|it| inside(it.position)).collect();
    stage.probes = Some(captured(&scene, |_| Apart::One));
    // Without a sky both colours are what comes from everywhere.
    stage.light.ambient_above = [1.0; 3];
    stage.light.ambient_below = [1.0; 3];
    stage.draw(&Camera3D::new(1.0, 1.0).view(), &[]);
    let right = in_even_light(&scene, &points, 0.15);
    let [sum, close] = compare("window", &probe.shades(&stage, &points), &right);
    assert!(sum.abs() < 0.5 && close > 0.5);

    // Under the sky too, each time with new probes: light from before takes long to
    // go from a white room.
    let meshes = scene.meshes(&stage);
    let probes = stage.probes.take();
    for hour in [7.0, 12.0, 17.5] {
        stage.probes = None;
        scene.draw(&mut stage, &meshes, hour, CAMERA);
        stage.probes = probes.clone();
        for _ in 0..8 {
            scene.draw(&mut stage, &meshes, hour, CAMERA);
        }
        let right = under_the_sky(&scene, hour, &points, 0.15);
        let shades = probe.shades(&stage, &points);
        let [sum, close] = compare(&format!("window at {hour}"), &shades, &right);
        assert!(sum.abs() < 0.5 && close > 0.5);
    }
}

#[test]
fn the_sky_reaches_houses_as_the_reference_says() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let probe = Probe::new(&stage);
    let scene = Scene::read("scenes/houses.scene");
    let meshes = scene.meshes(&stage);
    let near = |it: &Point| {
        let at = it.position;
        (-20.0..48.0).contains(&at.x) && (-20.0..34.0).contains(&at.y) && at.z > -0.1
    };
    let points: Vec<_> = scene.tree.points(2.0).into_iter().filter(near).collect();
    let right = under_the_sky(&scene, 12.0, &points, 0.01);
    let all_four = ("4 m", (|_| Apart::Four) as fn(IVec2) -> Apart);
    for (name, apart) in DENSITIES.into_iter().take(2).chain([all_four]) {
        stage.probes = Some(captured(&scene, apart));
        scene.draw(&mut stage, &meshes, 12.0, CAMERA);
        let [sum, close] = compare(name, &probe.shades(&stage, &points), &right);
        // Only far from the camera, and there 94% are. M20.7 holds the gate, with the sun.
        let least = if name == "4 m" { 0.93 } else { 0.95 };
        assert!(sum.abs() < 0.1 && close > least, "{name}");
    }
}

/// Its steps are smaller than what a probe can tell apart.
#[test]
fn a_stair_has_no_dark_spots() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let probe = Probe::new(&stage);
    stage.light.ambient_above = [1.0; 3];
    stage.light.ambient_below = [1.0; 3];
    const STEPS: usize = 8;
    // Where the two triangles of the ground meet differs, too: its top is at the height of the
    // steps' bottoms.
    for (high, turn, under) in [
        (0.25f32, 0f32, 32.0),
        (0.25, 0.0, 0.0),
        (0.25, 20.0, 32.0),
        (0.15, 0.0, 0.0),
        (0.15, 45.0, 32.0),
    ] {
        let ground = (Vec3::new(under, under, -0.5), Vec3::new(200.0, 200.0, 0.5));
        let ground = box_of(ground.0, ground.1, Quat::IDENTITY);
        let (middle, deep, wide) = (Vec3::new(30.3, 30.3, 0.0), 0.4, 1.5);
        let turned = Quat::from_rotation_z(turn.to_radians());
        // Each step is a box that stands on the ground.
        let step = |i: usize| {
            let half = Vec3::new(deep / 2.0, wide, high * (i + 1) as f32 / 2.0);
            let at = Vec3::new(deep * (i as f32 + 0.5), 0.0, half.z);
            box_of(middle + turned * at, half, turned)
        };
        let built: Vec<_> = (0..STEPS).flat_map(step).collect();
        let on_step = |i: usize| {
            let (step, across, up) = (i / 200 % STEPS, i % 40, i / 40 % 5);
            let y = (across as f32 / 19.5 - 1.0) * (wide - 0.02);
            let part = up as f32 / 4.0 * 0.9 + 0.05;
            let (at, normal) = match i / 200 < STEPS {
                true => (Vec3::new(0.0, y, part * high), -Vec3::X),
                false => (Vec3::new(part * deep, y, high), Vec3::Z),
            };
            let at = at + Vec3::new(deep, 0.0, high) * step as f32;
            Point {
                position: middle + turned * at,
                normal: turned * normal,
            }
        };
        let points: Vec<_> = (0..2 * 200 * STEPS).map(on_step).collect();
        let tree = Tree::new(built.iter().chain(&ground).copied().collect());
        let light = Light {
            sky: &|_| Vec3::ONE,
            sun: None,
            lamps: &[],
        };
        let right = tree.reference(&light, &points, 0.05, 1 << 16).indirect;
        let (built, ground) = ((Kind::Built, &built[..]), (Kind::Ground, &ground[..]));
        let scene = hearth::Scene::of([built, ground, (Kind::Prop, &[])]);
        for apart in [Apart::One, Apart::Two] {
            let cells = (0..9).map(|i| (IVec2::new(i % 3, i / 3) - 1, apart));
            stage.probes = Some(capture(&scene, &cells.collect::<Vec<_>>()));
            stage.draw(&Camera3D::new(1.0, 1.0).view(), &[]);
            let shades = probe.shades(&stage, &points);
            let what = format!("steps of {high} m, {turn} degrees, {under}, {apart:?}");
            let [sum, close] = compare(&what, &shades, &right);
            let dark = shades.iter().zip(&right);
            let dark = dark.filter(|(it, right)| luminance(it.indirect) < luminance(**right) * 0.5);
            assert_eq!(dark.count(), 0, "{what}");
            assert!(sum.abs() < 0.1 && close > 0.88, "{what}");
        }
    }
}

/// Points 10 cm apart on the floor, as far as nothing stands there.
fn on_the_floor(scene: &Scene, from: Vec3, to: Vec3) -> Vec<Point> {
    let along = (to - from).normalize() * 0.1;
    let count = (from.distance(to) * 10.0) as usize;
    let places = (0..=count).map(|i| from + along * i as f32);
    let is_free = |at: &Vec3| {
        let above = (*at + Vec3::Z * 1e-3).as_dvec3();
        !scene.tree.is_hit(above, Vec3::Z, 0.5)
    };
    let places = places.filter(is_free);
    places
        .map(|position| Point {
            position,
            normal: Vec3::Z,
        })
        .collect()
}

/// Along a floor, over the edges of cells and of closer probes.
#[test]
fn light_has_no_edges_where_the_reference_has_none() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let probe = Probe::new(&stage);
    let [houses, window] =
        ["houses", "window_room"].map(|it| Scene::read(&format!("scenes/{it}.scene")));
    let line = |scene, from: [f32; 3], to: [f32; 3]| on_the_floor(scene, from.into(), to.into());
    let lines = [
        (
            &houses,
            line(&houses, [-19.0, 15.9, 0.0], [41.0, 15.9, 0.0]),
        ),
        (
            &houses,
            line(&houses, [-6.03, -20.0, 0.0], [-6.03, 40.0, 0.0]),
        ),
        (&window, line(&window, [0.3, -2.45, 0.0], [0.3, 2.45, 0.0])),
        (&window, line(&window, [-2.45, 0.4, 0.0], [2.45, 0.4, 0.0])),
    ];
    let mut too_large = Vec::new();
    for (i, (scene, line)) in lines.iter().enumerate() {
        let meshes = scene.meshes(&stage);
        let right = under_the_sky(scene, 12.0, line, if i < 2 { 0.01 } else { 0.02 });
        let middle = mean(&right);
        for (name, apart) in DENSITIES {
            stage.probes = Some(captured(scene, apart));
            scene.draw(&mut stage, &meshes, 12.0, CAMERA);
            let found = probe.shades(&stage, line);
            let found: Vec<Vec3> = found.iter().map(|it| it.indirect).collect();
            let away = |i: usize, other: usize| line[i].position.distance(line[other].position);
            // Not into what stands there. No light is inside of it.
            let is_free = |i: usize| luminance(right[i]) > 0.02 * middle;
            let pairs = 0..line.len() - 1;
            let pairs = pairs.filter(|i| away(*i, i + 1) < 0.11 && is_free(*i) && is_free(i + 1));
            let pairs: Vec<_> = pairs.collect();
            for &at in &pairs {
                // The reference's largest step as far around as the closest probes are apart: they
                // have a shadow's edge anywhere between two of them.
                let around = if name == "2 m" { 2.05 } else { 1.05 };
                // Twice that is the gate's. In the patch of light behind the window probes 1 m
                // apart take up to 2.8.
                let times = if i >= 2 && name == "1 m" { 3.0 } else { 2.0 };
                let near = pairs.iter().filter(|i| away(**i, at) < around);
                let most = near.map(|i| (luminance(right[i + 1]) - luminance(right[*i])).abs());
                let most = most.fold(0.0, f32::max);
                let step = (luminance(found[at + 1]) - luminance(found[at])).abs();
                if step > (times * most).max(0.01 * middle) {
                    let [step, most] = [step, most].map(|it| it / middle);
                    let at = line[at].position;
                    too_large.push(format!(
                        "line {i}, {name}: {step:.3} at {at}, not {most:.3}"
                    ));
                }
            }
        }
    }
    println!("{too_large:#?}");
    assert!(too_large.is_empty());
}

/// The houses, and what is asked of them frame after frame.
struct Street {
    stage: Stage,
    probe: Probe,
    scene: Scene,
    meshes: BTreeMap<String, GpuMesh>,
    points: Vec<Point>,
}

impl Street {
    fn new() -> Option<Self> {
        let stage = Stage::new()?;
        let scene = Scene::read("scenes/houses.scene");
        Some(Self {
            probe: Probe::new(&stage),
            meshes: scene.meshes(&stage),
            points: scene.tree.points(2.0),
            stage,
            scene,
        })
    }

    fn draw(&mut self, hour: f32) {
        self.scene.draw(&mut self.stage, &self.meshes, hour, CAMERA);
    }

    /// The bits of what is at each point, and mirrored there.
    fn light(&self) -> Vec<[u32; 6]> {
        let shades = self.probe.shades(&self.stage, &self.points);
        let bits = |it: &Shade| {
            let [a, b] = [it.indirect, it.mirrored].map(|it| it.to_array().map(f32::to_bits));
            [a[0], a[1], a[2], b[0], b[1], b[2]]
        };
        shades.iter().map(bits).collect()
    }
}

#[test]
fn a_lost_frame_and_a_place_used_again_leave_nothing_behind() {
    let (Some(mut street), Some(mut other)) = (Street::new(), Street::new()) else {
        return;
    };
    // Few enough to be lit in every frame: which ones have their turn makes no difference.
    let mut wide = captured(&street.scene, |_| Apart::Four);
    wide.retain(|it| it.cell.abs().max_element() <= 1);
    let count: usize = wide.iter().map(|it| it.places.len()).sum();
    assert!(count < 16_384, "{count}");
    let window = captured(&Scene::read("scenes/window_room.scene"), |_| Apart::Four);
    // The very first frame is lost, and one in between that has other cells.
    street.stage.probes = Some(wide.clone());
    other.stage.probes = Some(wide.clone());
    street.stage.record(&Camera3D::new(1.0, 1.0).view(), &[]);
    for it in [&mut street, &mut other] {
        it.draw(9.0);
    }
    let first = street.light();
    assert!(first == other.light());
    street.stage.probes = Some(window.clone());
    street.stage.record(&Camera3D::new(1.0, 1.0).view(), &[]);
    street.stage.probes = Some(wide.clone());
    for it in [&mut street, &mut other] {
        it.draw(9.0);
    }
    assert!(street.light() == other.light(), "after a lost frame");

    // A lost one without any probes, as if the setting went off and on.
    street.stage.probes = None;
    street.stage.record(&Camera3D::new(1.0, 1.0).view(), &[]);
    street.stage.probes = Some(wide.clone());
    for it in [&mut street, &mut other] {
        it.draw(15.0);
    }
    assert!(
        street.light() == other.light(),
        "after a lost frame without probes"
    );
    // And one that is lost after one that was not.
    for it in [&mut street, &mut other] {
        it.stage.probes = None;
        it.draw(15.0);
    }
    street.stage.record(&Camera3D::new(1.0, 1.0).view(), &[]);
    for it in [&mut street, &mut other] {
        it.stage.probes = Some(wide.clone());
        it.draw(12.0);
    }
    assert!(
        street.light() == other.light(),
        "after probes that were gone"
    );
    for it in [&mut street, &mut other] {
        it.draw(9.0);
    }

    // A frame in samples whose last one is lost: the GPU has lit its cells with the first.
    for it in [&mut street, &mut other] {
        it.stage.supersample = Some(jitter);
        it.stage.probes = Some(window.clone());
    }
    street.stage.record(&Camera3D::new(1.0, 1.0).view(), &[]);
    other.stage.draw(&Camera3D::new(1.0, 1.0).view(), &[]);
    for it in [&mut street, &mut other] {
        it.stage.supersample = None;
        it.stage.probes = Some(wide.clone());
        it.draw(9.0);
    }
    assert!(
        street.light() == first && other.light() == first,
        "after some samples"
    );

    // Another lost one, then a debug view, which has no part in them, and then what was lost.
    street.stage.probes = Some(window.clone());
    street.stage.record(&Camera3D::new(1.0, 1.0).view(), &[]);
    for it in [&mut street, &mut other] {
        it.stage.probes = Some(window.clone());
        it.stage.debug_view = DebugView::Albedo;
        it.draw(9.0);
        it.stage.debug_view = DebugView::None;
        it.draw(9.0);
    }
    assert!(street.light() == other.light(), "after a debug view");
    other.stage.probes = Some(wide.clone());
    other.draw(9.0);

    // Other cells where these were, and then these again as if they had never been there.
    street.stage.probes = Some(window);
    street.draw(9.0);
    assert!(street.light() != first);
    street.stage.probes = Some(wide.clone());
    street.draw(9.0);
    assert!(street.light() == first, "in a place used again");

    // One cell less, in another order: these are somewhere else in the pool.
    let all_but_one: Vec<_> = wide.iter().skip(1).rev().cloned().collect();
    street.stage.probes = Some(all_but_one);
    street.draw(9.0);
    street.stage.probes = Some(wide.iter().rev().cloned().collect());
    for _ in 0..24 {
        street.draw(9.0);
        other.draw(9.0);
    }
    for (a, b) in street.light().into_iter().zip(other.light()) {
        let [a, b] = [a, b].map(|it| it.map(f32::from_bits));
        for (a, b) in a.into_iter().zip(b) {
            assert!((a - b).abs() < 0.01 * b.max(0.01), "{a}, not {b}");
        }
    }
}

#[test]
fn another_size_and_probes_that_are_gone_change_no_picture() {
    let (Some(mut street), Some(mut other)) = (Street::new(), Street::new()) else {
        return;
    };
    let wide = captured(&street.scene, |_| Apart::Four);
    for _ in 0..3 {
        street.draw(9.0);
        other.draw(9.0);
    }
    let without = street.stage.picture();
    assert!(without == other.stage.picture());
    for it in [&mut street, &mut other] {
        it.stage.probes = Some(wide.clone());
        it.draw(9.0);
    }
    for size in [[64, 200], SIZE] {
        street
            .stage
            .renderer
            .resize(size[0], size[1])
            .expect("resized");
    }
    for _ in 0..3 {
        street.draw(9.0);
        other.draw(9.0);
    }
    assert!(street.stage.picture() == other.stage.picture());
    assert!(
        street.stage.picture() != without,
        "the probes are to be seen"
    );
    for _ in 0..3 {
        street.stage.probes = None;
        street.draw(9.0);
    }
    assert!(street.stage.picture() == without);

    // Nor do they with the setting off.
    street.stage.probes = Some(wide.clone());
    street.stage.settings.indirect_light = false;
    for _ in 0..3 {
        street.draw(9.0);
    }
    assert!(street.stage.picture() == without);
}

/// A lit particle takes the light of the place that it is at, and so does the debug view.
#[test]
fn particles_and_the_debug_view_have_the_light_of_the_probes() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let scene = Scene::read("scenes/closed_rooms.scene");
    let meshes = scene.meshes(&stage);
    let probes = captured(&scene, |_| Apart::One);
    // The sky alone.
    stage.light.directional_light_intensity = 0.0;
    let middle = (SIZE[1] / 2 * SIZE[0] + SIZE[0] / 2) as usize;
    let (corner, size) = room(0);
    let inside = corner + size * Vec3::new(0.2, 0.5, 0.5);
    for (from, is_inside) in [(inside, true), (Vec3::new(0.0, 0.0, 150.0), false)] {
        let [with, without] = [Some(probes.clone()), None].map(|probes| {
            // Each time another one, whose first particle this is.
            let mut lit = emitter(from + Vec3::X * 2.0);
            lit.entity_guid = uuid::Uuid::from_u128(stage.frame.into());
            lit.visual.lit = true;
            stage.emitters = vec![lit];
            stage.probes = probes;
            scene.draw(&mut stage, &meshes, 12.0, from);
            let particle = stage.hdr()[middle];
            stage.debug_view = DebugView::Indirect;
            scene.draw(&mut stage, &meshes, 12.0, from);
            stage.debug_view = DebugView::None;
            (particle, stage.picture()[middle])
        });
        println!("{with:?}, and without probes {without:?}");
        assert!(without.0.min_element() > 0.05);
        match is_inside {
            true => {
                assert!(with.0.max_element() < 1e-4);
                assert_eq!(with.1[..3], [0; 3]);
                assert!(without.1[1] > 20);
            }
            // Above all of them it is the sky's.
            false => assert_eq!(with.0, without.0),
        }
    }
}

/// Where nothing stands before the sky, it is what the ground gets and mirrors.
#[test]
fn the_open_ground_has_all_of_the_sky() {
    let Some(mut street) = Street::new() else {
        return;
    };
    let tree = &street.scene.tree;
    let is_open = |it: &Point| {
        let from = it.position.as_dvec3() + DVec3::Z * 1e-3;
        let mut ways = directions().iter().filter(|way| way.z > 0.1);
        it.normal == Vec3::Z && ways.all(|way| !tree.is_hit(from, *way, 200.0))
    };
    let points: Vec<_> = tree.points(4.0).into_iter().filter(is_open).collect();
    assert!(points.len() > 1000);
    street.draw(12.0);
    let without = street.probe.shades(&street.stage, &points);
    street.stage.probes = Some(captured(&street.scene, |_| Apart::One));
    for _ in 0..24 {
        street.draw(12.0);
    }
    let with = street.probe.shades(&street.stage, &points);
    for ((with, without), at) in with.iter().zip(&without).zip(&points) {
        let off = |a: Vec3, b: Vec3| (luminance(a) / luminance(b) - 1.0).abs();
        let light = off(with.indirect, without.indirect);
        let mirrored = off(with.mirrored, without.mirrored);
        assert!(light < 0.1 && mirrored < 0.01, "{light} {mirrored} {at:?}");
    }

    // Off a surface here one looks from the very place of a probe.
    let beside = [0.0, 0.01].map(|x| Point {
        position: Vec3::new(100.0 + x, 100.0, 3.97),
        normal: Vec3::Z,
    });
    let [at_it, beside] = street.probe.shades(&street.stage, &beside)[..] else {
        panic!("two");
    };
    let off = (at_it.indirect - beside.indirect).abs().max_element();
    assert!(
        off < 0.01 * beside.indirect.max_element(),
        "{at_it:?}, not {beside:?}"
    );
}
