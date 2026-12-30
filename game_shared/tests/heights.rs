//! The ground as heights answers every query as the same triangles in a mesh do, to the
//! last bit, and takes a fraction of the memory.

use game_shared::collision::format::{write_chunk, ChunkData, HeightSection, TriMeshSection};
use game_shared::collision::heights::{ground_id, HEIGHTS, SPACING, SQUARES};
use game_shared::collision::store::{ChunkStore, LoadedChunk};
use glam::{IVec2, Quat, Vec3};
use parry3d::math::{Point, Vector};
use parry3d::shape::{Ball, Capsule, Cuboid, Shape};

const FLAGS: u32 = 5;

/// SplitMix64.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, end: u64) -> u64 {
        self.next() % end
    }

    fn between(&mut self, low: f32, high: f32) -> f32 {
        let part = self.below(1 << 24) as f32 / (1 << 24) as f32;
        low + (high - low) * part
    }

    fn vector(&mut self, reach: Vec3) -> Vec3 {
        Vec3::from_array(reach.to_array().map(|it| self.between(-it, it)))
    }
}

/// Hills with steps and flat parts: triangles of one plane tie the most.
fn height_at(x: i32, y: i32) -> f32 {
    let (fx, fy) = (x as f32, y as f32);
    match (x.div_euclid(12) + y.div_euclid(12)).rem_euclid(3) {
        0 => 1.0,
        1 => (fx * 0.7).sin() * 1.5 + (fy * 0.45).cos() * 2.0,
        _ => (x * 7 + y * 13).rem_euclid(5) as f32,
    }
}

fn heights(cell: IVec2) -> Box<[f32; HEIGHTS * HEIGHTS]> {
    let from = cell * SQUARES as i32;
    let at = |i| height_at(from.x + (i % HEIGHTS) as i32, from.y + (i / HEIGHTS) as i32);
    Box::new(std::array::from_fn(at))
}

/// The ground of a cell as `greybox_gen` makes a mesh of it.
fn ground_mesh(cell: IVec2) -> TriMeshSection {
    let mut mesh = TriMeshSection::default();
    for (i, z) in heights(cell).into_iter().enumerate() {
        let (x, y) = ((i % HEIGHTS) as f32, (i / HEIGHTS) as f32);
        mesh.vertices.push([x * SPACING, y * SPACING, z]);
    }
    let at = |x: usize, y: usize| (y * HEIGHTS + x) as u32;
    for y in 0..SQUARES {
        for x in 0..SQUARES {
            let corner = [at(x, y + 1), at(x + 1, y), at(x, y)];
            let other = [at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
            for (half, triangle) in [other, corner].into_iter().enumerate() {
                mesh.indices.push(triangle);
                mesh.triangle_ids.push(ground_id(cell, x, y, half));
                mesh.triangle_flags.push(FLAGS);
            }
        }
    }
    mesh
}

/// A slope and a wall that stand in the ground of a cell.
fn add_props(cell: IVec2, mesh: &mut TriMeshSection) {
    let first = mesh.vertices.len() as u32;
    mesh.vertices.extend([
        [20.0, 20.0, -1.0],
        [44.0, 20.0, -1.0],
        [20.0, 44.0, 9.0],
        [44.0, 44.0, 9.0],
        [32.0, 0.0, -2.0],
        [32.0, 64.0, 7.0],
    ]);
    let id = 1 << 62 | ground_id(cell, 0, 0, 0);
    for (i, triangle) in [[0, 1, 2], [1, 3, 2], [4, 5, 0]].into_iter().enumerate() {
        mesh.indices.push(triangle.map(|v| v + first));
        mesh.triangle_ids.push(id + i as u64);
        mesh.triangle_flags.push(1);
    }
}

fn cell(coord: IVec2, trimesh: Option<TriMeshSection>, ground: bool) -> Vec<u8> {
    let heights = ground.then(|| HeightSection {
        flags: FLAGS,
        heights: heights(coord),
    });
    let data = ChunkData {
        coord,
        local_aabb: ([0.0; 3], [0.0; 3]),
        trimesh,
        heights,
    };
    write_chunk(&data, 0).unwrap()
}

/// As heights, and all in one mesh. Every second cell has props.
fn both_ways(coord: IVec2) -> [Vec<u8>; 2] {
    let (mut props, mut all) = (None, ground_mesh(coord));
    if (coord.x + coord.y) % 2 == 0 {
        add_props(coord, props.insert(TriMeshSection::default()));
        add_props(coord, &mut all);
    }
    [cell(coord, props, true), cell(coord, Some(all), false)]
}

/// The four cells that meet at the origin and those around them.
fn cells() -> Vec<IVec2> {
    let row = |y| (-2..2).map(move |x| IVec2::new(x, y));
    (-2..2).flat_map(row).collect()
}

fn store(cells: impl Iterator<Item = Vec<u8>>) -> ChunkStore {
    let mut store = ChunkStore::new();
    for bytes in cells {
        store.insert_chunk(&bytes).unwrap();
    }
    store
}

/// A place anywhere, or on an edge or corner of a square or of a cell.
fn place(random: &mut Random) -> Vec3 {
    let mut at = random.vector(Vec3::new(120.0, 120.0, 0.0));
    let step = [SPACING, SQUARES as f32 * SPACING][random.below(2) as usize];
    let snapped = random.below(4);
    if snapped & 1 != 0 {
        at.x = (at.x / step).round() * step;
    }
    if snapped & 2 != 0 {
        at.y = (at.y / step).round() * step;
    }
    let (x, y) = ((at.x / SPACING).round(), (at.y / SPACING).round());
    at.z = height_at(x as i32, y as i32) + random.between(-1.0, 4.0);
    at
}

fn shape(random: &mut Random) -> Box<dyn Shape> {
    let size = random.between(0.2, 1.5);
    match random.below(3) {
        0 => Box::new(Ball::new(size)),
        1 => Box::new(Capsule::new(
            Point::new(0.0, 0.0, -size),
            Point::new(0.0, 0.0, size),
            0.4,
        )),
        _ => Box::new(Cuboid::new(Vector::new(size, 0.5, size * 0.5))),
    }
}

/// A move: straight along an axis at times, and up to a cell long.
fn delta(random: &mut Random) -> Vec3 {
    let reach = [2.0, 12.0, 64.0][random.below(3) as usize];
    match random.below(4) {
        0 => Vec3::NEG_Z * reach,
        1 => Vec3::X * reach,
        _ => random.vector(Vec3::new(reach, reach, 6.0)),
    }
}

type Hit = (u32, [u32; 3], [u32; 3], u64, u32);

fn bits(at: f32, position: Vec3, normal: Vec3, id: u64, flags: u32) -> Hit {
    let bits = |v: Vec3| v.to_array().map(f32::to_bits);
    (at.to_bits(), bits(position), bits(normal), id, flags)
}

/// What the `i`th query finds: a ray, a sweep or the contacts of a shape.
fn ask(store: &ChunkStore, i: u64) -> Vec<Hit> {
    let random = &mut Random(i);
    let (from, delta) = (place(random), delta(random));
    let shape = shape(random);
    let turned = match random.below(2) {
        0 => Quat::IDENTITY,
        _ => Quat::from_scaled_axis(random.vector(Vec3::splat(2.0))),
    };
    match i % 3 {
        0 => {
            let hit = store.raycast(from, delta, 1.0);
            hit.map(|h| bits(h.toi, h.position, h.normal, h.triangle_id, h.flags))
                .into_iter()
                .collect()
        }
        1 => {
            let hit = store.cast_shape(&*shape, from, turned, delta);
            hit.map(|h| bits(h.toi, h.position, h.normal, h.triangle_id, h.flags))
                .into_iter()
                .collect()
        }
        _ => {
            let hits = store.contacts(&*shape, from, turned, 0.1).into_iter();
            hits.map(|h| bits(h.distance, h.position, h.normal, h.triangle_id, h.flags))
                .collect()
        }
    }
}

#[test]
fn heights_answer_as_a_mesh_does() {
    const QUERIES: u64 = 10_000;
    const THREADS: u64 = 4;
    let cells = cells();
    let mesh = store(cells.iter().map(|&at| both_ways(at)[1].clone()));
    let mut heights = [
        store(cells.iter().map(|&at| both_ways(at)[0].clone())),
        store(cells.iter().rev().map(|&at| both_ways(at)[0].clone())),
    ];
    // One that came, went and came again.
    heights[1].remove_chunk(IVec2::ZERO);
    let origin = &both_ways(IVec2::ZERO)[0];
    heights[1].insert_chunk(origin).unwrap();

    let ask_some = |thread: u64| {
        let mut found = [0; 3];
        for i in (thread..QUERIES).step_by(THREADS as usize) {
            let expected = ask(&mesh, i);
            for store in &heights {
                assert_eq!(ask(store, i), expected, "query {i}");
            }
            found[(i % 3) as usize] += usize::from(!expected.is_empty());
        }
        found
    };
    let found = std::thread::scope(|scope| {
        let threads = [0, 1, 2, 3].map(|it| scope.spawn(move || ask_some(it)));
        let parts = threads.map(|it| it.join().unwrap());
        [0, 1, 2].map(|kind| parts.iter().map(|part| part[kind]).sum::<usize>())
    });
    // Else the queries miss, and the test says little.
    assert!(found.iter().all(|&it| it > 1_000), "{found:?}");
}

/// Level ground, 1.5 m high.
fn flat(coord: IVec2) -> Vec<u8> {
    let ground = HeightSection {
        flags: FLAGS,
        heights: Box::new([1.5; HEIGHTS * HEIGHTS]),
    };
    let data = ChunkData {
        coord,
        local_aabb: ([0.0; 3], [0.0; 3]),
        trimesh: None,
        heights: Some(ground),
    };
    write_chunk(&data, 0).unwrap()
}

/// Slanted rays from close by that meet the ground within a thousandth of a millimetre of a
/// border.
#[test]
fn there_is_no_crack_between_cells() {
    let store = store(cells().into_iter().map(flat));
    let random = &mut Random(1);
    let missed = (0..5_000).filter(|i| {
        let mut to = random.vector(Vec3::new(120.0, 120.0, 0.0)) + Vec3::Z * 1.5;
        to[i % 2] = random.between(-1e-6, 1e-6);
        let from = to + random.vector(Vec3::new(1.0, 1.0, 0.0)) + Vec3::Z;
        store.raycast(from, to - from, 1.5).is_none()
    });
    assert_eq!(missed.count(), 0);
}

/// Down and up, whichever way round the triangles of a mesh are.
#[test]
fn a_ray_that_starts_on_the_ground_hits_it() {
    let mesh = |turned: bool| {
        let mut mesh = ground_mesh(IVec2::ZERO);
        for vertex in &mut mesh.vertices {
            vertex[2] = 1.5;
        }
        if turned {
            mesh.indices.iter_mut().for_each(|it| it.swap(1, 2));
        }
        cell(IVec2::ZERO, Some(mesh), false)
    };
    for bytes in [flat(IVec2::ZERO), mesh(false), mesh(true)] {
        let store = store([bytes].into_iter());
        for (x, y) in [(0.5, 0.5), (1.5, 1.5), (30.7, 41.2)] {
            for dir in [Vec3::NEG_Z, Vec3::Z] {
                let hit = store.raycast(Vec3::new(x, y, 1.5), dir, 1.0);
                let found = hit.map(|hit| (hit.toi, hit.normal));
                assert_eq!(found, Some((0.0, -dir)), "{x}, {y}");
            }
        }
    }
}

/// It ends a tenth of a micrometre inside of the only cell. Rounded twice, its end would be
/// outside.
#[test]
fn a_ray_that_ends_just_over_a_border_asks_that_cell() {
    let store = store([flat(IVec2::new(-2, 0))].into_iter());
    let from = Vec3::new(0.6499518, 7.0, 4.5);
    let dir = Vec3::new(-21.549984, 0.0, -1.0);
    assert!(store.raycast(from, dir, 3.0).is_some());
}

/// The seeded queries compare two stores that look for their cells alike, so this one knows
/// the answer: straight down on a flat ground, the lowest id of the triangles that meet.
#[test]
fn a_ray_on_a_border_hits_the_ground() {
    // And one so far out that a float has no millimetres.
    let far = IVec2::new(512, 0);
    let store = store(cells().into_iter().chain([far]).map(flat));
    let last = SQUARES - 1;
    let west = IVec2::new(-1, 0);
    let south = IVec2::new(0, -1);
    for (x, y, id) in [
        (0.0, 7.0, ground_id(west, last, 3, 0)),
        (7.0, 0.0, ground_id(south, 3, last, 0)),
        (0.0, 0.0, ground_id(IVec2::NEG_ONE, last, last, 0)),
        (32_832.0, 7.0, ground_id(far, last, 3, 0)),
        // Inside of a cell, for comparison.
        (6.5, 6.5, ground_id(IVec2::ZERO, 3, 3, 1)),
    ] {
        let hit = store.raycast(Vec3::new(x, y, 20.0), Vec3::NEG_Z, 40.0);
        let hit = hit.unwrap_or_else(|| panic!("no ground at {x}, {y}"));
        assert_eq!((hit.position.z, hit.triangle_id), (1.5, id), "{x}, {y}");
    }
}

/// A wall ends on a border, and both cells have it. A ray beside it is in one cell, where it
/// misses: to the other, the ray's place would round onto the border.
#[test]
fn a_ray_beside_a_wall_on_a_border_misses_it() {
    let wall = |coord: IVec2| {
        let x = -64.0 * coord.x as f32;
        let trimesh = TriMeshSection {
            vertices: vec![[x, 10.0, 0.0], [x, 10.0, 4.0], [x - 4.0, 10.0, 0.0]],
            indices: vec![[0, 1, 2]],
            triangle_ids: vec![1],
            triangle_flags: vec![0],
        };
        cell(coord, Some(trimesh), false)
    };
    let store = store([IVec2::NEG_X, IVec2::ZERO].into_iter().map(wall));
    let hits = |x, dir| store.raycast(Vec3::new(x, 5.0, 1.5), dir, 10.0).is_some();
    assert!(hits(-0.1, Vec3::Y) && hits(0.0, Vec3::Y));
    assert!(!hits(1e-6, Vec3::Y));
    // At the border only when it is past the wall.
    assert!(!hits(1e-6, Vec3::new(-1e-7, 1.0, 0.0)));
}

/// Every height is ground, also those at the edge of the last cell.
#[test]
fn no_ray_falls_through_between_cells() {
    let store = store(cells().into_iter().map(|at| both_ways(at)[0].clone()));
    for y in -64..=64 {
        for x in -64..=64 {
            let from = Vec3::new(x as f32 * SPACING, y as f32 * SPACING, 30.0);
            let hit = store.raycast(from, Vec3::NEG_Z, 60.0);
            let z = hit.map_or(f32::MIN, |hit| hit.position.z);
            assert!(z > height_at(x, y) - 1e-4, "{x}, {y}: {z}");
        }
    }
}

/// Two cells each have the heights of the edge between them, and one has the triangles.
#[test]
fn the_ids_of_all_cells_are_apart() {
    let ids = cells()
        .into_iter()
        .flat_map(|at| ground_mesh(at).triangle_ids);
    let far = [
        IVec2::new(i16::MIN.into(), 0),
        IVec2::splat(i16::MAX.into()),
    ];
    let mut ids: Vec<u64> = ids
        .chain(far.map(|at| ground_id(at, SQUARES - 1, SQUARES - 1, 1)))
        .collect();
    assert!(ids.iter().all(|id| id >> 62 == 0));
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), count);
}

#[test]
fn a_chunk_shows_its_triangles_and_its_box() {
    let stores = [0, 1].map(|way| store([both_ways(IVec2::ZERO)[way].clone()].into_iter()));
    let [heights, mesh] = stores.each_ref().map(|it| it.chunks().next().unwrap().1);
    assert_eq!(heights.num_triangles(), SQUARES * SQUARES * 2 + 3);
    assert_eq!(heights.num_triangles(), mesh.num_triangles());
    assert_eq!(heights.local_aabb(), mesh.local_aabb());
    for i in 0..=heights.num_triangles() {
        assert_eq!(heights.triangle_local(i), mesh.triangle_local(i));
    }
}

#[test]
fn heights_take_a_tenth_of_the_memory() {
    let cells = || (0..64).map(|i| IVec2::new(i % 8, i / 8));
    let ground = |at| cell(at, None, true);
    let heights = store(cells().map(ground)).memory_bytes();
    let mesh = store(cells().map(|at| cell(at, Some(ground_mesh(at)), false))).memory_bytes();
    println!("64 cells: {heights} bytes as heights, {mesh} as triangles");
    assert!(heights > 64 * HEIGHTS * HEIGHTS * 4);
    assert!(heights * 10 <= mesh, "{heights} and {mesh}");
}

/// Reading and building needs no store, and the finished cell can change threads.
#[test]
fn a_cell_is_built_on_another_thread() {
    let bytes = both_ways(IVec2::ZERO)[0].clone();
    let chunk = std::thread::spawn(move || LoadedChunk::read(&bytes).unwrap())
        .join()
        .unwrap();
    let mut store = ChunkStore::new();
    assert_eq!(store.insert(chunk), IVec2::ZERO);
    assert!(store
        .raycast(Vec3::new(5.0, 5.0, 20.0), Vec3::NEG_Z, 40.0)
        .is_some());
}
