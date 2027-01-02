//! The light in the test scenes: what reaches their surfaces, and what the frame says of it.

use super::points::{Probe, Shade};
use super::{Stage, Thing, SIZE};
use crate::engine::assets::asset_source::AssetFiles;
use crate::engine::assets::model_loader::read_model;
use crate::engine::camera::Camera3D;
use crate::engine::ecs::components::{MeshRenderer, Sky};
use crate::engine::ecs::hierarchy::get_world_transform;
use crate::engine::ecs::{lights, sky, ComponentRegistry};
use crate::engine::rendering::rendering_3d::mesh::create_primitive;
use crate::engine::rendering::rendering_3d::{Atmosphere, DrawnSky, GpuMesh, SkyLight};
use crate::engine::scene::{read_scene_with, scene_serializer::spawn_scene};
use crate::engine::world::still::{self, Still};
use glam::Vec3;
use light_trace::{luminance, Light, Point, Sun, Tree};
use std::collections::BTreeMap;
use std::f32::consts::PI;
use std::sync::Arc;

/// Those of the gate of M20. The sun is up from 6 to 18.
pub const HOURS: [f32; 5] = [7.0, 9.0, 12.0, 15.0, 17.5];
/// From one of the closed rooms to the next one.
const ROOMS_APART: f32 = 200.0;
/// How far the first corner of each is off the whole metres, along every axis.
const OFF_THE_GRID: [f32; 3] = [0.0, 0.25, 0.5];

/// A scene of `tests/visual/project`.
pub struct Scene {
    world: hecs::World,
    files: AssetFiles,
    /// What stands still in it.
    pub still: Still,
    pub tree: Tree,
    sky: Sky,
    /// Before the air takes some of it.
    sun: Vec3,
    pub air: Arc<Atmosphere>,
}

impl Scene {
    pub fn read(path: &str) -> Self {
        let project = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../tests/visual/project/content"
        );
        let files = AssetFiles::in_folder(project);
        let registry = ComponentRegistry::engine();
        let file = files.read_bytes(path).expect("a scene");
        let read = &mut |path: &str| files.read_bytes(path);
        let file = read_scene_with(&registry, file, path, read).expect("readable");
        let mut world = hecs::World::new();
        spawn_scene(&registry, &mut world, file);
        let still = still::read(&files, path, &[], true).expect("readable");
        assert!(still.missing.is_empty(), "{:?}", still.missing);
        let sky = sky::sky(&world).expect("a sky");
        let sun = lights::sun(&world).expect("a sun");
        Self {
            world,
            files,
            tree: Tree::new(still.triangles.clone()),
            still,
            sky,
            sun: sun.color * sun.intensity,
            air: Arc::new(Atmosphere::new(&sky)),
        }
    }

    pub fn sky_at(&self, hour: f32) -> (Sky, SkyLight) {
        let sky = Sky { hour, ..self.sky };
        (sky, self.air.light(&sky, self.sun))
    }

    /// Calls it with all of the light at an hour, as the tracer takes it.
    fn lit<R>(&self, hour: f32, then: impl FnOnce(&Light) -> R) -> R {
        let (_, light) = self.sky_at(hour);
        then(&Light {
            sky: &|towards| self.air.onto_surfaces(&light, towards),
            sun: Some(Sun {
                to_it: light.path.to_sun,
                light: light.sun,
            }),
            lamps: &[],
        })
    }

    pub fn meshes(&self, stage: &Stage) -> BTreeMap<String, GpuMesh> {
        let mut meshes = BTreeMap::new();
        for (_, it) in self.world.query::<&MeshRenderer>().iter() {
            meshes.entry(it.mesh_path.clone()).or_insert_with(|| {
                if let Some((vertices, indices)) = create_primitive(&it.mesh_path) {
                    return stage.mesh(&vertices, &indices);
                }
                let model = read_model(&self.files, &it.mesh_path).expect("a model");
                stage.mesh(&model.meshes[0].vertices, &model.meshes[0].indices)
            });
        }
        meshes
    }

    /// Draws it with the light of an hour, as the game does.
    pub fn draw(
        &self,
        stage: &mut Stage,
        meshes: &BTreeMap<String, GpuMesh>,
        hour: f32,
        from: Vec3,
    ) {
        self.draw_towards(stage, meshes, hour, [from, from + Vec3::X]);
    }

    /// From a place to another one.
    pub fn draw_towards(
        &self,
        stage: &mut Stage,
        meshes: &BTreeMap<String, GpuMesh>,
        hour: f32,
        [from, to]: [Vec3; 2],
    ) {
        let (sky, light) = self.sky_at(hour);
        let sun = lights::sun(&self.world).expect("a sun");
        stage.light.directional_light_dir = (-light.path.to_sun).into();
        stage.light.directional_light_color = light.sun.into();
        stage.light.shadow_normal_offset = sun.shadow_normal_offset;
        stage.light.shadow_enabled = 1.0;
        stage.light.ambient_above = light.above.into();
        stage.light.ambient_below = light.below.into();
        stage.sky = Some(DrawnSky::new(self.air.clone(), &sky, self.sun));
        let mut renderers = self.world.query::<&MeshRenderer>();
        let things: Vec<Thing> = renderers
            .iter()
            .map(|(entity, it)| Thing {
                entity,
                mesh: &meshes[&it.mesh_path],
                model: get_world_transform(&self.world, entity),
                palette: &[],
            })
            .collect();
        let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
        camera.look_at(from, to);
        stage.draw(&camera.view(), &things);
    }
}

/// The corner of one of the closed rooms, inside, and its size.
pub fn room(number: usize) -> (Vec3, Vec3) {
    let off = Vec3::splat(OFF_THE_GRID[number]);
    let corner = Vec3::new(ROOMS_APART * number as f32 - 2.0, -2.0, 0.0);
    (corner + off, Vec3::new(4.0, 4.0, 3.0))
}

/// One for every 5 x 5 cm of its walls, its floor and its ceiling, and along its corners one
/// for every 5 cm, a centimetre beside them.
pub fn points_in_room(number: usize) -> Vec<Point> {
    let (corner, size) = room(number);
    let mut points = Vec::new();
    for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let along = |axis: usize| {
            let count = (size[axis] / 0.05).round() as usize;
            (0..count).map(|i| (i as f32 + 0.5) * 0.05)
        };
        let close = |axis: usize| [0.01, size[axis] - 0.01];
        let mut places: Vec<(f32, f32)> = along(u)
            .flat_map(|at_u| along(v).map(move |at_v| (at_u, at_v)))
            .collect();
        places.extend(along(u).flat_map(|at_u| close(v).map(|at_v| (at_u, at_v))));
        places.extend(along(v).flat_map(|at_v| close(u).map(|at_u| (at_u, at_v))));
        for side in [0.0, 1.0] {
            let mut normal = Vec3::ZERO;
            normal[axis] = 1.0 - side * 2.0;
            points.extend(places.iter().map(|(at_u, at_v)| {
                let mut position = corner;
                position[axis] += size[axis] * side;
                position[u] += at_u;
                position[v] += at_v;
                Point { position, normal }
            }));
        }
    }
    points
}

pub fn mean(values: &[Vec3]) -> f32 {
    values.iter().map(|it| luminance(*it)).sum::<f32>() / values.len() as f32
}

#[test]
fn a_frame_without_a_sky_gives_its_two_colors_at_any_point() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let probe = Probe::new(&stage);
    let scene = Scene::read("scenes/window_room.scene");
    let meshes = scene.meshes(&stage);
    let normals = [
        Vec3::Z,
        -Vec3::Z,
        Vec3::X,
        -Vec3::Y,
        Vec3::new(0.48, 0.64, 0.6),
    ];
    let points = normals.map(|normal| Point {
        position: Vec3::new(0.3, 0.2, 1.1),
        normal,
    });
    for hour in HOURS {
        scene.draw(&mut stage, &meshes, hour, Vec3::new(0.0, 0.0, 1.6));
        stage.sky = None;
        let camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
        stage.draw(&camera.view(), &[]);
        let (_, light) = scene.sky_at(hour);
        for (shade, point) in probe.shades(&stage, &points).iter().zip(&points) {
            let expected = light.below.lerp(light.above, point.normal.z * 0.5 + 0.5);
            let off = (shade.indirect - expected).abs().max_element();
            assert!(off < 1e-5, "{hour} {point:?}: {shade:?}, not {expected}");
        }
    }
}

/// What the tracer gets from the sky is, over all directions, what the two colors are made of.
#[test]
fn the_sky_sends_what_the_two_colors_say() {
    let scene = Scene::read("scenes/window_room.scene");
    let nothing = Tree::new(Vec::new());
    for hour in HOURS.into_iter().chain([0.0]) {
        let (_, light) = scene.sky_at(hour);
        for (normal, expected) in [(Vec3::Z, light.above), (-Vec3::Z, light.below)] {
            let position = Vec3::ZERO;
            let point = Point { position, normal };
            let found = scene.lit(hour, |light| nothing.indirect(light, &point, 4096, 1));
            let off = (found / expected - 1.0).abs().max_element();
            assert!(off < 0.03, "{hour} {normal}: {found}, not {expected}");
        }
    }
}

#[test]
fn no_light_gets_into_a_closed_room_and_through_a_window_some_does() {
    let scene = Scene::read("scenes/closed_rooms.scene");
    for number in 0..3 {
        let points: Vec<_> = points_in_room(number).into_iter().step_by(23).collect();
        for hour in [7.0, 12.0] {
            scene.lit(hour, |light| {
                for (i, point) in (0..).zip(&points) {
                    let all =
                        scene.tree.direct(light, point) + scene.tree.indirect(light, point, 16, i);
                    assert_eq!(all, Vec3::ZERO, "room {number} at {hour}: {point:?}");
                }
            });
        }
    }

    let scene = Scene::read("scenes/window_room.scene");
    let inside = |at: Vec3| at.x.abs() < 2.51 && at.y.abs() < 2.51 && (-0.01..3.01).contains(&at.z);
    let points = scene.tree.points(0.5);
    let (inside, outside): (Vec<_>, Vec<_>) = points
        .into_iter()
        .filter(|it| it.position.abs().max_element() < 4.0)
        .partition(|it| inside(it.position));
    assert!(
        inside.len() > 300 && outside.len() > 300,
        "{}",
        inside.len()
    );
    for hour in HOURS {
        let [inside, outside] = [&inside, &outside].map(|points| {
            let found = scene.lit(hour, |light| {
                scene.tree.reference(light, points, 0.05, 4096)
            });
            assert!(found.indirect.iter().all(|it| luminance(*it) > 0.0));
            mean(&found.indirect)
        });
        println!("{hour}: {inside} inside and {outside} outside");
        assert!((0.005..0.5).contains(&(inside / outside)), "{hour}");
    }
}

/// As the gate asks: twice the samples change no point by more than 1% of the mean.
#[test]
fn the_reference_converges_outdoors() {
    let scene = Scene::read("scenes/houses.scene");
    // The houses, the rocks and the hill, and the ground between them.
    let is_near = |it: &Point| {
        let at = it.position;
        (-20.0..48.0).contains(&at.x) && (-20.0..34.0).contains(&at.y) && at.z > -0.1
    };
    let points: Vec<_> = scene.tree.points(4.0).into_iter().filter(is_near).collect();
    let count = |is_it: &dyn Fn(&Point) -> bool| points.iter().filter(|it| is_it(it)).count();
    let hill = count(&|it| it.position.x > 17.0 && it.position.z > 0.01);
    let walls = count(&|it| it.normal.z.abs() < 0.01);
    let roofs = count(&|it| (0.5..0.9).contains(&it.normal.z) && it.position.z > 2.5);
    println!(
        "of {} points {hill} on the hill, {walls} on walls, {roofs} on roofs",
        points.len()
    );
    assert!(hill > 20 && walls > 15 && roofs > 5);
    for hour in HOURS {
        let start = std::time::Instant::now();
        let found = scene.lit(hour, |light| {
            scene.tree.reference(light, &points, 0.01, 1 << 17)
        });
        println!(
            "{hour}: {} samples, {} off, {} in the mean, {:.1} s",
            found.samples,
            found.change,
            mean(&found.indirect),
            start.elapsed().as_secs_f32()
        );
        assert!(found.change <= 0.01, "{hour}");
    }
}

/// What the sun's own shadow lets through a wall of 20 cm. It is there today and M20 changes
/// nothing of it, so it is written down (`docs/KNOWLEDGE.md`) and not held.
#[test]
fn what_the_suns_shadow_lets_into_the_closed_rooms() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let probe = Probe::new(&stage);
    let scene = Scene::read("scenes/closed_rooms.scene");
    let meshes = scene.meshes(&stage);
    let rooms = [0, 1, 2].map(points_in_room);
    println!("hour, room, camera: mean and most, in % of the light on open ground");
    for hour in HOURS {
        let (_, light) = scene.sky_at(hour);
        let to_sun = light.path.to_sun;
        let on_ground = luminance(light.sun * to_sun.z / PI + light.above);
        for (number, points) in rooms.iter().enumerate() {
            let (corner, size) = room(number);
            let middle = corner + size / 2.0;
            for away in [0.0, 30.0, 100.0] {
                let from = middle + Vec3::new(0.8, 0.6, 0.0) * away;
                scene.draw(&mut stage, &meshes, hour, from);
                let let_in = |(shade, point): (&Shade, &Point)| {
                    let facing = point.normal.dot(to_sun).max(0.0);
                    luminance(light.sun * shade.sun * facing / PI) / on_ground * 100.0
                };
                let shades = probe.shades(&stage, points);
                let shares: Vec<f32> = shades.iter().zip(points).map(let_in).collect();
                let mean = shares.iter().sum::<f32>() / shares.len() as f32;
                let most = shares.iter().copied().fold(0.0, f32::max);
                println!(
                    "{hour}, {}, {away} m: {mean:.2} {most:.1}",
                    OFF_THE_GRID[number]
                );
                assert!(mean.is_finite());
            }
        }
    }
}
