//! The meshes of the ground, made of its heights when it loads: a cell's has the triangles that
//! its collision has. Far away a sector has one for all of its cells, and each mesh has coarser
//! levels.

use crate::engine::assets::model_loader::{LoadedMesh, Model};
use crate::engine::math::Aabb;
use crate::engine::rendering::rendering_3d::Vertex3D;
use game_shared::collision::heights::{corners, HEIGHTS, SPACING, SQUARES};
use game_shared::terrain::{sector_of, Sector, Terrain, SECTOR_CELLS, SECTOR_HEIGHTS};
use glam::{IVec2, Vec2, Vec3};
use std::array::from_fn;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

/// The full mesh, and three coarser levels: each has every second height of the one before.
pub const LEVELS: usize = 4;

/// What has a mesh of its own: [`SQUARES`] × [`SQUARES`] squares of ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Piece {
    /// With every height.
    Cell(IVec2),
    /// For far away: with every fourth.
    Sector(IVec2),
}

/// Part of the name of its mesh.
impl fmt::Display for Piece {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cell(at) => write!(f, "{CELL}{}_{}", at.x, at.y),
            Self::Sector(at) => write!(f, "{SECTOR}{}_{}", at.x, at.y),
        }
    }
}

impl FromStr for Piece {
    type Err = ();

    fn from_str(name: &str) -> Result<Self, ()> {
        let (piece, at): (fn(IVec2) -> Self, _) = match name.strip_prefix(CELL) {
            Some(at) => (Self::Cell, at),
            None => (Self::Sector, name.strip_prefix(SECTOR).ok_or(())?),
        };
        let (x, y) = at.split_once('_').ok_or(())?;
        let number = |it: &str| it.parse().map_err(|_| ());
        Ok(piece(IVec2::new(number(x)?, number(y)?)))
    }
}

const CELL: &str = "cell_";
const SECTOR: &str = "sector_";

impl Piece {
    /// How many heights its squares are long.
    const fn step(self) -> i32 {
        match self {
            Self::Cell(_) => 1,
            Self::Sector(_) => SECTOR_CELLS,
        }
    }

    /// Its place on the grid of the heights.
    fn corner(self) -> IVec2 {
        let (Self::Cell(at) | Self::Sector(at)) = self;
        at * SQUARES as i32 * self.step()
    }

    /// Where its mesh begins, in metres.
    pub fn origin(self) -> Vec2 {
        self.corner().as_vec2() * SPACING
    }

    /// The bounds of its mesh in a world that stands `offset` from where it was made.
    pub(super) fn placed(self, bounds: Aabb, offset: Vec2) -> Aabb {
        let from = (offset + self.origin()).extend(0.0);
        Aabb::new(bounds.min + from, bounds.max + from)
    }

    /// Its sector, and the cell of it that it is, or begins with.
    pub fn in_sector(self) -> (IVec2, IVec2) {
        match self {
            Self::Cell(at) => (sector_of(at), at.rem_euclid(IVec2::splat(SECTOR_CELLS))),
            Self::Sector(at) => (at, IVec2::ZERO),
        }
    }

    fn sector(self) -> IVec2 {
        match self {
            Self::Cell(at) => sector_of(at),
            Self::Sector(at) => at,
        }
    }
}

/// The mesh of a piece, from its own corner.
pub struct GroundMesh {
    pub vertices: Vec<Vertex3D>,
    /// The triangles of each level, and after them those of its skirt.
    pub levels: [Vec<u32>; LEVELS],
    /// How far each level is off the heights, in metres.
    pub errors: [f32; LEVELS],
    /// With the skirt, and with the heights that it leaves out: a click looks for those.
    pub bounds: Aabb,
}

/// How far a skirt leans out under its neighbour, in metres for each metre between two
/// heights. Seen from right above, an edge would otherwise show the background: there a
/// skirt that hangs straight down has no width, and two levels do not end on the same pixels.
const LEAN: f32 = 0.025;

impl GroundMesh {
    /// Every height and nothing else, however far away it is.
    pub fn whole(self) -> Self {
        Self {
            levels: [triangles(1).collect(), Vec::new(), Vec::new(), Vec::new()],
            errors: [0.0, f32::INFINITY, f32::INFINITY, f32::INFINITY],
            ..self
        }
    }
}

/// The heights around the edge of a piece.
const AROUND: usize = SQUARES * 4;

/// The vertex at a place around the edge.
fn on_the_edge(at: usize) -> usize {
    let (side, along) = (at / SQUARES % 4, at % SQUARES);
    let (x, y) = match side {
        0 => (along, 0),
        1 => (SQUARES, along),
        2 => (SQUARES - along, SQUARES),
        _ => (0, SQUARES - along),
    };
    y * HEIGHTS + x
}

/// Of a grid that takes every `step`th height, cut as those that collide are.
fn triangles(step: usize) -> impl Iterator<Item = u32> {
    let squares = (0..SQUARES)
        .step_by(step)
        .flat_map(move |y| (0..SQUARES).step_by(step).map(move |x| (x, y)));
    let halves = squares.flat_map(|square| [(square, 0), (square, 1)]);
    halves.flat_map(move |((x, y), half)| {
        corners(half).map(|(right, up)| ((y + up * step) * HEIGHTS + x + right * step) as u32)
    })
}

/// Hanging from the edge of that grid, with the front outside.
fn skirt_triangles(step: usize) -> impl Iterator<Item = u32> {
    let below = |at: usize| (HEIGHTS * HEIGHTS + at % AROUND) as u32;
    (0..AROUND).step_by(step).flat_map(move |at| {
        let (a, b) = (on_the_edge(at) as u32, on_the_edge(at + step) as u32);
        [a, b, below(at), below(at + step), below(at), b]
    })
}

/// The ground of a world: its heights, and how far off them the levels of its meshes are.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Ground {
    heights: Terrain,
    /// By sector.
    errors: HashMap<IVec2, Arc<SectorErrors>>,
}

/// In a sector.
const CELLS: usize = (SECTOR_CELLS * SECTOR_CELLS) as usize;

/// Of the cells of a sector, row by row, and then of its own mesh.
type SectorErrors = [[f32; LEVELS]; CELLS + 1];

/// What is between a ground and the one before it, which has the same sectors.
pub(super) struct Difference {
    /// The sectors that are others, and those beside them: a skirt reaches no farther.
    near: HashSet<IVec2>,
    /// The pieces whose mesh is made from a height that is another.
    readers: HashSet<Piece>,
}

impl Ground {
    /// Measures all levels. Not for something that runs in every frame.
    pub fn new(heights: Terrain) -> Self {
        Self::default().with(heights)
    }

    /// This ground with other heights, and maybe with more sectors. Measures only those that
    /// are others.
    pub fn with(&self, heights: Terrain) -> Self {
        crate::profile_function!();
        let new: Vec<_> = heights.sectors_since(&self.heights).collect();
        let measured = in_parallel(&new, |(at, sector)| (*at, Arc::new(of_sector(sector))));
        let mut errors = self.errors.clone();
        errors.extend(measured);
        Self { heights, errors }
    }

    pub(super) fn difference(&self, before: &Self) -> Difference {
        let sectors = self.heights.sectors_since(&before.heights);
        let around = |(at, _)| cells_from(at - 1, at + 1);
        let mut readers = HashSet::new();
        for place in self.heights.changes_since(&before.heights).places() {
            // Those one step beside a piece count for the normals at its edge.
            let size = IVec2::splat(SQUARES as i32);
            for cell in cells_from((place - 2).div_euclid(size), (place + 1).div_euclid(size)) {
                readers.insert(Piece::Cell(cell));
                readers.insert(Piece::Sector(sector_of(cell)));
            }
        }
        Difference {
            near: sectors.flat_map(around).collect(),
            readers,
        }
    }

    /// Whether the mesh of a piece is another than in `before`.
    pub(super) fn is_other(&self, before: &Self, difference: &Difference, piece: Piece) -> bool {
        difference.readers.contains(&piece)
            || (difference.near.contains(&piece.sector())
                && self.skirt(piece) != before.skirt(piece))
    }

    pub fn heights(&self) -> &Terrain {
        &self.heights
    }

    /// How far each level of a piece is off the heights, in metres.
    pub fn errors(&self, piece: Piece) -> Option<[f32; LEVELS]> {
        let i = match piece {
            Piece::Sector(_) => CELLS,
            Piece::Cell(at) => {
                let at = at - piece.sector() * SECTOR_CELLS;
                (at.y * SECTOR_CELLS + at.x) as usize
            }
        };
        Some(self.errors.get(&piece.sector())?[i])
    }

    /// Not of the coarsest level alone: at one place a finer one can be off by more.
    fn largest_error(&self, piece: Piece) -> Option<f32> {
        Some(self.errors(piece)?.into_iter().fold(0.0, f32::max))
    }

    /// As deep as this piece and any that can be beside it are off together. Beside a sector
    /// that is another, or the cells of one, and so it is beside a cell at the edge of its own.
    fn skirt(&self, piece: Piece) -> Option<f32> {
        let around = |from: IVec2, side: i32| cells_from(from - 1, from + side);
        let most = |pieces: &mut dyn Iterator<Item = Piece>| {
            let known = pieces.filter_map(|piece| self.largest_error(piece));
            known.fold(0.0, f32::max)
        };
        let beside = match piece {
            Piece::Sector(at) => {
                let sectors = around(at, 1).map(Piece::Sector);
                let cells = around(at * SECTOR_CELLS, SECTOR_CELLS).map(Piece::Cell);
                most(&mut sectors.chain(cells))
            }
            Piece::Cell(at) => {
                let sectors = around(at, 1).map(sector_of);
                let others = sectors.filter(|it| *it != sector_of(at));
                let cells = around(at, 1).map(Piece::Cell);
                most(&mut others.map(Piece::Sector).chain(cells))
            }
        };
        Some(self.largest_error(piece)? + beside)
    }

    /// The mesh of a piece with its levels and a skirt around it, which closes the gap to a
    /// neighbour that shows another level. `None` without heights.
    pub fn mesh(&self, piece: Piece) -> Option<GroundMesh> {
        let mut vertices = grid(&self.heights, piece)?;
        let lean = LEAN * SPACING * piece.step() as f32;
        // It goes down as well where all is flat, or it would lie in its neighbour.
        let skirt = self.skirt(piece)? + lean;
        for at in 0..AROUND {
            let mut below = vertices[on_the_edge(at)];
            let [x, y, z] = &mut below.position;
            let end = SQUARES as f32 * SPACING * piece.step() as f32;
            for place in [x, y] {
                match *place {
                    0.0 => *place -= lean,
                    it if it == end => *place += lean,
                    _ => {}
                }
            }
            *z -= skirt;
            vertices.push(below);
        }
        let mut bounds = Aabb::from_points(vertices.iter().map(|vertex| vertex.position.into()));
        bounds.max.z += self.errors(piece)?[0];
        Some(GroundMesh {
            bounds,
            vertices,
            levels: from_fn(|level| {
                let step = 1 << level;
                triangles(step).chain(skirt_triangles(step)).collect()
            }),
            errors: self.errors(piece)?,
        })
    }

    /// What of a piece can be clicked: a cell's ground, and of a sector that of its cells, or
    /// what is put on it far away would not stand on it when the camera comes near.
    pub fn model(&self, piece: Piece) -> Option<Model> {
        let mut model = Model::new(piece.to_string());
        let cells = match piece {
            Piece::Cell(at) => vec![at],
            Piece::Sector(at) => cells_of(at).collect(),
        };
        for cell in cells.into_iter().map(Piece::Cell) {
            let from = cell.origin() - piece.origin();
            let mut vertices = grid(&self.heights, cell)?;
            for vertex in &mut vertices {
                vertex.position[0] += from.x;
                vertex.position[1] += from.y;
            }
            let bounds = Aabb::from_points(vertices.iter().map(|vertex| vertex.position.into()));
            model.meshes.push(LoadedMesh {
                vertices,
                indices: triangles(1).collect(),
                material_index: None,
                center: bounds.center(),
                radius: bounds.half_extents().length(),
                aabb_min: bounds.min,
                aabb_max: bounds.max,
                skinning: None,
                levels: None,
            });
        }
        Some(model)
    }
}

/// What `make` gives for each item, in their order, on all cores. In threads of its own: a
/// worker calls it while frames are drawn, and the animation would wait behind it in rayon's.
pub(super) fn in_parallel<T: Sync, R: Send>(items: &[T], make: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let part = items.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let make = &make;
        let parts = items.chunks(part);
        let parts: Vec<_> = parts
            .map(|part| scope.spawn(move || part.iter().map(make).collect::<Vec<_>>()))
            .collect();
        let made = parts.into_iter().map(|part| match part.join() {
            Ok(made) => made,
            Err(panic) => std::panic::resume_unwind(panic),
        });
        made.flatten().collect()
    })
}

fn of_sector(sector: &Sector) -> SectorErrors {
    from_fn(|i| match i as i32 {
        i if i < CELLS as i32 => {
            let cell = IVec2::new(i % SECTOR_CELLS, i / SECTOR_CELLS);
            off(sector, cell * SQUARES as i32, 1)
        }
        _ => off(sector, IVec2::ZERO, SECTOR_CELLS),
    })
}

/// Row by row.
pub fn cells_of(sector: IVec2) -> impl Iterator<Item = IVec2> {
    let first = sector * SECTOR_CELLS;
    cells_from(first, first + SECTOR_CELLS - 1)
}

/// Both ends included, row by row.
fn cells_from(first: IVec2, last: IVec2) -> impl Iterator<Item = IVec2> {
    (first.y..=last.y).flat_map(move |y| (first.x..=last.x).map(move |x| IVec2::new(x, y)))
}

/// How far the levels of the piece whose corner is at `from` in a sector are off its heights.
/// That is exact: the heights are the corners of every fold that the finer ground has.
fn off(sector: &Sector, from: IVec2, step: i32) -> [f32; LEVELS] {
    let first = from.y as usize * SECTOR_HEIGHTS + from.x as usize;
    let heights = &sector.heights()[first..];
    let high = |x: usize, y: usize| heights[y * SECTOR_HEIGHTS + x];
    let side = SQUARES * step as usize;
    from_fn(|level| {
        let step = (step as usize) << level;
        if step == 1 {
            return 0.0;
        }
        let mut most = 0.0f32;
        for y in (0..side).step_by(step) {
            for x in (0..side).step_by(step) {
                // The corners of the square, the cut from the second to the third.
                let near = high(x, y);
                let (right, up) = (high(x + step, y), high(x, y + step));
                let far = high(x + step, y + step);
                for dy in 0..=step {
                    for dx in 0..=step {
                        let part = |it: usize| it as f32 / step as f32;
                        let (right_part, up_part) = (part(dx), part(dy));
                        let coarse = if dx + dy < step {
                            near + (right - near) * right_part + (up - near) * up_part
                        } else {
                            far + (up - far) * (1.0 - right_part) + (right - far) * (1.0 - up_part)
                        };
                        most = most.max((coarse - high(x + dx, y + dy)).abs());
                    }
                }
            }
        }
        most
    })
}

/// The vertices of a piece's squares, row by row.
fn grid(terrain: &Terrain, piece: Piece) -> Option<Vec<Vertex3D>> {
    let (from, step) = (piece.corner(), piece.step());
    let places = (0..HEIGHTS * HEIGHTS).map(|i| ((i % HEIGHTS) as i32, (i / HEIGHTS) as i32));
    places
        .map(|place| {
            let place = IVec2::from(place) * step;
            let height = terrain.height(from + place)?;
            let normal = normal(terrain, from + place, height);
            // As the ground rises along x, for the normal is (-rise_x, -rise_y, 1).
            let along_u = Vec3::new(normal.z, 0.0, -normal.x).normalize();
            Some(Vertex3D {
                position: (place.as_vec2() * SPACING).extend(height).to_array(),
                normal: normal.to_array(),
                uv: (place.as_vec2() / SQUARES as f32).to_array(),
                // Below zero, so that a normal map's green goes up the picture, against `v`.
                tangent: along_u.extend(-1.0).to_array(),
                ..Default::default()
            })
        })
        .collect()
}

/// From the heights on both sides, those of the next cell too, so that no edge shows. Where
/// the world ends, from the one side that there is.
fn normal(terrain: &Terrain, at: IVec2, own: f32) -> Vec3 {
    let slope = |step: IVec2| {
        let [before, after] = [terrain.height(at - step), terrain.height(at + step)];
        let sides = before.is_some() as u8 + after.is_some() as u8;
        let rise = after.unwrap_or(own) - before.unwrap_or(own);
        rise / (f32::from(sides.max(1)) * SPACING)
    };
    Vec3::new(-slope(IVec2::X), -slope(IVec2::Y), 1.0).normalize()
}

/// Ridges and hollows of every length, up to some metres high.
#[cfg(test)]
pub(crate) fn rough_height(at: IVec2) -> f32 {
    use crate::engine::utils::run_seed::splitmix64;
    let known = |x: i32, y: i32| {
        let bits = splitmix64((x as u32 as u64) << 32 | y as u32 as u64);
        (bits >> 40) as f32 / (1u64 << 24) as f32 - 0.5
    };
    let of_length = |length: i32| {
        let (square, part) = (
            at.div_euclid(IVec2::splat(length)),
            at.rem_euclid(IVec2::splat(length)),
        );
        let part = part.as_vec2() / length as f32;
        let row = |y: i32| {
            let (left, right) = (known(square.x, y), known(square.x + 1, y));
            left + (right - left) * part.x
        };
        let (low, high) = (row(square.y), row(square.y + 1));
        (low + (high - low) * part.y) * length as f32 * 0.25
    };
    [2, 4, 8, 16, 32, 64].map(of_length).iter().sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::collision::format::{write_chunk, ChunkData, HeightSection};
    use game_shared::collision::heights::ground_under;
    use game_shared::collision::ChunkStore;

    fn height_at(x: i32, y: i32) -> f32 {
        (x * 7 + y * 13).rem_euclid(11) as f32 * 0.3
    }

    fn terrain() -> Terrain {
        let mut terrain = Terrain::default();
        for at in [IVec2::NEG_X, IVec2::ZERO] {
            let from = at * 128;
            let sector = Sector::new("", |x, y| height_at(from.x + x, from.y + y));
            terrain.insert(at, sector);
        }
        terrain
    }

    fn vertex(cell: IVec2, x: usize, y: usize) -> Vertex3D {
        let model = Ground::new(terrain()).model(Piece::Cell(cell));
        model.expect("it has heights").meshes[0].vertices[y * HEIGHTS + x]
    }

    #[test]
    fn a_click_on_a_sector_far_away_meets_the_ground_of_its_cells() {
        let ground = Ground::new(terrain());
        let sector = IVec2::new(-1, 0);
        let far = ground.model(Piece::Sector(sector)).expect("it has heights");
        let cells: Vec<IVec2> = cells_of(sector).collect();
        assert_eq!(far.meshes.len(), cells.len());
        // Whoever looks for it asks first whether the ray meets the box of what is drawn.
        let drawn = ground.mesh(Piece::Sector(sector)).expect("it has heights");
        for mesh in &far.meshes {
            assert!(mesh.aabb_min.z >= drawn.bounds.min.z && mesh.aabb_max.z <= drawn.bounds.max.z);
        }
        for (mesh, cell) in far.meshes.iter().zip(cells) {
            let near = ground.model(Piece::Cell(cell)).expect("it has heights");
            let from = Piece::Cell(cell).origin() - Piece::Sector(sector).origin();
            for (far, near) in mesh.vertices.iter().zip(&near.meshes[0].vertices) {
                let near = Vec3::from(near.position) + from.extend(0.0);
                assert_eq!(Vec3::from(far.position), near);
            }
        }
    }

    #[test]
    fn what_is_drawn_is_what_collides() {
        let cell = IVec2::new(-2, 1);
        let chunk = ChunkData {
            coord: cell,
            local_aabb: ([0.0; 3], [0.0; 3]),
            trimesh: None,
            heights: terrain()
                .cell(cell)
                .map(|heights| HeightSection { flags: 0, heights }),
        };
        let mut store = ChunkStore::new();
        let bytes = write_chunk(&chunk, 0).expect("written");
        store.insert_chunk(&bytes).expect("read");
        let (_, chunk) = store.chunks().next().expect("one");

        let model = Ground::new(terrain())
            .model(Piece::Cell(cell))
            .expect("it has heights");
        let mesh = &model.meshes[0];
        let triangles = mesh.indices.as_chunks::<3>().0;
        assert_eq!(triangles.len(), chunk.num_triangles());
        for (i, corners) in triangles.iter().enumerate() {
            let corners = corners.map(|v| Vec3::from(mesh.vertices[v as usize].position));
            assert_eq!(chunk.triangle_local(i), Some(corners), "{i}");
            // Counter-clockwise from above. In left-handed axes that cross product points down.
            let [a, b, c] = corners;
            assert!((b - a).cross(c - a).z < 0.0, "{corners:?}");
        }
        for vertex in &mesh.vertices {
            let at = Vec3::from(vertex.position);
            assert!(at.distance(mesh.center) <= mesh.radius);
            assert!(at.clamp(mesh.aabb_min, mesh.aabb_max) == at);
        }
    }

    /// Between two cells and between two sectors.
    #[test]
    fn no_edge_shows_between_cells() {
        for west in [IVec2::new(1, 0), IVec2::new(-1, 0)] {
            for y in 0..HEIGHTS {
                let left = vertex(west, SQUARES, y);
                let right = vertex(west + IVec2::X, 0, y);
                assert_eq!(left.position[2], right.position[2]);
                assert_eq!(left.normal, right.normal);
            }
        }
    }

    #[test]
    fn a_normal_is_that_of_the_slope() {
        let normal = |cell, x, y| Vec3::from(vertex(cell, x, y).normal);
        let slope = |rise_x: f32, rise_y: f32| Vec3::new(-rise_x, -rise_y, 1.0).normalize();
        let rise = |a: (i32, i32), b: (i32, i32)| height_at(b.0, b.1) - height_at(a.0, a.1);
        // In a cell, over the edge of a sector, and at the corner where the world ends.
        let inside = slope(rise((4, 6), (6, 6)) / 4.0, rise((5, 5), (5, 7)) / 4.0);
        assert!(normal(IVec2::ZERO, 5, 6).distance(inside) < 1e-6);
        let edge = slope(rise((-1, 6), (1, 6)) / 4.0, rise((0, 5), (0, 7)) / 4.0);
        assert!(normal(IVec2::ZERO, 0, 6).distance(edge) < 1e-6);
        let corner = slope(
            rise((127, 128), (128, 128)) / 2.0,
            rise((128, 127), (128, 128)) / 2.0,
        );
        assert!(normal(IVec2::new(3, 3), SQUARES, SQUARES).distance(corner) < 1e-6);
    }

    #[test]
    fn a_tangent_goes_with_u_and_what_the_shader_makes_of_it_against_v() {
        let vertex = vertex(IVec2::ZERO, 5, 6);
        let normal = Vec3::from(vertex.normal);
        let rise = height_at(6, 6) - height_at(4, 6);
        let along_u = Vec3::new(4.0, 0.0, rise).normalize();
        let [x, y, z, w] = vertex.tangent;
        assert!(Vec3::new(x, y, z).distance(along_u) < 1e-6);
        assert!((normal.cross(along_u) * w).y < 0.0 && w == -1.0);
    }

    /// Two sectors by two around the origin, with ridges and hollows of every length.
    fn rough() -> Terrain {
        let mut terrain = Terrain::default();
        for at in [(-1, -1), (0, -1), (-1, 0), (0, 0)].map(IVec2::from) {
            terrain.insert(
                at,
                Sector::new("", |x, y| rough_height(at * 128 + IVec2::new(x, y))),
            );
        }
        terrain
    }

    /// Every piece of [`rough`].
    fn pieces() -> impl Iterator<Item = Piece> {
        let square =
            |side: i32| (0..side * side).map(move |i| IVec2::new(i % side, i / side) - side / 2);
        square(2)
            .map(Piece::Sector)
            .chain(square(8).map(Piece::Cell))
    }

    #[test]
    fn the_full_level_of_a_cell_is_what_collides() {
        let ground = Ground::new(terrain());
        let cell = IVec2::new(-2, 1);
        let mesh = ground.mesh(Piece::Cell(cell)).expect("it has heights");
        let model = ground.model(Piece::Cell(cell)).expect("it has heights");
        let collides = &model.meshes[0].indices;
        assert_eq!(mesh.levels[0][..collides.len()], collides[..]);
        let place = |vertex: &Vertex3D| vertex.position;
        assert!(mesh
            .vertices
            .iter()
            .zip(&model.meshes[0].vertices)
            .all(|(a, b)| place(a) == place(b)));
        assert_eq!(mesh.errors[0], 0.0);
        let triangles = mesh.levels.each_ref().map(|it| it.len() / 3);
        assert_eq!(triangles, [2048 + 256, 512 + 128, 128 + 64, 32 + 32]);
    }

    #[test]
    fn a_sector_has_every_fourth_height_and_the_full_normals() {
        let ground = Ground::new(rough());
        let sector = ground.mesh(Piece::Sector(IVec2::NEG_ONE)).expect("there");
        let cell = ground.mesh(Piece::Cell(IVec2::new(-3, -4))).expect("there");
        assert_eq!(Piece::Sector(IVec2::NEG_ONE).origin(), Vec2::splat(-256.0));
        // The same place, 72 m and 16 m into the sector.
        let (far, near) = (
            &sector.vertices[2 * HEIGHTS + 9],
            &cell.vertices[8 * HEIGHTS + 4],
        );
        assert_eq!(far.position, [72.0, 16.0, near.position[2]]);
        assert_eq!((far.normal, far.tangent), (near.normal, near.tangent));
        // The picture on it goes on, a whole one for each cell.
        assert_eq!(far.uv, [near.uv[0] + 1.0, near.uv[1]]);
    }

    /// How high a level of a piece is at a place in metres from its corner.
    fn level_at(terrain: &Terrain, piece: Piece, level: usize, place: Vec2) -> f32 {
        let step = piece.step() << level;
        let last = SQUARES as i32 * piece.step();
        let high = |square: IVec2| {
            // The triangle beyond an edge counts nothing at the edge itself.
            let at = (square * step).min(IVec2::splat(last));
            terrain.height(piece.corner() + at)
        };
        ground_under(place / step as f32, high).expect("in the world")
    }

    #[test]
    fn a_height_changes_the_pieces_that_read_it_or_whose_skirt_reaches_deeper() {
        let before = Ground::new(rough());
        let changed = |at: (i32, i32), by: f32| {
            let mut heights = before.heights().clone();
            let old = heights.height(at.into()).expect("ground");
            heights.set(at.into(), old + by);
            let after = before.with(heights);
            assert_eq!(after, Ground::new(after.heights().clone()));
            let difference = after.difference(&before);
            let is_other = |piece: &Piece| after.is_other(&before, &difference, *piece);
            let changed: Vec<Piece> = pieces().filter(is_other).collect();
            for piece in pieces().filter(|it| !changed.contains(it)) {
                let mesh = |ground: &Ground| {
                    let mesh = ground.mesh(piece).expect("there");
                    let places: Vec<_> = mesh.vertices.iter().map(|it| it.position).collect();
                    let normals: Vec<_> = mesh.vertices.iter().map(|it| it.normal).collect();
                    (
                        places,
                        normals,
                        mesh.errors,
                        mesh.bounds.min,
                        mesh.bounds.max,
                    )
                };
                assert!(mesh(&before) == mesh(&after), "{piece:?}");
            }
            changed
        };
        let own = |cells: &[(i32, i32)]| {
            let cells = cells.iter().map(|at| Piece::Cell((*at).into()));
            cells
                .chain([Piece::Sector(IVec2::ZERO)])
                .collect::<HashSet<_>>()
        };
        let found: HashSet<_> = changed((48, 48), 0.001).into_iter().collect();
        assert!(
            own(&[(1, 1)]).is_subset(&found) && found.len() < 12,
            "{found:?}"
        );
        // One step beside an edge, both sides read it.
        let found: HashSet<_> = changed((33, 48), 0.001).into_iter().collect();
        assert!(own(&[(0, 1), (1, 1)]).is_subset(&found), "{found:?}");
        // A tower in the middle of a cell, which its neighbours' skirts have to reach under.
        assert!(changed((48, 48), 100.0).len() > 9);
        assert!(changed((48, 48), 0.0).is_empty());
    }

    #[test]
    fn an_error_is_the_largest_that_a_level_has() {
        let ground = Ground::new(rough());
        for piece in pieces() {
            let side = SQUARES as i32 * piece.step();
            for (level, error) in ground
                .errors(piece)
                .expect("measured")
                .into_iter()
                .enumerate()
            {
                let places = (0..=side).flat_map(|y| (0..=side).map(move |x| IVec2::new(x, y)));
                let off = places.map(|at| {
                    let level = level_at(ground.heights(), piece, level, at.as_vec2() * SPACING);
                    (level
                        - ground
                            .heights()
                            .height(piece.corner() + at)
                            .expect("in the world"))
                    .abs()
                });
                let most = off.fold(0.0, f32::max);
                assert!(
                    (most - error).abs() < 1e-3,
                    "{piece:?}, level {level}: {error}, not {most}"
                );
            }
        }
    }

    /// Whatever two levels meet along an edge.
    fn assert_skirts_close(ground: &Ground, pieces: &[Piece]) {
        let mut edges = 0;
        for (&own, &other) in pieces
            .iter()
            .flat_map(|a| pieces.iter().map(move |b| (a, b)))
        {
            // A sector is never beside its own cells.
            if own == other || (own.step() != other.step() && own.sector() == other.sector()) {
                continue;
            }
            let skirt = ground.skirt(own).expect("measured");
            let ends = |it: Piece| (it.corner(), it.corner() + SQUARES as i32 * it.step());
            let ((own_min, own_max), (min, max)) = (ends(own), ends(other));
            let (from, to) = (own_min.max(min), own_max.min(max));
            // An edge or a corner in common.
            if (to - from).min_element() != 0 {
                continue;
            }
            edges += 1;
            for y in from.y..=to.y {
                for x in from.x..=to.x {
                    let at = IVec2::new(x, y);
                    let high = |piece: Piece, level: usize| {
                        level_at(
                            ground.heights(),
                            piece,
                            level,
                            (at - piece.corner()).as_vec2() * SPACING,
                        )
                    };
                    let highest = (0..LEVELS).map(|it| high(own, it)).fold(f32::MIN, f32::max);
                    let lowest = (0..LEVELS)
                        .map(|it| high(other, it))
                        .fold(f32::MAX, f32::min);
                    assert!(
                        highest - skirt <= lowest + 1e-3,
                        "{own:?} and {other:?} at {at}"
                    );
                }
            }
        }
        assert!(edges > 0);
    }

    #[test]
    fn a_skirt_reaches_down_to_whatever_is_beside_it() {
        assert_skirts_close(&Ground::new(rough()), &pieces().collect::<Vec<_>>());
    }

    /// Of a sector: level 2 is off by 1.5 m at its edge, and level 3 only by 1.
    #[test]
    fn a_skirt_reaches_as_deep_as_the_worst_level_and_not_as_the_coarsest() {
        let along = [0.0f32, 1.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let mut terrain = Terrain::default();
        for at in [IVec2::ZERO, IVec2::X] {
            terrain.insert(
                at,
                Sector::new("", |x, y| {
                    let away = (x + at.x * 128 - 128).abs();
                    let (from, part) = ((y / 8).min(7) as usize, y as f32 / 8.0);
                    let along = along.get(from..from + 2).map_or(0.0, |it| {
                        it[0] + (it[1] - it[0]) * (part - from as f32).min(1.0)
                    });
                    along * (1.0 - away as f32 / 8.0).max(0.0)
                }),
            );
        }
        let ground = Ground::new(terrain);
        let [_, _, second, third] = ground.errors(Piece::Sector(IVec2::ZERO)).expect("measured");
        assert!(second > third, "{second} and {third}");
        let cells = (0..4).map(|y| Piece::Cell(IVec2::new(4, y)));
        let pieces: Vec<_> = cells.chain([Piece::Sector(IVec2::ZERO)]).collect();
        assert_skirts_close(&ground, &pieces);
    }

    #[test]
    fn a_skirt_hangs_from_the_edge_with_its_front_outside() {
        let ground = Ground::new(rough());
        let mesh = ground.mesh(Piece::Cell(IVec2::ZERO)).expect("there");
        let middle = Vec3::from(mesh.vertices[HEIGHTS * HEIGHTS / 2].position);
        for (level, indices) in mesh.levels.iter().enumerate() {
            let squares = (SQUARES >> level).pow(2);
            for corners in indices[squares * 6..].as_chunks::<3>().0 {
                let [a, b, c] = corners.map(|i| Vec3::from(mesh.vertices[i as usize].position));
                let into = (b - a).cross(c - a);
                assert!(into.dot((middle - a).with_z(0.0)) > 0.0);
            }
        }
    }
}
