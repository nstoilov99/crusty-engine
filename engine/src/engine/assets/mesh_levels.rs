//! Coarser levels of a mesh: lists of indices over its own vertices, and how far each is off.
//!
//! Corners go one at a time, each into a neighbour, and always the one that leaves the surface
//! nearest to the whole mesh's: at its farthest, not on average, since that decides from how
//! far a level can be shown. A corner that has several vertices, for a seam of the texture or
//! a hard edge, moves only along that seam, and one on a border along the border. So both
//! stay, and a corner where more than two parts meet never goes.
//!
//! A level of [`FEW`] triangles at most keeps no seams: with a box's eight corners held it would
//! be a box.

use super::model_loader::{LoadedMesh, Model};
use crate::engine::math::Aabb;
use crate::engine::rendering::rendering_3d::Vertex3D;
use glam::{Vec2, Vec3};
use rapier3d::parry::math::Point;
use rapier3d::parry::query::PointQuery;
use rapier3d::parry::shape::{Polyline, TriMesh, Triangle};
use rayon::prelude::*;
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

/// The whole mesh, and three coarser ones.
pub const LEVELS: usize = 4;
/// Each has at most one in so many of the triangles of the one before.
const STEP: usize = 4;
/// Fewer than these are not worth a level of their own.
const LEAST: usize = 12;
/// What a level that would have hardly more has instead. It is for what is a few pixels wide,
/// and there are thousands of those.
const FEW: usize = 16;
/// How many pixels wide something is at the most when it is drawn without its seams.
const SMALL: f32 = 8.0;
/// How much a move costs for each metre that it is long, so that a flat place does not end up
/// as slivers.
const LONG: f32 = 0.03;
/// A corner with more triangles than this stays as it is: what a move there costs to work out
/// grows with the square of it.
const MANY: usize = 128;

/// What [`mesh_levels`] makes.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshLevels {
    /// From fine to coarse, without the whole mesh. None that would not save anything.
    pub coarse: [Vec<u32>; LEVELS - 1],
    /// How far each is off the whole mesh at the farthest, in its own metres. That of a level
    /// without triangles is infinite, and that of the whole mesh 0.
    pub errors: [f32; LEVELS],
}

impl Default for MeshLevels {
    fn default() -> Self {
        let mut errors = [f32::INFINITY; LEVELS];
        errors[0] = 0.0;
        Self {
            coarse: Default::default(),
            errors,
        }
    }
}

impl Model {
    /// Of each of its meshes: those it has, or new ones. `None` for a mesh that bends: its
    /// coarser levels are for shadows alone (`shadow_mesh`).
    pub fn levels(&self) -> Vec<Option<Cow<'_, MeshLevels>>> {
        let has_none = |mesh: &&LoadedMesh| mesh.levels.is_none() && mesh.skinning.is_none();
        let shared = match self.meshes.iter().any(|it| has_none(&it)) {
            true => self.shared_places(),
            false => HashSet::new(),
        };
        let levels = self.meshes.par_iter().map(|mesh| match &mesh.levels {
            _ if mesh.skinning.is_some() => None,
            Some(levels) => Some(Cow::Borrowed(levels)),
            None => {
                let made = levels_beside(&mesh.vertices, &mesh.indices, &shared);
                Some(Cow::Owned(made))
            }
        });
        levels.collect()
    }

    /// Where two of its meshes meet, as those of two materials do. Each has levels of its own, so
    /// what they share has to stay, or there would be a crack.
    fn shared_places(&self) -> HashSet<PlaceKey> {
        let mut owners = HashMap::new();
        let mut shared = HashSet::new();
        for (i, mesh) in self.meshes.iter().enumerate() {
            // Not all of its vertices: a file can have one list of them for all of its meshes.
            let used = mesh.indices.iter();
            for vertex in used.filter_map(|&i| mesh.vertices.get(i as usize)) {
                let key = place_key(vertex);
                if *owners.entry(key).or_insert(i) != i {
                    shared.insert(key);
                }
            }
        }
        shared
    }
}

type PlaceKey = [u32; 3];

/// Without the sign of a zero.
fn place_key(vertex: &Vertex3D) -> PlaceKey {
    vertex.position.map(|x| (x + 0.0).to_bits())
}

/// Up to three coarser levels of a mesh that does not bend. None for a broken one.
pub fn mesh_levels(vertices: &[Vertex3D], indices: &[u32]) -> MeshLevels {
    levels_beside(vertices, indices, &HashSet::new())
}

/// The corners at the places of `fixed` stay in every level.
fn levels_beside(vertices: &[Vertex3D], indices: &[u32], fixed: &HashSet<PlaceKey>) -> MeshLevels {
    crate::profile_function!();
    let mut levels = MeshLevels::default();
    let triangles = indices.as_chunks::<3>().0;
    // parry panics where a distance is not a number.
    let is_far = |vertex: &Vertex3D| !vertex.position.iter().all(|x| x.abs() < 1e9);
    let is_broken = |&i: &u32| vertices.get(i as usize).is_none_or(is_far);
    if triangles.len() < 2 * LEAST || indices.iter().any(is_broken) {
        return levels;
    }
    let Some(whole) = Surface::new(vertices, triangles) else {
        return levels;
    };
    let mut shape = Shape::new(vertices, triangles, fixed);
    let border = shape.border();
    let (mut finer, mut aim) = (triangles.len(), triangles.len());
    for level in 1..LEVELS {
        aim = match (aim / STEP).max(LEAST) {
            aim if aim < 2 * LEAST => aim.min(FEW),
            aim => aim,
        };
        shape.keeps_seams = aim > FEW;
        shape.reduce_to(aim, &whole);
        let left = shape.left();
        // It is worth a level only if it saves a good part.
        if left.is_empty() || left.len() * 3 > finer * 2 {
            continue;
        }
        let Some(coarse) = Surface::new(vertices, &left) else {
            continue;
        };
        let mut off = whole.off(&coarse).max(coarse.off(&whole));
        // A gap that closes is no farther from the surface than half of its width.
        off = off.max(border_off(&border, &shape.border(), whole.apart()));
        if !shape.keeps_seams {
            // The shape can be right where the texture is not, so it is for small things alone.
            off = off.max(whole.longest() / SMALL);
        }
        if !off.is_finite() {
            continue;
        }
        finer = left.len();
        levels.errors[level] = off;
        levels.coarse[level - 1] = left.into_flattened();
    }
    levels
}

/// One corner into another, and what it costs. The cheapest is the greatest, and of two that
/// cost the same the first, so that every system makes the same.
struct Move {
    cost: f32,
    from: usize,
    into: usize,
    /// Of both corners when the cost was worked out, or `None` for one that can only be higher.
    age: Option<[u32; 2]>,
}

impl Ord for Move {
    fn cmp(&self, other: &Self) -> Ordering {
        let key = |it: &Self| (it.from, it.into, it.age);
        (other.cost.total_cmp(&self.cost)).then(key(other).cmp(&key(self)))
    }
}
impl PartialOrd for Move {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Move {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Move {}

/// A mesh that loses its corners. A corner is a place, and all vertices that are there.
struct Shape<'a> {
    vertices: &'a [Vertex3D],
    /// By vertex.
    corner_of: Vec<usize>,
    /// These by corner. What it has around it: the triangles.
    places: Vec<Vec3>,
    is_fixed: Vec<bool>,
    around: Vec<Vec<usize>>,
    /// Goes up when a triangle there changes.
    ages: Vec<u32>,
    /// How far the seam or border there has come off its course at the most.
    slips: Vec<f32>,
    /// These by triangle. `None` for one that is gone.
    triangles: Vec<Option<[u32; 3]>>,
    /// The corners that are gone and nearest to it.
    gone: Vec<Vec<usize>>,
    count: usize,
    keeps_seams: bool,
}

impl<'a> Shape<'a> {
    fn new(vertices: &'a [Vertex3D], triangles: &[[u32; 3]], fixed: &HashSet<PlaceKey>) -> Self {
        let mut numbers = HashMap::new();
        let (mut places, mut is_fixed) = (Vec::new(), Vec::new());
        let corner_of = vertices.iter().map(|vertex| {
            let key = place_key(vertex);
            *numbers.entry(key).or_insert_with(|| {
                places.push(Vec3::from(vertex.position));
                is_fixed.push(fixed.contains(&key));
                places.len() - 1
            })
        });
        let corner_of = corner_of.collect();
        // Some files give each triangle vertices of its own. One that looks like another is no seam;
        // the tangents of two triangles are never quite alike.
        let mut looks = HashMap::new();
        let first_alike: Vec<u32> = (0..)
            .zip(vertices)
            .map(|(i, vertex)| {
                let look = (vertex.normal, vertex.uv, vertex.tangent[3].signum());
                let bits = |x: f32| (x + 0.0).to_bits();
                let look = (look.0.map(bits), look.1.map(bits), bits(look.2));
                *looks.entry((place_key(vertex), look)).or_insert(i)
            })
            .collect();
        let mut shape = Self {
            vertices,
            corner_of,
            is_fixed,
            around: vec![Vec::new(); places.len()],
            ages: vec![0; places.len()],
            slips: vec![0.0; places.len()],
            places,
            triangles: Vec::with_capacity(triangles.len()),
            gone: vec![Vec::new(); triangles.len()],
            count: 0,
            keeps_seams: true,
        };
        for triangle in triangles {
            let triangle = triangle.map(|i| first_alike[i as usize]);
            let corners @ [a, b, c] = shape.corners(triangle);
            if a == b || b == c || c == a {
                continue;
            }
            for corner in corners {
                shape.around[corner].push(shape.triangles.len());
            }
            shape.triangles.push(Some(triangle));
            shape.count += 1;
        }
        shape
    }

    fn corners(&self, triangle: [u32; 3]) -> [usize; 3] {
        triangle.map(|i| self.corner_of[i as usize])
    }

    fn triangles_at(&self, corner: usize) -> impl Iterator<Item = (usize, [u32; 3])> + '_ {
        let all = self.around[corner].iter();
        all.filter_map(|&i| Some((i, self.triangles[i]?)))
    }

    /// Those that have both.
    fn beside(&self, a: usize, b: usize) -> impl Iterator<Item = [u32; 3]> + '_ {
        let all = self.triangles_at(a).map(|it| it.1);
        all.filter(move |it| self.corners(*it).contains(&b))
    }

    /// Of their numbers, in order.
    fn neighbours(&self, corner: usize) -> Vec<usize> {
        let all = self.triangles_at(corner);
        let all = all.flat_map(|it| self.corners(it.1));
        let mut all: Vec<_> = all.filter(|it| *it != corner).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The vertex of a triangle that is at this corner.
    fn vertex_at(&self, triangle: [u32; 3], corner: usize) -> Option<u32> {
        let at = |i: &u32| self.corner_of[*i as usize] == corner;
        triangle.into_iter().find(at)
    }

    /// Whether the surface ends there, or its texture or its light does not go on past `from`.
    fn is_edge_of_a_part(&self, from: usize, to: usize) -> bool {
        let mut sides = self.beside(from, to).map(|it| self.vertex_at(it, from));
        match (sides.next(), sides.next(), sides.next()) {
            (Some(one), Some(other), None) => self.keeps_seams && one != other,
            _ => true,
        }
    }

    /// Which vertex takes the place of each that `from` has when it goes into `into`. `None`
    /// if that is not possible without tearing a seam, a border or the surface itself.
    fn takers(&self, from: usize, into: usize) -> Option<Vec<(u32, u32)>> {
        let most = self.around[from].len().max(self.around[into].len());
        if self.is_fixed[from] || most > MANY {
            return None;
        }
        let beside: Vec<_> = self.beside(from, into).collect();
        if beside.is_empty() || beside.len() > 2 {
            return None;
        }
        let own = self.neighbours(from);
        // One on an edge of a part goes along that edge.
        let is_edge = |it: &usize| self.is_edge_of_a_part(from, *it);
        let edges = own.iter().filter(|it| is_edge(it)).count();
        if edges > 0 && (edges != 2 || !is_edge(&into)) {
            return None;
        }
        // Otherwise two sheets would lie on each other, or hang together at one edge.
        let others = self.neighbours(into);
        let common = own.iter().filter(|it| others.contains(it)).count();
        if common != beside.len() {
            return None;
        }

        // Nor may one that stays have the corners of one that is there: of four corners with a
        // triangle on each side, two on each other would be left.
        let moved = |it: usize| if it == from { into } else { it };
        let stays = |it: &[usize; 3]| !it.contains(&into);
        let own = self.triangles_at(from).map(|it| self.corners(it.1));
        for mut corners in own.filter(stays).map(|it| it.map(moved)) {
            corners.sort_unstable();
            let is_there = |(_, it): (usize, [u32; 3])| {
                let mut other = self.corners(it);
                other.sort_unstable();
                other == corners
            };
            if self.triangles_at(into).any(is_there) {
                return None;
            }
        }

        let mut takers: Vec<(u32, u32)> = Vec::new();
        for (_, triangle) in self.triangles_at(from) {
            let vertex = self.vertex_at(triangle, from)?;
            if takers.iter().any(|taker| taker.0 == vertex) {
                continue;
            }
            let taker = match self.keeps_seams {
                true => {
                    let own = beside.iter().filter(|it| it.contains(&vertex));
                    let mut own = own.map(|it| self.vertex_at(*it, into));
                    // Without one its part would be torn off, and with two it is a seam's end.
                    let taker = own.next()??;
                    if own.any(|other| other != Some(taker)) {
                        return None;
                    }
                    taker
                }
                false => self.most_alike(vertex, into)?,
            };
            takers.push((vertex, taker));
        }
        Some(takers)
    }

    /// Of those at a corner.
    fn most_alike(&self, vertex: u32, corner: usize) -> Option<u32> {
        let all = self.triangles_at(corner);
        let all = all.filter_map(|it| self.vertex_at(it.1, corner));
        let own = &self.vertices[vertex as usize];
        let off = |i: &u32| {
            let other = &self.vertices[*i as usize];
            Vec3::from(own.normal).distance_squared(other.normal.into())
                + Vec2::from(own.uv).distance_squared(other.uv.into())
        };
        all.min_by(|a, b| off(a).total_cmp(&off(b)).then(a.cmp(b)))
    }

    /// The triangles that stay when `from` goes into `into`, as they are then. `None` if one
    /// would turn around, or become a line.
    fn after(&self, from: usize, into: usize) -> Option<Vec<(usize, Triangle)>> {
        let mut after = Vec::new();
        for (i, triangle) in self.triangles_at(from) {
            let corners = self.corners(triangle);
            if corners.contains(&into) {
                continue;
            }
            let before = corners.map(|it| self.places[it]);
            let moved = corners.map(|it| self.places[if it == from { into } else { it }]);
            let [old, new] = [before, moved].map(|[a, b, c]| (b - a).cross(c - a));
            if new.dot(old) <= 0.2 * new.length() * old.length() {
                return None;
            }
            let [a, b, c] = moved.map(|it| Point::from(it.to_array()));
            after.push((i, Triangle::new(a, b, c)));
        }
        Some(after)
    }

    /// The nearest of these triangles to a corner that is gone, and how far it is.
    fn nearest(&self, corner: usize, triangles: &[(usize, Triangle)]) -> Option<(f32, usize)> {
        let at = Point::from(self.places[corner].to_array());
        let off = |(i, it): &(usize, Triangle)| (it.distance_to_local_point(&at, false), *i);
        // It is no number for a triangle that is too small to work with.
        let all = triangles.iter().map(off).filter(|it| it.0.is_finite());
        all.min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// How far the edge of a part comes off its course.
    fn slip(&self, from: usize, into: usize) -> f32 {
        let own = self.neighbours(from).into_iter();
        let mut before = own.filter(|&it| it != into && self.is_edge_of_a_part(from, it));
        let Some(before) = before.next() else {
            return 0.0;
        };
        let [at, a, b] = [from, before, into].map(|it| self.places[it]);
        let along = b - a;
        let part = (at - a).dot(along) / along.length_squared().max(f32::MIN_POSITIVE);
        self.slips[from] + at.distance(a + along * part.clamp(0.0, 1.0))
    }

    /// How far off the whole surface the new one is. `None` if it would fold.
    fn cost(&self, from: usize, into: usize, whole: &Surface) -> Option<f32> {
        let after = self.after(from, into)?;
        let mut most = self.slip(from, into);
        let long = self.long(from, into);
        let gone = self.triangles_at(from).flat_map(|it| &self.gone[it.0]);
        for corner in gone.copied().chain([from]) {
            most = most.max(self.nearest(corner, &after)?.0);
        }
        // And from the new surface to the whole. The edges around it have not moved, and each
        // from its middle is that of two triangles.
        let into = self.places[into];
        for (_, triangle) in &after {
            let corners = triangle.vertices().map(|it| Vec3::new(it.x, it.y, it.z));
            let next = match corners.iter().position(|it| *it == into) {
                Some(i) => corners[(i + 1) % 3],
                None => continue,
            };
            let center = (corners[0] + corners[1] + corners[2]) / 3.0;
            most = most.max(whole.distance(center));
            most = most.max(whole.distance((into + next) * 0.5));
        }
        Some(most + long).filter(|cost| cost.is_finite())
    }

    fn long(&self, from: usize, into: usize) -> f32 {
        self.places[from].distance(self.places[into]) * LONG
    }

    fn reduce_to(&mut self, count: usize, whole: &Surface) {
        // Each at the least that it can cost: most never come to be worked out.
        let guess = |shape: &Self, from: usize, into: usize| Move {
            cost: shape.long(from, into),
            from,
            into,
            age: None,
        };
        let mut moves = BinaryHeap::new();
        let mut last = None;
        while self.count > count {
            let Some(Move {
                from, into, age, ..
            }) = moves.pop()
            else {
                // What was not possible may be, once others are gone. Not for a few of many.
                let before = last.replace(self.count);
                if before.is_some_and(|before| before - self.count <= before / 100) {
                    return;
                }
                for from in 0..self.places.len() {
                    let all = self.neighbours(from).into_iter();
                    moves.extend(all.map(|into| guess(self, from, into)));
                }
                continue;
            };
            let Some(takers) = self.takers(from, into) else {
                continue;
            };
            let now = Some([self.ages[from], self.ages[into]]);
            if age != now {
                if let Some(cost) = self.cost(from, into, whole) {
                    moves.push(Move {
                        cost,
                        from,
                        into,
                        age: now,
                    });
                }
                continue;
            }
            self.go(from, into, &takers);
            for other in self.neighbours(into) {
                self.ages[other] += 1;
                moves.extend([guess(self, into, other), guess(self, other, into)]);
            }
        }
    }

    fn go(&mut self, from: usize, into: usize, takers: &[(u32, u32)]) {
        let Some(after) = self.after(from, into) else {
            return;
        };
        self.slips[into] = self.slips[into].max(self.slip(from, into));
        let mut gone = vec![from];
        for i in std::mem::take(&mut self.around[from]) {
            gone.append(&mut self.gone[i]);
            let Some(mut triangle) = self.triangles[i] else {
                continue;
            };
            if self.corners(triangle).contains(&into) {
                self.triangles[i] = None;
                self.count -= 1;
                continue;
            }
            for vertex in &mut triangle {
                if let Some(taker) = takers.iter().find(|taker| taker.0 == *vertex) {
                    *vertex = taker.1;
                }
            }
            self.triangles[i] = Some(triangle);
            self.around[into].push(i);
        }
        for corner in gone {
            if let Some((_, i)) = self.nearest(corner, &after) {
                self.gone[i].push(corner);
            }
        }
        let triangles = &self.triangles;
        self.around[into].retain(|&i| triangles[i].is_some());
        self.ages[from] += 1;
        self.ages[into] += 1;
    }

    fn left(&self) -> Vec<[u32; 3]> {
        self.triangles.iter().flatten().copied().collect()
    }

    /// The edges with a triangle on one side only.
    fn border(&self) -> Option<Polyline> {
        let all = self.triangles.iter().flatten();
        let all = all.flat_map(|it| {
            let [a, b, c] = self.corners(*it);
            [[a, b], [b, c], [c, a]].map(|[a, b]| [a.min(b), a.max(b)])
        });
        let mut all: Vec<_> = all.collect();
        all.sort_unstable();
        let alone = all.chunk_by(|a, b| a == b).filter(|it| it.len() == 1);
        let places = alone.flat_map(|it| it[0].map(|i| Point::from(self.places[i].to_array())));
        let places: Vec<_> = places.collect();
        let own: Vec<_> = (0..places.len() as u32).collect();
        (!own.is_empty()).then(|| Polyline::new(places, Some(own.as_chunks::<2>().0.to_vec())))
    }
}

/// How far two borders are from each other at the farthest, of points so far `apart`.
fn border_off(one: &Option<Polyline>, other: &Option<Polyline>, apart: f32) -> f32 {
    let (one, other) = match (one, other) {
        (Some(one), Some(other)) => (one, other),
        (None, None) => return 0.0,
        _ => return f32::INFINITY,
    };
    let mut most = 0.0f32;
    for (from, to) in [(one, other), (other, one)] {
        for edge in from.segments() {
            let parts = (edge.length() / apart).ceil().clamp(2.0, 64.0) as u32;
            for i in 0..=parts {
                let at = edge.a + (edge.b - edge.a) * (i as f32 / parts as f32);
                most = most.max(to.distance_to_local_point(&at, false));
            }
        }
    }
    most
}

/// The triangles of a level, to measure from.
struct Surface {
    mesh: TriMesh,
    bounds: Aabb,
}

impl Surface {
    fn new(vertices: &[Vertex3D], triangles: &[[u32; 3]]) -> Option<Self> {
        let place = |i: u32| Point::from(vertices[i as usize].position);
        let points: Vec<_> = triangles.iter().flatten().map(|&i| place(i)).collect();
        let bounds = Aabb::from_points(points.iter().map(|it| Vec3::new(it.x, it.y, it.z)));
        let own = (0..points.len() as u32).collect::<Vec<_>>();
        let mesh = TriMesh::new(points, own.as_chunks::<3>().0.to_vec()).ok()?;
        Some(Self { mesh, bounds })
    }

    fn longest(&self) -> f32 {
        self.bounds.half_extents().max_element() * 2.0
    }

    /// Infinite where parry finds no number, as beside triangles that are too small for it. Its
    /// `distance_to_local_point` panics there.
    fn distance(&self, at: Vec3) -> f32 {
        let at = Point::from(at.to_array());
        let nearest = (self.mesh).project_local_point_with_max_dist(&at, false, f32::MAX);
        // One on a triangle, but for the rounding, is not off at all.
        let distance = nearest.map(|it| match it.is_inside {
            true => 0.0,
            false => (it.point - at).norm(),
        });
        distance
            .filter(|it| it.is_finite())
            .unwrap_or(f32::INFINITY)
    }

    /// How far apart the points are that are measured.
    fn apart(&self) -> f32 {
        (self.bounds.half_extents().length() * 2.0 / 64.0).max(1e-6)
    }

    /// How far a point of this surface is from the other at the most: of points close enough
    /// together that one between them is hardly farther off.
    fn off(&self, other: &Self) -> f32 {
        let apart = self.apart();
        // Of many long ones, as grass has, fewer: some two million points in all.
        let most_parts = (4e6 / self.mesh.num_triangles() as f32).sqrt();
        let most_parts = most_parts.clamp(2.0, 64.0);
        let mut most = 0.0f32;
        for triangle in self.mesh.triangles() {
            let [a, b, c] =
                [triangle.a, triangle.b, triangle.c].map(|it| Vec3::new(it.x, it.y, it.z));
            let longest = a.distance(b).max(b.distance(c)).max(c.distance(a));
            // An edge can cross a gap that has both of its ends on the other side.
            let parts = (longest / apart).ceil().clamp(2.0, most_parts) as u32;
            for i in 0..=parts {
                for j in 0..=parts - i {
                    let (u, v) = (i as f32 / parts as f32, j as f32 / parts as f32);
                    let at = a + (b - a) * u + (c - a) * v;
                    most = most.max(other.distance(at));
                }
            }
        }
        most
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vertex(position: Vec3, uv: [f32; 2]) -> Vertex3D {
        Vertex3D {
            position: position.to_array(),
            normal: position.try_normalize().unwrap_or(Vec3::Z).to_array(),
            uv,
            ..Default::default()
        }
    }

    fn mesh_of(vertices: Vec<Vertex3D>, indices: Vec<u32>) -> LoadedMesh {
        LoadedMesh {
            vertices,
            indices,
            material_index: None,
            center: Vec3::ZERO,
            radius: 0.0,
            aabb_min: Vec3::ZERO,
            aabb_max: Vec3::ZERO,
            skinning: None,
            levels: None,
        }
    }

    /// Squares of `side` by `side`, each vertex where `at` puts it.
    fn grid(side: u32, first: u32, at: impl Fn(u32, u32) -> Vertex3D) -> (Vec<Vertex3D>, Vec<u32>) {
        let all = (0..=side).flat_map(|y| (0..=side).map(move |x| (x, y)));
        let vertices = all.map(|(x, y)| at(x, y)).collect();
        let squares = (0..side).flat_map(|y| (0..side).map(move |x| first + y * (side + 1) + x));
        let up = side + 1;
        let indices = squares.flat_map(|a| [a, a + 1, a + up, a + 1, a + up + 1, a + up]);
        (vertices, indices.collect())
    }

    /// Of radius 1, with a seam from pole to pole.
    fn ball(columns: u32, rows: u32) -> (Vec<Vertex3D>, Vec<u32>) {
        let mut vertices = Vec::new();
        for row in 0..=rows {
            for column in 0..=columns {
                let (u, v) = (column as f32 / columns as f32, row as f32 / rows as f32);
                let (around, down) = (
                    (column % columns) as f32 / columns as f32 * std::f32::consts::TAU,
                    v * std::f32::consts::PI,
                );
                let wide = if row % rows == 0 { 0.0 } else { down.sin() };
                let at = Vec3::new(around.cos() * wide, around.sin() * wide, down.cos());
                vertices.push(vertex(at, [u, v]));
            }
        }
        let mut indices = Vec::new();
        for row in 0..rows {
            for column in 0..columns {
                let a = row * (columns + 1) + column;
                let [b, c, d] = [a + 1, a + columns + 1, a + columns + 2];
                if row > 0 {
                    indices.extend([a, b, c]);
                }
                if row + 1 < rows {
                    indices.extend([b, d, c]);
                }
            }
        }
        (vertices, indices)
    }

    fn area(vertices: &[Vertex3D], indices: &[u32]) -> f32 {
        let triangles = indices.as_chunks::<3>().0.iter();
        let areas = triangles.map(|triangle| {
            let [a, b, c] = triangle.map(|i| Vec3::from(vertices[i as usize].position));
            (b - a).cross(c - a).z * 0.5
        });
        areas.sum()
    }

    #[test]
    fn each_level_has_a_quarter_of_the_triangles_and_a_measured_error() {
        let (vertices, indices) = ball(25, 21);
        assert_eq!(indices.len() / 3, 1000);
        let levels = mesh_levels(&vertices, &indices);
        let counts = levels.coarse.each_ref().map(|it| it.len() / 3);
        assert!(
            counts[0] <= 250 && counts[1] <= 62 && counts[2] <= 16,
            "{counts:?}"
        );
        assert!(counts[2] >= 8, "{counts:?}");
        let [whole, a, b, c] = levels.errors;
        assert!(
            whole == 0.0 && 0.0 < a && a < b && b < c,
            "{:?}",
            levels.errors
        );
        // What the best that a ball could have would be off is 0.02, 0.07 and 0.3.
        assert!(a < 0.04 && b < 0.14 && c < 0.5, "{:?}", levels.errors);
        assert_eq!(levels, mesh_levels(&vertices, &indices));
    }

    #[test]
    fn a_flat_place_keeps_its_border_and_costs_nothing() {
        let at = |x: u32, y: u32| vertex(Vec3::new(x as f32, y as f32, 0.0), [0.0; 2]);
        let (mut vertices, indices) = grid(16, 0, at);
        vertices
            .iter_mut()
            .for_each(|it| it.normal = [0.0, 0.0, 1.0]);
        let levels = mesh_levels(&vertices, &indices);
        for (coarse, error) in levels.coarse.iter().zip(&levels.errors[1..]) {
            assert!(!coarse.is_empty());
            assert!((area(&vertices, coarse) - 256.0).abs() < 0.01);
            // The smallest has lost its seams, and is for what is few pixels wide.
            let most = if coarse.len() / 3 > FEW {
                1e-4
            } else {
                16.0 / SMALL + 1e-4
            };
            assert!(*error < most, "{error}");
        }
    }

    #[test]
    fn a_seam_stays_where_it_is() {
        // Two halves that meet along a wave, each with vertices of its own there.
        let wave = |y: u32| 16.0 + (y as f32 * 0.4).sin() * 4.0;
        let half = |x: u32, y: u32, right: f32| {
            let part = x as f32 / 16.0;
            let x = match right > 0.0 {
                true => wave(y) + (32.0 - wave(y)) * part,
                false => wave(y) * part,
            };
            let mut vertex = vertex(Vec3::new(x, y as f32, 0.0), [right + part, 0.0]);
            vertex.normal = [0.0, 0.0, 1.0];
            vertex
        };
        let (mut vertices, mut indices) = grid(16, 0, |x, y| half(x, y, 0.0));
        let first = vertices.len() as u32;
        let (more, others) = grid(16, first, |x, y| half(x, y, 5.0));
        vertices.extend(more);
        indices.extend(others);
        let whole = area(&vertices, &indices[..indices.len() / 2]);
        let levels = mesh_levels(&vertices, &indices);
        let fine = &levels.coarse[0];
        let (left, right): (Vec<[u32; 3]>, Vec<_>) =
            (fine.as_chunks::<3>().0.iter()).partition(|it| it.iter().all(|i| *i < first));
        assert!(right.iter().flatten().all(|i| *i >= first));
        let left = left.into_flattened();
        let off = (area(&vertices, &left) - whole).abs() / 16.0;
        assert!(off < 0.25, "{off} m on average");
    }

    /// Six of them, or it would be too few triangles for a level.
    #[test]
    fn no_two_triangles_end_up_on_each_other() {
        let corners = [
            [1.0; 3],
            [1.0, -1.0, -1.0],
            [-1.0, 1.0, -1.0],
            [-1.0, -1.0, 1.0],
        ];
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        for i in 0..6 {
            let first = vertices.len() as u32;
            let at = Vec3::X * (i * 5) as f32;
            vertices.extend(corners.map(|it| vertex(at + Vec3::from(it), [0.0; 2])));
            indices.extend([0, 1, 2, 0, 3, 1, 0, 2, 3, 1, 3, 2].map(|i| first + i));
        }
        assert_eq!(mesh_levels(&vertices, &indices), MeshLevels::default());
    }

    #[test]
    fn a_mesh_whose_triangles_share_no_vertices_has_the_same_levels() {
        let (vertices, indices) = ball(50, 41);
        let mut own: Vec<Vertex3D> = indices.iter().map(|&i| vertices[i as usize]).collect();
        // As an importer works them out, for each triangle.
        for (i, vertex) in own.iter_mut().enumerate() {
            vertex.tangent = [1.0, (i / 3) as f32 * 1e-6, 0.0, 1.0];
        }
        let shared = mesh_levels(&vertices, &indices);
        let own = mesh_levels(&own, &(0..own.len() as u32).collect::<Vec<_>>());
        assert_eq!(own.errors, shared.errors);
        let counts = own.coarse.map(|it| it.len() / 3);
        assert_eq!(counts, shared.coarse.map(|it| it.len() / 3));
        assert!(counts[0] <= 1000 && counts[1] <= 250, "{counts:?}");
    }

    /// Neither a hole nor a crack along its seam.
    #[test]
    fn a_closed_mesh_stays_closed() {
        let (vertices, indices) = ball(40, 33);
        let levels = mesh_levels(&vertices, &indices);
        for level in &levels.coarse {
            assert!(!level.is_empty());
            let mut edges: HashMap<[PlaceKey; 2], u32> = HashMap::new();
            for triangle in level.as_chunks::<3>().0 {
                let [a, b, c] = triangle.map(|i| place_key(&vertices[i as usize]));
                for mut edge in [[a, b], [b, c], [c, a]] {
                    edge.sort_unstable();
                    *edges.entry(edge).or_default() += 1;
                }
            }
            assert!(edges.values().all(|count| *count == 2));
        }
    }

    #[test]
    fn a_gap_that_closes_is_part_of_the_error() {
        // Pairs of triangles with a notch between them, far apart from one another.
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        for i in 0..64 {
            let first = vertices.len() as u32;
            let at = Vec3::new((i % 8) as f32, (i / 8) as f32, 0.0) * 40.0;
            for (x, y) in [(0.0, 0.0), (1.0, 0.25), (2.0, 0.0), (1.0, 1.0)] {
                vertices.push(vertex(at + Vec3::new(x, y, 0.0), [x, y]));
            }
            indices.extend([0, 1, 3, 1, 2, 3].map(|it| first + it));
        }
        let [_, first, ..] = mesh_levels(&vertices, &indices).errors;
        assert!((0.1..1.0).contains(&first), "{first}");
    }

    #[test]
    fn a_notch_between_the_measured_points_is_part_of_the_error() {
        // Fans of four, whose outer corners stay for another mesh.
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        let mut fixed = HashSet::new();
        for i in 0..32 {
            let first = vertices.len() as u32;
            let at = Vec3::new((i % 8) as f32, (i / 8) as f32, 0.0) * 1000.0;
            for (x, y) in [
                (4., 8.),
                (0., 0.),
                (1., 0.),
                (1.5, 0.125),
                (2., 0.),
                (8., 0.),
            ] {
                vertices.push(vertex(at + Vec3::new(x, y, 0.0), [x, y]));
            }
            fixed.extend([0, 1, 5].map(|i| place_key(&vertices[first as usize + i])));
            indices.extend((1..5).flat_map(|i| [first, first + i, first + i + 1]));
        }
        let levels = levels_beside(&vertices, &indices, &fixed);
        assert_eq!(levels.coarse[0].len(), 32 * 3);
        assert!(
            (0.12..0.2).contains(&levels.errors[1]),
            "{:?}",
            levels.errors
        );
    }

    #[test]
    fn meshes_that_share_a_list_of_vertices_have_levels() {
        let at = |x: u32, y: u32| vertex(Vec3::new(x as f32, y as f32, 0.0), [0.0; 2]);
        let (vertices, indices) = grid(16, 0, at);
        let half = indices.len() / 2;
        let mut model = Model::new("test".into());
        model.meshes = [&indices[..half], &indices[half..]]
            .map(|part| mesh_of(vertices.clone(), part.to_vec()))
            .into();
        for levels in model.levels() {
            let levels = levels.expect("it does not bend");
            assert!(!levels.coarse[0].is_empty());
        }
    }

    #[test]
    fn triangles_too_small_to_measure_do_not_panic() {
        let side = 2f32.powi(-33);
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        for z in 0..12 {
            let first = vertices.len() as u32;
            for (x, y) in [(0.0, 0.0), (side, 0.0), (side, side), (0.0, side)] {
                vertices.push(vertex(Vec3::new(x, y, z as f32), [0.0; 2]));
            }
            indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
        }
        let levels = mesh_levels(&vertices, &indices);
        for (level, error) in levels.coarse.iter().zip(&levels.errors[1..]) {
            assert_eq!(level.is_empty(), error.is_infinite());
        }
    }

    #[test]
    fn two_parts_of_a_model_stay_together() {
        // A wavy surface, cut along a line that is not straight.
        let side = 24;
        let at = |x: u32, y: u32| {
            let (x, y) = (x as f32, y as f32);
            let bend = (y * 0.7).sin();
            vertex(Vec3::new(x + bend, y, (x * 0.5).sin()), [x, y])
        };
        let part = |from: u32| {
            let (vertices, indices) = grid(side, 0, |x, y| at(x + from, y));
            mesh_of(vertices, indices)
        };
        let mut model = Model::new("test".into());
        model.meshes = vec![part(0), part(side)];
        let seam: Vec<[u32; 3]> = (0..=side).map(|y| place_key(&at(side, y))).collect();
        for (mesh, levels) in model.meshes.iter().zip(model.levels()) {
            let levels = levels.expect("it does not bend");
            assert!(levels.coarse[0].len() * 2 < mesh.indices.len());
            for level in levels.coarse.iter().filter(|it| !it.is_empty()) {
                let used = level.iter().map(|&i| place_key(&mesh.vertices[i as usize]));
                let used: HashSet<_> = used.collect();
                assert!(seam.iter().all(|it| used.contains(it)));
            }
        }
    }

    #[test]
    fn a_corner_that_thousands_of_triangles_share_takes_no_time() {
        let mut vertices = vec![vertex(Vec3::ZERO, [0.0; 2])];
        let mut indices = Vec::new();
        for i in 0..10_000 {
            let turn = i as f32 * 1e-3;
            let first = vertices.len() as u32;
            for (turn, z) in [(turn, 0.0), (turn + 5e-4, 0.1)] {
                vertices.push(vertex(Vec3::new(turn.cos(), turn.sin(), z), [turn, z]));
            }
            indices.extend([0, first, first + 1]);
        }
        let start = std::time::Instant::now();
        mesh_levels(&vertices, &indices);
        let time = start.elapsed().as_secs();
        assert!(time < 20, "{time} s");
    }

    #[test]
    fn a_small_or_broken_mesh_has_no_coarser_levels() {
        let (vertices, indices) = ball(4, 3);
        assert_eq!(mesh_levels(&vertices, &indices), MeshLevels::default());
        assert_eq!(mesh_levels(&vertices, &[]), MeshLevels::default());
        let (vertices, mut indices) = ball(25, 21);
        for wrong in [f32::NAN, f32::INFINITY, 1e30] {
            let mut vertices = vertices.clone();
            vertices[100].position[1] = wrong;
            assert_eq!(mesh_levels(&vertices, &indices), MeshLevels::default());
        }
        indices[7] = vertices.len() as u32;
        assert_eq!(mesh_levels(&vertices, &indices), MeshLevels::default());
    }

    #[test]
    #[ignore = "prints how long meshes take"]
    fn time() {
        for (columns, rows) in [(25, 21), (80, 63), (250, 201)] {
            let (vertices, indices) = ball(columns, rows);
            let start = std::time::Instant::now();
            let levels = mesh_levels(&vertices, &indices);
            let counts = levels.coarse.each_ref().map(|it| it.len() / 3);
            println!(
                "{} triangles: {:?} {counts:?} {:?}",
                indices.len() / 3,
                start.elapsed(),
                levels.errors
            );
        }
    }
}
