//! `--bench-world <n>`: fill the scene with `n` static boxes, for a frame
//! that costs the CPU something. `--offset <x>,<y>`: move the whole scene.
//!
//! The world is the same on every system and in every build: later renderers
//! are measured against this one's numbers. So there is no `sin` or `cos` in
//! here, whose last bit is the platform's, and a test pins the result. Do not
//! change it before M14 is closed (docs/roadmap/ROADMAP.md).

use glam::{Quat, Vec2, Vec3};
use rust_engine::assets::AssetManager;
use rust_engine::engine::ecs::components::{MeshRenderer, Transform};
use rust_engine::engine::ecs::hierarchy::Parent;
use rust_engine::engine::rendering::rendering_3d::Vertex3D;
use rust_engine::engine::utils::run_seed::splitmix64;
use std::f32::consts::FRAC_1_SQRT_2;

const MESHES: u64 = 50;
const MATERIALS: u64 = 20;

/// Metres between two instances. No box is wider than 2.5 m and none is
/// moved by more than 0.5 m, so they never touch, and no two surfaces fight
/// over a pixel.
const CELL: f32 = 4.0;

/// Quarter turns around Z, exact enough to be the same everywhere.
const TURNS: [Quat; 4] = [
    Quat::IDENTITY,
    Quat::from_xyzw(0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    Quat::from_xyzw(0.0, 0.0, 1.0, 0.0),
    Quat::from_xyzw(0.0, 0.0, -FRAC_1_SQRT_2, FRAC_1_SQRT_2),
];

/// The numbers of one seed, in order.
struct Random(u64);

impl Random {
    fn new(seed: u64) -> Self {
        Self(splitmix64(seed))
    }

    /// 0 to `n` - 1.
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(1);
        splitmix64(self.0) % n
    }

    /// `from`, or up to `steps` sixteenths above it.
    fn sixteenths(&mut self, from: f32, steps: u64) -> f32 {
        from + self.below(steps + 1) as f32 / 16.0
    }
}

fn mesh_path(mesh: u64) -> String {
    format!("bench/{mesh:02}")
}

/// Upload the meshes and spawn `n` instances of them.
pub fn spawn(
    world: &mut hecs::World,
    assets: &AssetManager,
    n: usize,
    seed: u64,
) -> Result<(), Box<dyn std::error::Error>> {
    for mesh in 0..MESHES {
        let (vertices, indices) = build_mesh(mesh);
        assets.upload_procedural_mesh_named(&vertices, &indices, Some(&mesh_path(mesh)))?;
    }
    spawn_instances(world, n, seed);
    println!("bench: {n} instances of {MESHES} meshes and {MATERIALS} materials");
    Ok(())
}

/// A square field of boxes around the origin, standing on z = 0. Each one's
/// mesh, material, turn, size and place are drawn on their own, so nearly
/// every pair of a mesh and a material occurs.
fn spawn_instances(world: &mut hecs::World, n: usize, seed: u64) {
    let mut random = Random::new(seed);
    let side = (n as f32).sqrt().ceil() as usize;
    let first = (side as f32 - 1.0) * -0.5 * CELL;
    for i in 0..n {
        let mesh = random.below(MESHES);
        let material = random.below(MATERIALS);
        let turn = TURNS[random.below(4) as usize];
        let scale = random.sixteenths(0.5, 12);
        let position = Vec3::new(
            first + (i % side) as f32 * CELL + random.sixteenths(-0.5, 16),
            first + (i / side) as f32 * CELL + random.sixteenths(-0.5, 16),
            half_size(mesh).y * scale,
        );
        world.spawn((
            Transform::new(position)
                .with_rotation(turn)
                .with_scale(Vec3::splat(scale)),
            MeshRenderer {
                mesh_path: mesh_path(mesh),
                material_paths: vec![format!("scenes/bench/{material:02}.material")],
                ..Default::default()
            },
        ));
    }
}

/// Half a box's size in metres, in the axes of a mesh (Y is up).
fn half_size(mesh: u64) -> Vec3 {
    let mut random = Random::new(mesh);
    let mut side = || random.sixteenths(0.25, 12);
    Vec3::new(side(), side(), side())
}

/// A box of 12 to 192 triangles, 36 on average.
fn build_mesh(mesh: u64) -> (Vec<Vertex3D>, Vec<u32>) {
    let half = half_size(mesh);
    // Squares along the edge of a face, two triangles each.
    let squares: u32 = match mesh {
        0..30 => 1,
        30..44 => 2,
        44..48 => 3,
        _ => 4,
    };
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for (normal, tangent) in [
        (Vec3::Z, Vec3::X),
        (Vec3::NEG_Z, Vec3::NEG_X),
        (Vec3::X, Vec3::NEG_Z),
        (Vec3::NEG_X, Vec3::Z),
        (Vec3::Y, Vec3::X),
        (Vec3::NEG_Y, Vec3::X),
    ] {
        let up = normal.cross(tangent);
        let first = vertices.len() as u32;
        for row in 0..=squares {
            for column in 0..=squares {
                let (u, v) = (
                    column as f32 / squares as f32,
                    1.0 - row as f32 / squares as f32,
                );
                let corner = normal + tangent * (2.0 * u - 1.0) + up * (1.0 - 2.0 * v);
                vertices.push(Vertex3D {
                    position: (corner * half).to_array(),
                    normal: normal.to_array(),
                    uv: [u, v],
                    tangent: tangent.extend(1.0).to_array(),
                    ..Default::default()
                });
            }
        }
        for square in 0..squares * squares {
            let a = first + square / squares * (squares + 1) + square % squares;
            let above = a + squares + 1;
            indices.extend([a, a + 1, above + 1, above + 1, above, a]);
        }
    }
    (vertices, indices)
}

/// Move everything that stands on its own; what hangs on it follows.
pub fn offset(world: &mut hecs::World, by: Vec2) {
    for (_, transform) in world.query_mut::<&mut Transform>().without::<&Parent>() {
        transform.position += by.extend(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera_path::CameraPath;
    use rust_engine::engine::adapters::render_adapter::position_to_render;
    use rust_engine::engine::camera::Camera3D;
    use rust_engine::engine::ecs::hierarchy::TransformCache;
    use rust_engine::engine::math::{Aabb, Frustum};
    use std::collections::{HashMap, HashSet};

    fn world(n: usize) -> hecs::World {
        let mut world = hecs::World::new();
        spawn_instances(&mut world, n, 0);
        world
    }

    const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

    fn fnv1a(hash: &mut u64, bytes: &[u8]) {
        for byte in bytes {
            *hash = (*hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3);
        }
    }

    /// If this or the next test fails, the numbers of the old renderer are
    /// not comparable with the new ones any more (see the top of this file).
    #[test]
    fn the_files_are_those_the_old_renderer_was_measured_with() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
        let mut files: Vec<_> = std::fs::read_dir(format!("{root}/content/scenes/bench"))
            .expect("the folder")
            .map(|entry| entry.expect("an entry").path())
            .filter(|path| {
                ["scene", "material", "png"]
                    .iter()
                    .any(|e| path.extension() == Some(e.as_ref()))
            })
            .collect();
        files.extend(
            ["10k", "100k"].map(|n| format!("{root}/benchmarks/bench_{n}.camera.ron").into()),
        );
        files.sort_by_key(|path| path.file_name().map(ToOwned::to_owned));
        assert_eq!(files.len(), 43);
        let mut hash = FNV_START;
        for file in files {
            // Git writes other line ends on Windows.
            let mut bytes = std::fs::read(&file).expect("reads");
            bytes.retain(|byte| *byte != b'\r');
            fnv1a(&mut hash, &bytes);
        }
        assert_eq!(hash, 0xb35d_0c53_9e9c_cd3f, "{hash:#x}");
    }

    #[test]
    fn the_world_is_the_one_the_old_renderer_was_measured_with() {
        let mut hash = FNV_START;
        let mut add = |bytes: &[u8]| fnv1a(&mut hash, bytes);
        for mesh in 0..MESHES {
            let (vertices, indices) = build_mesh(mesh);
            for v in vertices {
                let numbers = [&v.position[..], &v.normal, &v.uv, &v.tangent].concat();
                numbers.iter().for_each(|x| add(&x.to_bits().to_le_bytes()));
            }
            indices.iter().for_each(|i| add(&i.to_le_bytes()));
        }
        for (_, (t, m)) in world(10_000).query_mut::<(&Transform, &MeshRenderer)>() {
            add(m.mesh_path.as_bytes());
            add(m.material_paths[0].as_bytes());
            let numbers = [&t.position.to_array()[..], &t.scale.to_array()].concat();
            numbers.iter().for_each(|x| add(&x.to_bits().to_le_bytes()));
            let turn = t.rotation.to_array();
            turn.iter().for_each(|x| add(&x.to_bits().to_le_bytes()));
        }
        assert_eq!(hash, 0xf539_b0ec_d8c3_e881, "{hash:#x}");
    }

    #[test]
    fn meshes_are_closed_boxes_with_few_triangles() {
        let mut triangles = 0;
        for mesh in 0..MESHES {
            let (vertices, indices) = build_mesh(mesh);
            triangles += indices.len() / 3;
            for corners in indices.as_chunks::<3>().0 {
                let at = |i: usize| Vec3::from(vertices[corners[i] as usize].position);
                let normal = Vec3::from(vertices[corners[0] as usize].normal);
                let facing = (at(1) - at(0)).cross(at(2) - at(0));
                assert!(facing.dot(normal) > 0.0, "mesh {mesh} faces inwards");
            }
        }
        assert_eq!(triangles as u64 / MESHES, 36);
    }

    #[test]
    fn no_two_boxes_touch_and_every_pair_occurs() {
        let mut pairs = HashSet::new();
        let mut boxes = Vec::new();
        for (_, (t, m)) in world(10_000).query_mut::<(&Transform, &MeshRenderer)>() {
            pairs.insert((m.mesh_path.clone(), m.material_paths[0].clone()));
            let mesh = m.mesh_path["bench/".len()..].parse().expect("a number");
            // As wide as its longer side, whichever way it is turned.
            let half = half_size(mesh).x.max(half_size(mesh).z) * t.scale.x;
            boxes.push((t.position.truncate(), half));
        }
        assert!(pairs.len() > 990, "{} batches", pairs.len());
        for (i, (at, half)) in boxes.iter().enumerate() {
            // The next one in the row and the one in the next row.
            for other in [i + 1, i + 100].into_iter().filter_map(|o| boxes.get(o)) {
                let apart = (other.0 - *at).abs().max_element();
                assert!(apart > half + other.1, "box {i}");
            }
        }
    }

    /// The gate asks for 10% to 60% of the instances in view.
    #[test]
    fn each_path_sees_a_part_of_its_world_all_the_way() {
        for (n, file) in [(10_000, "bench_10k"), (100_000, "bench_100k")] {
            let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../benchmarks");
            let path = CameraPath::load(format!("{folder}/{file}.camera.ron").as_ref());
            let path = path.expect("a camera path");
            let mut world = world(n);
            let mut cache = TransformCache::new();
            cache.propagate(&mut world);
            let boxes: HashMap<_, _> = (0..MESHES)
                .map(|mesh| {
                    (
                        mesh_path(mesh),
                        Aabb::new(-half_size(mesh), half_size(mesh)),
                    )
                })
                .collect();
            let boxes: Vec<_> = world
                .query::<&MeshRenderer>()
                .iter()
                .map(|(e, m)| boxes[&m.mesh_path].transformed(&cache.get_render(e)))
                .collect();
            // Every half second of the 16 that `cargo xtask bench` measures.
            for step in 0..32 {
                let (from, to) = path.at(step as f32 * 0.5);
                let mut camera = Camera3D::new(1920.0, 1080.0);
                camera.fov = 60f32.to_radians();
                camera.position = position_to_render(&from);
                camera.target = position_to_render(&to);
                let frustum = Frustum::from_view_projection(camera.view_projection_matrix());
                let seen = boxes.iter().filter(|b| frustum.contains_aabb(b.min, b.max));
                let share = seen.count() as f32 / n as f32;
                assert!((0.1..=0.6).contains(&share), "{file} {step}: {share}");
            }
        }
    }

    #[test]
    fn an_offset_moves_roots_and_carries_their_children() {
        let mut world = hecs::World::new();
        let root = world.spawn((Transform::new(Vec3::ONE),));
        let child = world.spawn((Transform::new(Vec3::X), Parent(root)));
        offset(&mut world, Vec2::new(4000.0, -8.0));
        let at = |e| world.get::<&Transform>(e).expect("a transform").position;
        assert_eq!(at(root), Vec3::new(4001.0, -7.0, 1.0));
        assert_eq!(at(child), Vec3::X);
    }
}
