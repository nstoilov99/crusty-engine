//! What every frame of the path over the big world comes to, counted without a GPU: the rules
//! are those that M16.10 to M16.12 build, and the views, the boxes and the pool of geometry
//! are the engine's own. Counted by the rules of M16.9 (whole cells, 5 × 5 of them), every view
//! of every frame has as many triangles as in the flight on a GPU.

use std::array::from_fn;
use std::convert::Infallible;

use game_shared::collision::heights::{ground_under, SPACING};
use game_shared::terrain::{Sector, Terrain, SECTOR_CELLS};
use glam::{IVec2, Mat4, Vec3};
use parry3d::math::Point;
use parry3d::query::PointQuery;
use parry3d::shape::Triangle;
use parry3d::transformation::convex_hull;
use rust_engine::engine::assets::model_loader::LoadedMesh;
use rust_engine::engine::camera::Camera3D;
use rust_engine::engine::ecs::components::Sky;
use rust_engine::engine::ecs::sky::sun_path;
use rust_engine::engine::math::Aabb;
use rust_engine::engine::rendering::rendering_3d::gpu_cull::CullView;
use rust_engine::engine::rendering::rendering_3d::{
    cascades_around, cull_views, BlockSize, BlockSource, GeometryPool, PoolRange, ShadowSettings,
};
use rust_engine::engine::world::flight;

use crate::{height, props};

const FRAMES: usize = 535;
/// Pixels from top to bottom, and the angle that they cover.
const PIXELS: f32 = 1080.0;
const FOV: f32 = 60.0;
/// A sector shows its cells up to here at the least, and until it is this much farther out
/// than what made it show them.
const NEAR: f32 = 512.0;
const FARTHER: f32 = 64.0;
/// The camera does not draw what is smaller, and a cascade not what is smaller than so many
/// of its texels.
const LEAST_PIXELS: f32 = 2.0;
const LEAST_TEXELS: f32 = 4.0;
/// That of M16.10.
const BLOCK: BlockSize = BlockSize {
    vertices: 1 << 18,
    indices: 1 << 21,
};
/// Squares along the side of a cell's mesh, and of a sector's.
const SQUARES: i32 = 32;
const SECTORS: i32 = height::CELLS / SECTOR_CELLS;

/// One of the lists of triangles that a mesh has, and how far it is from the full one, in
/// metres for a mesh at its own size.
#[derive(Clone, Copy, Debug, Default)]
struct Level {
    triangles: u32,
    error: f32,
}

/// From fine to coarse.
type Levels = [Level; 4];

/// The coarsest that is not farther off than `allowed`.
fn triangles(levels: &Levels, size: f32, allowed: f32) -> u64 {
    let fits = levels.iter().rev().find(|it| it.error * size <= allowed);
    fits.unwrap_or(&levels[0]).triangles.into()
}

/// A piece of the ground.
struct Ground {
    bounds: Aabb,
    levels: Levels,
}

/// `SQUARES` × `SQUARES` squares, `step` heights long, from the height at `from` on.
fn ground(terrain: &Terrain, from: IVec2, step: i32) -> Ground {
    let side = SQUARES * step + 1;
    let high = |at: IVec2| terrain.height(from + at);
    let places = (0..side * side).map(|i| IVec2::new(i % side, i / side));
    let known = places.map(|at| (at, high(at).expect("in the world")));
    let heights: Vec<(IVec2, f32)> = known.collect();
    let corner = |at: IVec2, z: f32| ((from + at).as_vec2() * SPACING).extend(z);
    let bounds = Aabb::from_points(heights.iter().map(|&(at, z)| corner(at, z)));
    let levels = from_fn(|level| {
        let step = step << level;
        let off = heights.iter().map(|&(at, z)| {
            let place = at.as_vec2() * SPACING / step as f32;
            // The triangle beyond an edge counts nothing at the edge itself.
            let last = IVec2::splat(side - 1);
            let coarse = ground_under(place, |square| high((square * step).min(last)));
            (coarse.expect("in the world") - z).abs()
        });
        let squares = SQUARES as u32 >> level;
        Level {
            // With a skirt along each side.
            triangles: squares * squares * 2 + squares * 2 * 4,
            error: off.fold(0.0, f32::max),
        }
    });
    Ground { bounds, levels }
}

/// Each coarser level of a prop has at most one in so many of its triangles.
const AIMS: [usize; 3] = [4, 16, 64];
const COARSEST: usize = 16;

/// Of a rock, which has no hollow: each coarser level is the hull around those of its corners
/// that stand out the most. So its errors are about the least that a level can have.
fn rock(mesh: &LoadedMesh) -> (Aabb, Levels) {
    let corners: Vec<Point<f32>> = mesh.vertices.iter().map(|it| it.position.into()).collect();
    let all = mesh.indices.len() / 3;
    let first = |axis: usize| {
        let order = |a: &&Point<f32>, b: &&Point<f32>| a[axis].total_cmp(&b[axis]);
        [corners.iter().min_by(order), corners.iter().max_by(order)]
    };
    let mut kept: Vec<Point<f32>> = (0..3).flat_map(first).flatten().copied().collect();
    let mut levels = [Level::default(); 4];
    levels[0].triangles = all as u32;
    for level in (1..4).rev() {
        loop {
            let (points, hull) = convex_hull(&kept);
            let hull: Vec<_> = hull
                .iter()
                .map(|it| Triangle::from(it.map(|i| points[i as usize])))
                .collect();
            let off = |corner: &Point<f32>| {
                let to = hull
                    .iter()
                    .map(|it| it.distance_to_local_point(corner, true));
                to.fold(f32::MAX, f32::min)
            };
            let farthest = corners.iter().map(|it| (off(it), it));
            let (error, corner) = farthest
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .expect("corners");
            levels[level] = Level {
                triangles: hull.len() as u32,
                error,
            };
            let most = match level {
                3 => (all / AIMS[2]).min(COARSEST),
                _ => all / AIMS[level - 1],
            };
            // One more corner is two more triangles.
            if hull.len() + 2 > most || error < 1e-4 {
                break;
            }
            kept.push(*corner);
        }
    }
    (Aabb::new(mesh.aabb_min, mesh.aabb_max), levels)
}

struct Prop {
    bounds: Aabb,
    size: f32,
    kind: usize,
}

struct Cell {
    ground: Ground,
    /// Around all of its props.
    bounds: Aabb,
    props: Vec<Prop>,
}

struct World {
    terrain: Terrain,
    /// Row by row.
    sectors: Vec<Ground>,
    cells: Vec<Cell>,
    rocks: Vec<(Aabb, Levels)>,
    /// How many vertices each rock has.
    vertices: Vec<u32>,
}

/// The places of a square of `side`, row by row, and what is one around each of its parts of
/// `part` × `part`, with it.
fn around(i: usize, side: i32, part: i32) -> impl Iterator<Item = IVec2> {
    let from = IVec2::new(i as i32 % side, i as i32 / side) * part - 1;
    let across = part + 2;
    let all = (0..across * across).map(move |i| from + IVec2::new(i % across, i / across));
    all.filter(move |at| at.min_element() >= 0 && at.max_element() < side * part)
}

/// How much deeper the skirts make the boxes of the sectors and of the cells: each skirt is as
/// deep as its own error and the largest that can be beside it. Beside a sector that is
/// another, or the cells of one; and beside a cell, too.
fn skirts(sectors: &[f32], cells: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let of = |errors: &[f32], side: i32, at: IVec2| errors[(at.y * side + at.x) as usize];
    let sector = |at| of(sectors, SECTORS, at);
    let cell = |at| of(cells, height::CELLS, at);
    let of_sector = |(i, own): (usize, &f32)| {
        let beside = around(i, SECTORS, 1).map(sector);
        let beside = beside.chain(around(i, SECTORS, SECTOR_CELLS).map(cell));
        own + beside.fold(0.0, f32::max)
    };
    let of_cell = |(i, own): (usize, &f32)| {
        let at = IVec2::new(i as i32 % height::CELLS, i as i32 / height::CELLS) / SECTOR_CELLS;
        let beside = around(i, height::CELLS, 1).map(|it| match it / SECTOR_CELLS {
            its if its == at => cell(it),
            its => cell(it).max(sector(its)),
        });
        own + beside.fold(0.0, f32::max)
    };
    (
        sectors.iter().enumerate().map(of_sector).collect(),
        cells.iter().enumerate().map(of_cell).collect(),
    )
}

/// What `make` gives for each place of a square around the origin, row by row.
fn square<T: Send>(side: i32, make: impl Fn(IVec2) -> T + Sync) -> Vec<T> {
    let row = |y: i32| (0..side).map(move |x| IVec2::new(x, y) - side / 2);
    in_parallel(side as usize, |y| {
        row(y as i32).map(&make).collect::<Vec<_>>()
    })
    .into_iter()
    .flatten()
    .collect()
}

fn in_parallel<T: Send>(count: usize, make: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let part = count.div_ceil(threads);
    std::thread::scope(|scope| {
        let make = &make;
        let parts = (0..count).step_by(part).map(|from| {
            let part = from..(from + part).min(count);
            scope.spawn(move || part.map(make).collect::<Vec<_>>())
        });
        let parts: Vec<_> = parts.collect();
        let made = parts.into_iter().map(|part| part.join().expect("no panic"));
        made.flatten().collect()
    })
}

impl World {
    fn new() -> Self {
        let mut terrain = Terrain::default();
        let made = square(SECTORS, |at| (at, Sector::new("", height::in_sector(at))));
        made.into_iter()
            .for_each(|(at, sector)| terrain.insert(at, sector));
        let meshes = props::meshes();
        let rocks: Vec<_> = meshes.iter().map(|it| rock(&it.meshes[0])).collect();
        let cell = |at: IVec2| {
            let props = props::in_cell(at).into_iter().map(|prop| {
                let turn = Mat4::from_rotation_z(prop.turn * std::f32::consts::TAU);
                let model = Mat4::from_translation(prop.place)
                    * turn
                    * Mat4::from_scale(Vec3::splat(prop.size));
                Prop {
                    bounds: rocks[prop.kind].0.transformed(&model),
                    size: prop.size,
                    kind: prop.kind,
                }
            });
            let props: Vec<Prop> = props.collect();
            Cell {
                ground: ground(&terrain, at * SQUARES, 1),
                bounds: Aabb::from_points(
                    props.iter().flat_map(|it| [it.bounds.min, it.bounds.max]),
                ),
                props,
            }
        };
        let mut sectors = square(SECTORS, |at| {
            ground(&terrain, at * height::SECTOR, SECTOR_CELLS)
        });
        let mut cells = square(height::CELLS, cell);
        let error = |ground: &Ground| ground.levels[3].error;
        let of_cells: Vec<f32> = cells.iter().map(|it: &Cell| error(&it.ground)).collect();
        let of_sectors: Vec<f32> = sectors.iter().map(error).collect();
        let (of_sectors, of_cells) = skirts(&of_sectors, &of_cells);
        let grounds = sectors
            .iter_mut()
            .chain(cells.iter_mut().map(|cell| &mut cell.ground));
        for (ground, skirt) in grounds.zip(of_sectors.into_iter().chain(of_cells)) {
            ground.bounds.min.z -= skirt;
        }
        Self {
            sectors,
            cells,
            vertices: meshes
                .iter()
                .map(|it| it.meshes[0].vertices.len() as u32)
                .collect(),
            rocks,
            terrain,
        }
    }

    fn cells_of(&self, sector: usize) -> impl Iterator<Item = &Cell> {
        let sector = IVec2::new(sector as i32 % SECTORS, sector as i32 / SECTORS) * SECTOR_CELLS;
        (0..SECTOR_CELLS.pow(2)).map(move |i| {
            let at = sector + IVec2::new(i % SECTOR_CELLS, i / SECTOR_CELLS);
            &self.cells[(at.y * height::CELLS + at.x) as usize]
        })
    }
}

/// One of the five of a frame.
struct View {
    cull: CullView,
    looks: Vec3,
}

impl View {
    fn sees(&self, bounds: &Aabb) -> bool {
        self.margin(bounds) >= 0.0
    }

    /// How far a box is inside of it, or outside if negative.
    fn margin(&self, bounds: &Aabb) -> f32 {
        let from = self.cull.camera_position;
        let (min, max) = (bounds.min - from, bounds.max - from);
        self.cull.frustum.aabb_margin(min, max)
    }

    fn is_camera(&self) -> bool {
        self.cull.cascade_texel.is_none()
    }

    /// How large a pixel is at the nearest depth of a box, in metres, or a texel.
    fn allowed(&self, bounds: &Aabb) -> f32 {
        self.allowed_from(bounds, 0.0)
    }

    /// As if the camera were `nearer` to it.
    fn allowed_from(&self, bounds: &Aabb, nearer: f32) -> f32 {
        self.cull.cascade_texel.unwrap_or_else(|| {
            let middle = (bounds.center() - self.cull.camera_position).dot(self.looks);
            let depth = middle - bounds.half_extents().dot(self.looks.abs()) - nearer;
            depth.max(0.0) * 2.0 * (FOV.to_radians() / 2.0).tan() / PIXELS
        })
    }

    fn least(&self) -> f32 {
        match self.is_camera() {
            true => LEAST_PIXELS,
            false => LEAST_TEXELS,
        }
    }
}

/// The five views of a frame, the camera first.
fn views(world: &World, frame: usize) -> Vec<View> {
    let (position, looks) = flight::camera(frame as f32 * 0.25, &world.terrain);
    let camera = Camera3D {
        position,
        direction: looks,
        fov: FOV.to_radians(),
        far: 12_000.0,
        ..Camera3D::new(1920.0, PIXELS)
    };
    // As in the scene: 30 degrees over the horizon.
    let sun = sun_path(&Sky {
        hour: 12.0,
        tilt: 60.0,
        ..Default::default()
    });
    let cascades = cascades_around(-sun.to_sun, sun.axis, position, &ShadowSettings::default());
    let views = cull_views(
        camera.view().clip_from_relative(),
        position,
        Some(&cascades),
    );
    views.into_iter().map(|cull| View { cull, looks }).collect()
}

/// Whether each sector shows its cells, in a frame after one in which `before` did.
fn near(world: &World, views: &[View], before: &[bool]) -> Vec<bool> {
    let sectors = world.sectors.iter().zip(before);
    sectors.map(|(it, &was)| is_near(it, was, views)).collect()
}

fn is_near(sector: &Ground, was_near: bool, views: &[View]) -> bool {
    let farther = if was_near { FARTHER } else { 0.0 };
    let bounds = &sector.bounds;
    // One that a view is only just past keeps its cells, too.
    let is_off = |view: &View| {
        view.margin(bounds) >= -farther
            && sector.levels[0].error > view.allowed_from(bounds, farther)
    };
    let camera = views[0].cull.camera_position;
    let distance = camera.distance(camera.clamp(bounds.min, bounds.max));
    distance < NEAR + farther || views.iter().any(is_off)
}

/// Of one view.
#[derive(Clone, Copy, Debug, Default)]
struct Drawn {
    ground: u64,
    props: u64,
    /// The large props that it sees, also those that are too small to draw.
    large: u64,
    /// The props that it draws.
    count: u64,
}

fn drawn(world: &World, near: &[bool], view: &View) -> Drawn {
    let mut drawn = Drawn::default();
    let mut add = |ground: &Ground| {
        if view.sees(&ground.bounds) {
            drawn.ground += triangles(&ground.levels, 1.0, view.allowed(&ground.bounds));
        }
    };
    for (i, sector) in world.sectors.iter().enumerate() {
        match near[i] {
            true => world.cells_of(i).for_each(|cell| add(&cell.ground)),
            false => add(sector),
        }
    }
    for (i, _) in world.sectors.iter().enumerate() {
        for cell in world.cells_of(i).filter(|cell| view.sees(&cell.bounds)) {
            for prop in cell
                .props
                .iter()
                .filter(|prop| near[i] || prop.kind < props::KINDS)
            {
                if !view.sees(&prop.bounds) {
                    continue;
                }
                drawn.large += u64::from(prop.kind < props::KINDS);
                let allowed = view.allowed(&prop.bounds);
                if prop.size >= view.least() * allowed {
                    drawn.count += 1;
                    drawn.props += triangles(&world.rocks[prop.kind].1, prop.size, allowed);
                }
            }
        }
    }
    drawn
}

/// No memory at all.
struct Nothing;

impl BlockSource for Nothing {
    type Block = ();
    type Error = Infallible;
    fn create(&self, _: BlockSize) -> Result<(), Infallible> {
        Ok(())
    }
}

/// How many blocks of geometry there are in each frame: those that the sectors and the rocks
/// fill at the start, and those of the cells that come and go.
fn blocks(world: &World, near: &[Vec<bool>]) -> Vec<usize> {
    let pool = GeometryPool::new(Nothing, BLOCK);
    let room = |vertices: u32, levels: &Levels| -> PoolRange<Nothing> {
        let triangles: u32 = levels.iter().map(|level| level.triangles).sum();
        let Ok(room) = pool.allocate(vertices, triangles * 3);
        room
    };
    // Each level's skirt hangs from vertices of its own.
    let skirts: u32 = (0..4).map(|level| (SQUARES as u32 >> level) * 4).sum();
    let of_ground = |ground: &Ground| room((SQUARES as u32 + 1).pow(2) + skirts, &ground.levels);
    let _sectors: Vec<_> = world.sectors.iter().map(of_ground).collect();
    let rocks = world.rocks.iter().zip(&world.vertices);
    let _rocks: Vec<_> = rocks
        .map(|((_, levels), &count)| room(count, levels))
        .collect();
    let mut cells: Vec<Vec<_>> = world.sectors.iter().map(|_| Vec::new()).collect();
    let mut blocks = Vec::new();
    for near in near {
        for (i, loaded) in cells.iter_mut().enumerate() {
            match (near[i], loaded.is_empty()) {
                (true, true) => loaded.extend(world.cells_of(i).map(|it| of_ground(&it.ground))),
                (false, false) => loaded.clear(),
                _ => {}
            }
        }
        blocks.push(pool.block_count());
    }
    blocks
}

#[test]
fn the_path_over_the_big_world_can_hold_the_gate() {
    let world = World::new();
    for (kind, (_, levels)) in world.rocks.iter().enumerate() {
        println!("rock {kind}: {levels:.3?}");
    }
    assert!(world
        .rocks
        .iter()
        .all(|(_, levels)| levels[3].triangles <= 16));
    let worst = |grounds: &mut dyn Iterator<Item = &Ground>| {
        grounds.fold([0.0f32; 4], |worst, ground| {
            from_fn(|i| worst[i].max(ground.levels[i].error))
        })
    };
    println!(
        "sectors are off by {:.3?} m",
        worst(&mut world.sectors.iter())
    );
    println!(
        "cells are off by {:.3?} m",
        worst(&mut world.cells.iter().map(|it| &it.ground))
    );

    let mut shows_cells: Vec<Vec<bool>> = Vec::new();
    for frame in 0..FRAMES {
        let nothing = vec![false; world.sectors.len()];
        let before = shows_cells.last().unwrap_or(&nothing);
        shows_cells.push(near(&world, &views(&world, frame), before));
    }
    let frames = in_parallel(FRAMES, |frame| -> Vec<Drawn> {
        let views = views(&world, frame);
        let views = views.iter();
        views
            .map(|view| drawn(&world, &shows_cells[frame], view))
            .collect()
    });
    let blocks = blocks(&world, &shows_cells);
    let most = |name: &str, value: &dyn Fn(usize) -> u64| {
        let most = (0..FRAMES).map(|frame| (value(frame), frame)).max();
        let (most, frame) = most.expect("frames");
        println!("{name}: at most {most}, in frame {frame}");
        most
    };
    let cascades = |frame: usize| frames[frame][1..].iter();
    most("sectors that show their cells", &|i| {
        shows_cells[i].iter().filter(|it| **it).count() as u64
    });
    most("large props in the camera's view", &|i| frames[i][0].large);
    most("props that the camera draws", &|i| frames[i][0].count);
    most("props that the cascades draw", &|i| {
        cascades(i).map(|it| it.count).sum()
    });
    most("the ground for the camera", &|i| frames[i][0].ground);
    most("the ground for the cascades", &|i| {
        cascades(i).map(|it| it.ground).sum()
    });
    let sum = |drawn: &Drawn| drawn.ground + drawn.props;
    let all = |frame: usize, view: usize| sum(&frames[frame][view]);
    for i in 1..5 {
        most(&format!("ground and props of cascade {i}"), &|frame| {
            all(frame, i)
        });
    }
    let camera = most("triangles for the camera", &|i| all(i, 0));
    let shadows = most("triangles for the cascades", &|i| {
        cascades(i).map(sum).sum()
    });
    let blocks = most("blocks", &|i| blocks[i] as u64);
    assert!(camera <= 1_200_000);
    assert!(shadows <= 1_300_000);
    // A call for each block in each of the five views.
    assert!(blocks * 5 <= 45);
}

#[test]
fn a_skirt_reaches_as_deep_as_what_can_be_beside_it() {
    let mut cells = vec![0.0; height::CELLS.pow(2) as usize];
    let mut sectors = vec![0.0; SECTORS.pow(2) as usize];
    // A coarse sector with one cell that is worse still, in its corner.
    let at = |side: i32, x: i32, y: i32| (y * side + x) as usize;
    sectors[at(SECTORS, 1, 1)] = 6.0;
    cells[at(height::CELLS, 7, 7)] = 8.0;
    cells[at(height::CELLS, 3, 5)] = 0.5;
    let (of_sectors, of_cells) = skirts(&sectors, &cells);
    assert_eq!(of_sectors[at(SECTORS, 1, 1)], 6.0 + 8.0);
    assert_eq!(of_sectors[at(SECTORS, 2, 2)], 8.0);
    assert_eq!(of_sectors[at(SECTORS, 0, 1)], 6.0);
    assert_eq!(of_sectors[at(SECTORS, 3, 1)], 0.0);
    // Beside the sector, inside of it, and one farther away.
    assert_eq!(of_cells[at(height::CELLS, 3, 5)], 0.5 + 6.0);
    assert_eq!(of_cells[at(height::CELLS, 5, 5)], 0.0);
    assert_eq!(of_cells[at(height::CELLS, 2, 5)], 0.5);
    assert_eq!(of_cells[at(height::CELLS, 8, 8)], 8.0);
}

#[test]
fn a_sector_keeps_its_cells_for_64_metres_more() {
    let sector = |error: f32| Ground {
        bounds: Aabb::new(Vec3::ZERO, Vec3::splat(256.0)),
        levels: [Level {
            triangles: 1,
            error,
        }; 4],
    };
    let look = |position: Vec3, direction: Vec3| {
        let camera = Camera3D {
            position,
            direction,
            fov: FOV.to_radians(),
            far: 12_000.0,
            ..Camera3D::new(1920.0, PIXELS)
        };
        let views = cull_views(camera.view().clip_from_relative(), position, None);
        let views = views.into_iter().map(|cull| View {
            cull,
            looks: direction,
        });
        views.collect::<Vec<_>>()
    };
    // Whether it shows them, and whether it goes on to.
    let is = |error: f32, position: Vec3, looks: Vec3| {
        [false, true].map(|was| is_near(&sector(error), was, &look(position, looks)))
    };
    let beyond = |x: f32, y: f32| Vec3::new(256.0 + x, 128.0 + y, 128.0);
    assert_eq!(is(0.0, beyond(500.0, 0.0), Vec3::X), [true, true]);
    assert_eq!(is(0.0, beyond(570.0, 0.0), Vec3::X), [false, true]);
    assert_eq!(is(0.0, beyond(580.0, 0.0), Vec3::X), [false, false]);
    // Past a corner the distance counts, and not that along each side.
    assert_eq!(
        is(0.0, beyond(400.0, 128.0 + 400.0), Vec3::X),
        [false, true]
    );
    assert_eq!(
        is(0.0, beyond(420.0, 128.0 + 420.0), Vec3::X),
        [false, false]
    );
    // A metre is a pixel from 935 m on.
    assert_eq!(is(1.0, beyond(930.0, 0.0), Vec3::NEG_X), [true, true]);
    assert_eq!(is(1.0, beyond(990.0, 0.0), Vec3::NEG_X), [false, true]);
    assert_eq!(is(1.0, beyond(1_005.0, 0.0), Vec3::NEG_X), [false, false]);
    assert_eq!(is(1.0, beyond(930.0, 0.0), Vec3::X), [false, false]);
}
