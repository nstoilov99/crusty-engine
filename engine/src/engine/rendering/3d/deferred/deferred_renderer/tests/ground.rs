//! The ground has no holes, whatever levels its pieces show.

use super::{some_entities, Stage, Thing, SIZE};
use crate::engine::camera::Camera3D;
use crate::engine::rendering::rendering_3d::{GpuMesh, StagedGpuMesh};
use crate::engine::utils::run_seed::splitmix64;
use crate::engine::world::ground::{rough_height, Ground, GroundMesh, Piece, LEVELS};
use game_shared::terrain::{Sector, Terrain};
use glam::{IVec2, Mat4, Vec2, Vec3};

/// Along a side of the world, in cells.
const CELLS: i32 = 8;

/// Not `rand`, so that a failure comes back.
struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 = splitmix64(self.0);
        (self.0 >> 33) as usize % end
    }

    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.below(1 << 20) as f32 / (1 << 20) as f32
    }
}

/// A piece, and its mesh once for each level, which it then always shows, and once more with
/// all of them: the view chooses.
struct Shown {
    piece: Piece,
    levels: [GpuMesh; LEVELS + 1],
}

/// Where the camera is on the ground, and where it looks. Every second time it is right over
/// an edge or a corner, where a skirt is seen from above and has no width.
fn place(random: &mut Random) -> (Vec3, Vec3) {
    let edge = |random: &mut Random| random.below(3) as f32 * 64.0 - 64.0;
    let near = |random: &mut Random| edge(random) + random.between(-20.0, 20.0);
    // Over every ridge and hollow: they come to 15.75 m up and down.
    let up = 16.0 + random.between(0.0, 30.0);
    // The top of the picture, 20 degrees over its middle, ends well inside of the world.
    let flattest = ((up + 16.0) / 150.0).atan() + 22f32.to_radians();
    let down = random.between(flattest, 1.5);
    let turn = random.between(0.0, std::f32::consts::TAU);
    let looks = |turn: f32| (Vec2::from_angle(turn) * down.cos()).extend(-down.sin());
    let quarter = random.below(4) as f32 * std::f32::consts::FRAC_PI_2;
    let (at, looks) = match random.below(4) {
        0 => (Vec2::new(edge(random), near(random)), looks(quarter)),
        1 => (Vec2::new(edge(random), edge(random)), looks(turn)),
        _ => (Vec2::new(near(random), near(random)), looks(turn)),
    };
    (at.extend(up), looks)
}

#[test]
fn no_background_shows_between_two_levels() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let mut terrain = Terrain::default();
    let sectors = [(-1, -1), (0, -1), (-1, 0), (0, 0)].map(IVec2::from);
    for at in sectors {
        let sector = Sector::new("", |x, y| rough_height(at * 128 + IVec2::new(x, y)));
        terrain.insert(at, sector);
    }
    let ground = Ground::new(terrain);
    let shown = |piece: Piece| {
        let mesh = ground.mesh(piece).expect("in the world");
        Shown {
            piece,
            levels: std::array::from_fn(|level| {
                let mut errors = [f32::INFINITY; LEVELS];
                match errors.get_mut(level) {
                    Some(own) => *own = 0.0,
                    // This ground is so rough that each view here would draw all of it whole.
                    None => errors = mesh.errors.map(|it| it / 50.0),
                }
                let forced = GroundMesh {
                    vertices: mesh.vertices.clone(),
                    levels: mesh.levels.clone(),
                    errors,
                    ..mesh
                };
                let store = &stage.gpu.geometry;
                let staged = StagedGpuMesh::of_ground(&forced, store).expect("a mesh");
                staged.place(store).expect("a place")
            }),
        }
    };
    let far: Vec<Shown> = sectors.map(Piece::Sector).map(shown).into();
    let near: Vec<Vec<Shown>> = sectors
        .iter()
        .map(|&sector| {
            let cells = (0..16).map(|i| sector * 4 + IVec2::new(i % 4, i / 4));
            cells.map(Piece::Cell).map(shown).collect()
        })
        .collect();

    let whole = near[0][0].levels[0].geometry.indices(0).len() as u32 / 3;
    let mut drawn = [0; 2];
    let entities = some_entities::<{ (CELLS * CELLS) as usize }>();
    let mut random = Random(16);
    for shot in 0..1000 {
        // As if the same world were elsewhere, where a place has fewer digits.
        let moved = [0.0, 3840.0, 15_872.0][random.below(3)];
        let moved = Vec2::new(moved, -moved);
        let mut things = Vec::new();
        let mut levels = Vec::new();
        let chosen = shot % 4 == 0;
        for (far, near) in far.iter().zip(&near) {
            // Some sectors show their cells, and others have not got them yet.
            let pieces = match random.below(3) {
                0 => std::slice::from_ref(far),
                _ => &near[..],
            };
            for it in pieces {
                let level = match chosen {
                    true => LEVELS,
                    false => random.below(LEVELS),
                };
                levels.push((it.piece, level));
                things.push(Thing {
                    entity: entities[things.len()],
                    mesh: &it.levels[level],
                    model: Mat4::from_translation((it.piece.origin() + moved).extend(0.0)),
                    palette: &[],
                });
            }
        }
        let (at, looks) = place(&mut random);
        let mut camera = Camera3D::new(SIZE[0] as f32, SIZE[1] as f32);
        camera.fov = 40f32.to_radians();
        camera.position = at + moved.extend(0.0);
        camera.direction = looks;
        stage.draw(&camera.view(), &things);
        let holes = stage.depth().iter().filter(|depth| **depth == 0.0).count();
        assert_eq!(
            holes, 0,
            "shot {shot} from {} along {looks}: {levels:?}",
            camera.position
        );
        if shot % 100 < 2 {
            // The levels that the GPU drew are those that the CPU chose.
            let seen = stage.seen()[0];
            if chosen {
                drawn[0] += seen.triangles;
                drawn[1] += seen.instances * whole;
            }
        }
    }
    // The views chose coarse ones too.
    let [drawn, whole] = drawn;
    assert!(drawn * 4 < whole * 3, "{drawn} of {whole}");
}
