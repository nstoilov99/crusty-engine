//! Houses in the middle of the world, for a light that has to find its way around and into them.

use crate::project::{entity, text, File};
use crate::props::model;
use crate::random;
use game_shared::collision::heights::ground_under;
use game_shared::props::Prop;
use game_shared::world_grid::CHUNK_SIZE;
use glam::{IVec2, Quat, Vec2, Vec3};
use rust_engine::engine::assets::mesh_import::{mesh_binary_bytes, MaterialDefinition};
use rust_engine::engine::assets::model_loader::Model;
use rust_engine::engine::ecs::components::{MeshRenderer, Transform};
use rust_engine::engine::physics::StaticCollision;
use rust_engine::engine::rendering::rendering_3d::Vertex3D;
use rust_engine::engine::scene::EntityData;

/// The world has to be this large to hold it, in cells along each side.
pub const LEAST_CELLS: i32 = 16;
/// Cells on each side of the one at the origin that have houses.
const REACH: i32 = 4;
/// A cell has room for a square of so many along each side, and some of them stay empty.
const ROW: i32 = 4;
const EMPTY: i32 = 3;
/// Of a house, along each side. It can be turned any way and stays in its place.
const SIDE: f32 = 10.0;
const WALL: f32 = 0.2;
const STOREY: f32 = 3.0;
/// From the floor down, for ground that falls by 45 degrees from one corner to the other.
const FOUNDATION: f32 = 14.5;

const MESHES: usize = 4;
/// What the houses are painted with.
const COLORS: [(&str, [f32; 3]); 4] = [
    ("plaster", [0.8, 0.8, 0.78]),
    ("ochre", [0.72, 0.42, 0.12]),
    ("brick", [0.5, 0.12, 0.08]),
    ("slate", [0.16, 0.2, 0.26]),
];

/// One of the houses. Its place is the middle of its floor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct House {
    pub place: Vec3,
    pub turn: Quat,
    pub mesh: usize,
    pub color: usize,
}

/// On the ground that `height` gives.
pub fn houses(height: fn(IVec2) -> f32) -> Vec<House> {
    let side = REACH * 2 + 1;
    let cells = (0..side * side).map(|i| IVec2::new(i % side, i / side) - REACH);
    let places = cells.flat_map(|cell| {
        let first = (random(cell.x, cell.y, 200) >> 8) as i32;
        let is_empty = move |i: i32| (0..EMPTY).any(|n| (first + n * 5) % (ROW * ROW) == i);
        let places = (0..ROW * ROW).filter(move |i| !is_empty(*i));
        places.map(move |i| cell * ROW + IVec2::new(i % ROW, i / ROW))
    });
    places.map(|place| house(place, height)).collect()
}

/// `at` is a place of `CHUNK_SIZE / ROW` metres along each side.
fn house(at: IVec2, height: fn(IVec2) -> f32) -> House {
    let chance = |what: u32| random(at.x, at.y, 210 + what) >> 8;
    let part = |what: u32| chance(what) as f32 / (1 << 24) as f32 - 0.5;
    let room = CHUNK_SIZE / ROW as f32;
    let spare = room - SIDE * std::f32::consts::SQRT_2;
    let middle = (at.as_vec2() + 0.5) * room + Vec2::new(part(0), part(1)) * spare;
    // Without a sine, which systems round differently.
    let turn = Quat::from_xyzw(0.0, 0.0, part(2), part(3) + 1e-3).normalize();
    let ground = (0..121).filter_map(|i| {
        let within = Vec2::new((i % 11) as f32, (i / 11) as f32) - SIDE / 2.0;
        let under = middle + (turn * within.extend(0.0)).truncate();
        ground_under(under, |at| Some(height(at)))
    });
    House {
        // A little over the highest ground between two of these places too.
        place: middle.extend(ground.fold(f32::MIN, f32::max) + 0.05),
        turn,
        mesh: chance(4) as usize % MESHES,
        color: chance(5) as usize % COLORS.len(),
    }
}

/// Whether a prop may stand where it is, which is not in a house.
pub fn is_free(houses: &[House], prop: &Prop) -> bool {
    // The foot of a rock is not quite in its middle.
    let far = SIDE * std::f32::consts::FRAC_1_SQRT_2 + prop.size * 0.6;
    let place = prop.place.truncate();
    let is_far = |house: &House| house.place.truncate().distance_squared(place) > far * far;
    houses.iter().all(is_far)
}

/// `first` is the number of the first one among the scene's entities.
pub fn entities(houses: &[House], first: i32) -> impl Iterator<Item = EntityData> + '_ {
    houses.iter().zip(first..).map(move |(house, number)| {
        let drawn = MeshRenderer {
            mesh_path: mesh_path(house.mesh),
            material_paths: vec![material_path(house.color)],
            ..Default::default()
        };
        entity(&format!("House {}", number - first + 1), number)
            .with(&Transform::new(house.place).with_rotation(house.turn))
            .with(&drawn)
            .with(&StaticCollision)
    })
}

/// The meshes and the materials, in `content/`.
pub fn files() -> Result<Vec<File>, String> {
    let mut files = Vec::new();
    for kind in 0..MESHES {
        files.push((mesh_path(kind), mesh_binary_bytes(&mesh(kind))));
    }
    for (color, (name, [r, g, b])) in COLORS.into_iter().enumerate() {
        let material = MaterialDefinition {
            name: name.into(),
            base_color_factor: [r, g, b, 1.0],
            metallic_factor: 0.0,
            roughness_factor: 0.9,
            emissive_factor: [0.0; 3],
            albedo_texture: String::new(),
            normal_texture: String::new(),
            metallic_roughness_texture: String::new(),
            ao_texture: String::new(),
        };
        files.push((material_path(color), text(&material)?));
    }
    Ok(files)
}

fn mesh_path(kind: usize) -> String {
    format!("models/house_{kind}.mesh")
}

fn material_path(color: usize) -> String {
    format!("materials/{}.material", COLORS[color].0)
}

/// Two storeys with a hole for the stairs between them, a flat roof, a door and windows. The
/// walls between the rooms and the number of windows differ.
fn mesh(kind: usize) -> Model {
    let mut boxes = Boxes::default();
    let half = SIDE / 2.0;
    let inner = half - WALL;
    boxes.add([-half, -half, -FOUNDATION], [half, half, 0.0]);
    let window = |from: f32| {
        let high = |floor: f32| [floor + 1.0, floor + 2.2];
        (from, from + 1.4, vec![high(0.0), high(STOREY)])
    };
    let door = (-0.6, 0.6, vec![[0.0, 2.2], [STOREY + 1.0, STOREY + 2.2]]);
    let two = || vec![window(-3.2), window(1.8)];
    let one = || vec![window(-0.7)];
    // Along X at the low and the high Y, then along Y between those two.
    let sides = match kind {
        0 => [vec![door], two(), one(), one()],
        1 => [vec![window(-3.6), door, window(2.2)], one(), two(), vec![]],
        2 => [vec![door], vec![], two(), two()],
        _ => [vec![window(-3.6), door], two(), vec![], one()],
    };
    let high = STOREY * 2.0 - WALL;
    for (side, holes) in sides.into_iter().enumerate() {
        let across = match side % 2 {
            0 => [-half, -inner],
            _ => [inner, half],
        };
        let along_x = side < 2;
        let reach = if along_x { half } else { inner };
        boxes.add_wall(along_x, reach, across, high, &holes);
    }
    // A wall through the middle with a way through, above and below the floor between them.
    let way = vec![(1.0, 2.0, vec![[0.0, 2.2], [STOREY, STOREY + 2.2]])];
    boxes.add_wall(kind.is_multiple_of(2), inner, [0.0, WALL], high, &way);
    let (low, top) = (STOREY - WALL, STOREY);
    // That floor, but where the stairs go. It lies within the wall through the middle too.
    boxes.add([-inner, -inner, low], [inner, 2.0, top]);
    boxes.add([-inner, 2.0, low], [2.0, inner, top]);
    boxes.add([-half, -half, high], [half, half, STOREY * 2.0]);
    model(mesh_path(kind), "house", boxes.vertices, boxes.indices)
}

/// A part of a wall with holes over each other: from where to where along the wall, and how high
/// each hole begins and ends.
type Column = (f32, f32, Vec<[f32; 2]>);

#[derive(Default)]
struct Boxes {
    vertices: Vec<Vertex3D>,
    indices: Vec<u32>,
}

impl Boxes {
    /// From the floor up to `high`, as long as `reach` to both sides of the middle.
    fn add_wall(
        &mut self,
        along_x: bool,
        reach: f32,
        across: [f32; 2],
        high: f32,
        holes: &[Column],
    ) {
        let mut add = |from: f32, to: f32, low: f32, high: f32| match along_x {
            true => self.add([from, across[0], low], [to, across[1], high]),
            false => self.add([across[0], from, low], [across[1], to, high]),
        };
        let mut done = -reach;
        for (from, to, holes) in holes {
            add(done, *from, 0.0, high);
            let mut low = 0.0;
            for [begins, ends] in holes {
                if *begins > low {
                    add(*from, *to, low, *begins);
                }
                low = *ends;
            }
            add(*from, *to, low, high);
            done = *to;
        }
        add(done, reach, 0.0, high);
    }

    fn add(&mut self, low: [f32; 3], high: [f32; 3]) {
        for axis in 0..3 {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            for (at, sign) in [(low[axis], -1.0), (high[axis], 1.0)] {
                let first = self.vertices.len() as u32;
                for corner in 0..4 {
                    let mut position = [at; 3];
                    position[u] = if corner % 2 == 0 { low[u] } else { high[u] };
                    position[v] = if corner / 2 == 0 { low[v] } else { high[v] };
                    let (mut normal, mut tangent) = ([0.0; 3], [0.0, 0.0, 0.0, -sign]);
                    normal[axis] = sign;
                    tangent[u] = 1.0;
                    self.vertices.push(Vertex3D {
                        position,
                        normal,
                        uv: [position[u], position[v]],
                        tangent,
                        ..Default::default()
                    });
                }
                // The front of a triangle turns the other way than the axes do.
                let corners = match sign > 0.0 {
                    true => [0, 2, 1, 1, 2, 3],
                    false => [0, 1, 2, 1, 3, 2],
                };
                self.indices.extend(corners.map(|corner| first + corner));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::height::height;
    use crate::project::{files as world, Change, SCENE};
    use crate::props::in_cell;
    use game_shared::world_grid::chunk_coord;
    use light_trace::{Light, Point, Tree};
    use std::collections::{BTreeMap, HashMap};

    /// How far a place is from the square that a house stands on.
    fn far(house: &House, place: Vec3) -> f32 {
        let within = house.turn.inverse() * (place - house.place);
        let over = within.truncate().abs() - SIDE / 2.0;
        over.max(Vec2::ZERO).length()
    }

    #[test]
    fn thirteen_houses_stand_apart_in_each_of_the_middle_cells() {
        let houses = houses(height);
        assert_eq!(houses.len(), 1_053);
        let mut cells = HashMap::new();
        let (mut meshes, mut colors) = ([0; MESHES], [0; COLORS.len()]);
        for (i, house) in houses.iter().enumerate() {
            let cell = chunk_coord(house.place);
            assert!(cell.abs().max_element() <= REACH);
            *cells.entry(cell).or_insert(0) += 1;
            (meshes[house.mesh], colors[house.color]) =
                (meshes[house.mesh] + 1, colors[house.color] + 1);
            // All of its foot is in the ground, and no ground is in its rooms.
            for i in 0..41 * 41 {
                let within = Vec2::new((i % 41) as f32, (i / 41) as f32) * 0.25 - SIDE / 2.0;
                let place = house.place + house.turn * within.extend(0.0);
                let ground = ground_under(place.truncate(), |at| Some(height(at)));
                let under = place.z - ground.expect("in the world");
                assert!(under > 0.0 && under < FOUNDATION, "{house:?}: {under}");
            }
            for other in &houses[i + 1..] {
                let apart = house.place.truncate().distance(other.place.truncate());
                // Corner to corner is the worst that can be.
                assert!(apart > SIDE * std::f32::consts::SQRT_2);
            }
        }
        assert_eq!(cells.len(), 81);
        assert!(cells.values().all(|count| *count == 13));
        assert!(meshes.iter().chain(&colors).all(|count| *count > 200));
    }

    #[test]
    fn no_rock_is_in_a_house() {
        let houses = houses(height);
        let side = (REACH + 1) * 2 + 1;
        let cells = (0..side * side).map(|i| IVec2::new(i % side, i / side) - REACH - 1);
        let rocks: Vec<_> = cells.flat_map(|cell| in_cell(cell, height)).collect();
        let free: Vec<_> = rocks.iter().filter(|it| is_free(&houses, it)).collect();
        assert!(free.len() > 1_000 && free.len() < rocks.len());
        let meshes = crate::props::meshes();
        for rock in free {
            let close = |house: &&House| house.place.distance(rock.place) < 40.0;
            for house in houses.iter().filter(close) {
                for vertex in &meshes[rock.kind as usize].meshes[0].vertices {
                    let place = rock.matrix().transform_point3(vertex.position.into());
                    assert!(far(house, place) > 0.0, "{rock:?} in {house:?}");
                }
            }
        }
    }

    /// Each box is closed and its fronts look out, so no light gets into a wall.
    #[test]
    fn the_houses_have_a_way_in_and_walls_of_twenty_centimetres() {
        for kind in 0..MESHES {
            let model = mesh(kind);
            let mesh = &model.meshes[0];
            let at = |i: u32| Vec3::from(mesh.vertices[i as usize].position);
            let triangles = mesh.indices.as_chunks::<3>().0;
            let triangles = triangles.iter().map(|corners| light_trace::Triangle {
                corners: corners.map(at),
                color: Vec3::ZERO,
            });
            let tree = Tree::new(triangles.collect());
            let sky = Light {
                sky: &|_| Vec3::ONE,
                sun: None,
                lamps: &[],
            };
            // From the sky alone, through a door or a window.
            let light = |place: Vec3| {
                let point = Point {
                    position: place,
                    normal: Vec3::Z,
                };
                tree.indirect(&sky, &point, 4096, 1).x
            };
            for (x, y) in [(-3.0, -3.0), (3.0, 3.0), (-3.0, 3.0), (3.0, -3.0)] {
                for floor in [0.01, STOREY + 0.01] {
                    let found = light(Vec3::new(x, y, floor));
                    assert!((0.0..0.3).contains(&found), "{kind}: {found}");
                }
            }
            assert!(
                light(Vec3::new(0.0, -4.7, 0.01)) > 0.01,
                "{kind} has no door"
            );
            let solid = light(Vec3::new(-4.9, -4.9, 1.0));
            assert_eq!(solid, 0.0, "{kind}: in the corner of its walls");
            let size = mesh.aabb_max - mesh.aabb_min;
            assert!((size - Vec3::new(10.0, 10.0, 20.5)).abs().max_element() < 1e-4);
        }
    }

    #[test]
    fn the_village_is_the_same_world_with_houses() {
        let village = Change {
            village: true,
            ..Default::default()
        };
        assert!(world(8, village).is_err());
        let plain: BTreeMap<_, _> = world(16, Change::default()).expect("all made").collect();
        let files: BTreeMap<_, _> = world(16, village).expect("all made").collect();
        assert_eq!(files.len(), plain.len() + MESHES + COLORS.len());
        let changed = plain.iter().filter(|(path, bytes)| files[*path] != **bytes);
        for (path, _) in changed {
            let is_known = [".scene", ".world.ron", ".props"]
                .iter()
                .any(|end| path.ends_with(end));
            assert!(is_known, "{path}");
        }
        let scene = std::str::from_utf8(&files[&format!("content/{SCENE}")]).expect("text");
        assert_eq!(scene.matches("StaticCollision").count(), 1_053);
        assert!(!scene.contains('\r'));
    }

    /// `benchmarks/village.camera.ron`: 320 m along a street near the origin in 16 s, 2.5 m over
    /// the ground. No house reaches into a street, however it is turned.
    #[test]
    fn the_camera_path_of_the_bench_goes_along_a_street() {
        // No rock lies in this one.
        const STREET: f32 = 16.0;
        let over_ground = |x: f32| {
            let ground = ground_under(Vec2::new(x, STREET), |at| Some(height(at)));
            Vec3::new(x, STREET, ground.expect("in the world") + 2.5)
        };
        let mut made = String::from(
            "// Along a street of the village, 2.5 m over the ground and at 20 m/s. Made by a test\n\
             // of tools/big_world/src/village.rs. Z-up, seconds of the run.\n(keys: [\n",
        );
        for i in 0..=40 {
            let x = i as f32 * 8.0 - 160.0;
            let [from, to] = [over_ground(x), over_ground(x + 24.0)].map(|at| {
                let Vec3 { x, y, z } = at;
                format!("({x:.1}, {y:.1}, {z:.2})")
            });
            let at = i as f32 * 0.4;
            made += &format!("    (at: {at:.1}, from: {from}, to: {to}),\n");
        }
        made += "])\n";
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../benchmarks/village.camera.ron"
        );
        let file = std::fs::read_to_string(path).unwrap_or_default();
        assert_eq!(file.replace('\r', ""), made);

        let houses = houses(height);
        let rocks = (-4..4).flat_map(|x| (-4..=4).map(move |y| IVec2::new(x, y)));
        let rocks = rocks.flat_map(|cell| in_cell(cell, height));
        let rocks: Vec<_> = rocks.filter(|it| is_free(&houses, it)).collect();
        for x in -160..=160 {
            let camera = over_ground(x as f32);
            assert!(houses.iter().all(|house| far(house, camera) > 0.0), "{x}");
            let clear = |it: &Prop| it.place.distance(camera) > it.size * 0.6 + 0.1;
            assert!(rocks.iter().all(clear), "{x}");
        }
    }
}
