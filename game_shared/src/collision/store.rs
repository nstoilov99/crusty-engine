//! Runtime chunk store and Z-up collision queries.
//!
//! Owns loaded `.ccol` chunks and answers raycasts, shape-casts and contact
//! probes against them. No I/O here — callers hand in chunk bytes
//! (client: file/pak; server M5: its own storage) and drive insert/remove
//! (M4 streaming).
//!
//! All queries take and return **Z-up world space**. Geometry is stored
//! chunk-local (see `world_grid`); queries are translated per chunk so float
//! precision stays flat across the world.
//!
//! Triangle attribution: parry's whole-trimesh casts return no triangle id,
//! so every query gathers candidates under the swept AABB, from the BVH of a
//! chunk's triangles and by their place in its grid of heights →
//! per-triangle cast → earliest TOI, tie-broken on the lowest stable triangle
//! id. Triangles of a mesh that touch a border are in the chunks on both sides, and
//! so resolve to one consistent hit. Those of the ground are in one chunk only, which is
//! why a query asks every chunk that it touches.
//!
//! Precision: per-triangle shape-casts and contacts run in **f64**
//! (`parry3d-f64`, same pin). f32 GJK terminates at ~1e-3 relative error, which misses the golden
//! battery's 1 mm / 0.1° tolerances and — worse — mis-orders face-vs-edge
//! contacts near triangle seams, producing tilted normals on flat ground.
//! Rays too: in f32 one that crosses a chunk's border could pass between the two.
//! f64 arithmetic (add/mul/sqrt only) is IEEE-deterministic on both x86-64
//! and wasm32, so client/server parity holds. Chunk storage stays f32.

use std::cell::Cell;
use std::collections::HashMap;

use glam::{IVec2, Quat, Vec3};
use parry3d::bounding_volume::{Aabb, BoundingVolume};
use parry3d::math::{Isometry, Point, Vector};
use parry3d::na;
use parry3d::query::visitors::BoundingVolumeIntersectionsVisitor;
use parry3d::query::{cast_shapes, contact, ShapeCastOptions};
use parry3d::shape::{Shape, TriMesh, TriMeshBuilderError, Triangle};
use parry3d_f64::math::{Isometry as IsometryF64, Vector as VectorF64};
use parry3d_f64::na as na64;
use parry3d_f64::query::{
    cast_shapes as cast_shapes_f64, contact as contact_f64, Ray as RayF64, RayCast,
    ShapeCastOptions as ShapeCastOptionsF64,
};
use parry3d_f64::shape::{
    Ball as BallF64, Capsule as CapsuleF64, Cuboid as CuboidF64, Segment as SegmentF64,
    Shape as ShapeF64, Triangle as TriangleF64,
};

use super::format::{self, FormatError, TriMeshSection};
use super::heights::Heights;
use super::{TriangleFlags, TriangleId};
use crate::world_grid;

/// Margin added to query AABBs before BVH traversal (float safety only).
const AABB_MARGIN: f32 = 1e-3;

#[derive(Debug)]
pub enum ChunkLoadError {
    Format(FormatError),
    Mesh(TriMeshBuilderError),
}

impl std::fmt::Display for ChunkLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Format(e) => write!(f, "chunk format error: {e}"),
            Self::Mesh(e) => write!(f, "trimesh build error: {e}"),
        }
    }
}

/// The triangles of a chunk that are no ground, in a BVH.
struct Mesh {
    trimesh: TriMesh,
    triangle_ids: Vec<TriangleId>,
    triangle_flags: Vec<TriangleFlags>,
}

/// A chunk that can be asked. Building one takes time, but no store: another thread can
/// do it.
pub struct LoadedChunk {
    coord: IVec2,
    heights: Option<Heights>,
    mesh: Option<Mesh>,
}

impl LoadedChunk {
    /// Reads `.ccol` bytes and builds what the queries need.
    pub fn read(bytes: &[u8]) -> Result<Self, ChunkLoadError> {
        let data = format::read_chunk(bytes).map_err(ChunkLoadError::Format)?;
        let heights = data.heights.map(|ground| Heights::new(data.coord, ground));
        let mesh = data.trimesh.map(Mesh::new).transpose()?;
        Ok(Self {
            coord: data.coord,
            heights,
            mesh,
        })
    }

    pub fn num_triangles(&self) -> usize {
        let mesh = self
            .mesh
            .as_ref()
            .map_or(0, |it| it.trimesh.num_triangles());
        self.num_of_ground() + mesh
    }

    fn num_of_ground(&self) -> usize {
        self.heights.as_ref().map_or(0, Heights::num_triangles)
    }

    /// Chunk-local triangle vertices (debug draw / inspection), those of the ground first.
    /// `None` past the last.
    pub fn triangle_local(&self, i: usize) -> Option<[Vec3; 3]> {
        let ground = self.num_of_ground();
        if let Some(heights) = self.heights.as_ref().filter(|_| i < ground) {
            return Some(corners(&heights.triangle(i)));
        }
        let mesh = &self.mesh.as_ref()?.trimesh;
        let i = i - ground;
        (i < mesh.num_triangles()).then(|| corners(&mesh.triangle(i as u32)))
    }

    /// Chunk-local geometry AABB as (min, max).
    pub fn local_aabb(&self) -> (Vec3, Vec3) {
        let ground = self.heights.as_ref().map(Heights::local_aabb);
        let mesh = self.mesh.as_ref().map(|it| *it.trimesh.local_aabb());
        let both = ground.into_iter().chain(mesh);
        let aabb = both.reduce(|a, b| a.merged(&b));
        aabb.map_or_else(Default::default, |aabb| {
            (vec_from_na(aabb.mins), vec_from_na(aabb.maxs))
        })
    }

    /// See [`ChunkStore::memory_bytes`].
    fn heap_bytes(&self) -> usize {
        let ground = self.heights.as_ref().map_or(0, Heights::heap_bytes);
        let mesh = self.mesh.as_ref().map_or(0, |it| {
            // Not parry's `heap_memory_size`, which takes a node of the tree for 4 bytes.
            std::mem::size_of_val(it.trimesh.qbvh().raw_nodes())
                + std::mem::size_of_val(it.trimesh.qbvh().raw_proxies())
                + std::mem::size_of_val(it.trimesh.vertices())
                + std::mem::size_of_val(it.trimesh.indices())
                + std::mem::size_of_val(&*it.triangle_ids)
                + std::mem::size_of_val(&*it.triangle_flags)
        });
        ground + mesh
    }

    /// Call `f` with each triangle whose own box overlaps `aabb`
    /// (chunk-local). Does not allocate once the thread's stack has grown.
    fn for_each_candidate(
        &self,
        aabb: &Aabb,
        mut f: impl FnMut(&Triangle, TriangleId, TriangleFlags),
    ) {
        if let Some(heights) = &self.heights {
            heights.for_each_candidate(aabb, &mut f);
        }
        if let Some(mesh) = &self.mesh {
            mesh.for_each_candidate(aabb, f);
        }
    }
}

impl Mesh {
    fn new(section: TriMeshSection) -> Result<Self, ChunkLoadError> {
        let vertices = section.vertices.into_iter().map(Point::from).collect();
        Ok(Self {
            trimesh: TriMesh::new(vertices, section.indices).map_err(ChunkLoadError::Mesh)?,
            triangle_ids: section.triangle_ids,
            triangle_flags: section.triangle_flags,
        })
    }

    fn for_each_candidate(
        &self,
        aabb: &Aabb,
        mut f: impl FnMut(&Triangle, TriangleId, TriangleFlags),
    ) {
        thread_local! {
            static STACK: Cell<Vec<u32>> = const { Cell::new(Vec::new()) };
        }
        let mut stack = STACK.take();
        let mut visitor = BoundingVolumeIntersectionsVisitor::new(aabb, |&i: &u32| {
            let (id, flags) = (
                self.triangle_ids[i as usize],
                self.triangle_flags[i as usize],
            );
            f(&self.trimesh.triangle(i), id, flags);
            true
        });
        self.trimesh
            .qbvh()
            .traverse_depth_first_with_stack(&mut visitor, &mut stack);
        STACK.set(stack);
    }
}

/// Whether, seen from above, one of the triangle's edges separates it from
/// `aabb`. A slanted triangle's own box covers ground beside the triangle, so
/// the BVH hands over neighbours that a sweep inside `aabb` cannot touch. The
/// whole triangle is projected on each edge normal, and `aabb` must already
/// hold the margin for rounding.
fn beside(tri: &Triangle, aabb: &Aabb) -> bool {
    let (center, half) = (aabb.center(), aabb.half_extents());
    let v = [tri.a, tri.b, tri.c].map(|p| (p.x - center.x, p.y - center.y));
    (0..3).any(|i| {
        let ((ax, ay), (bx, by)) = (v[i], v[(i + 1) % 3]);
        let (nx, ny) = (by - ay, ax - bx);
        let reach = nx.abs() * half.x + ny.abs() * half.y;
        let d = v.map(|(x, y)| nx * x + ny * y);
        d.iter().all(|&d| d > reach) || d.iter().all(|&d| d < -reach)
    })
}

/// A ray intersection, world Z-up.
#[derive(Debug, Clone, Copy)]
pub struct RayHit {
    /// Hit point = `origin + dir * toi` (in units of `dir`'s length).
    pub toi: f32,
    pub position: Vec3,
    pub normal: Vec3,
    pub triangle_id: TriangleId,
    pub flags: TriangleFlags,
}

/// A shape-cast impact, world Z-up.
#[derive(Debug, Clone, Copy)]
pub struct ShapeHit {
    /// Fraction of `delta` travelled at impact, in `[0, 1]`. Zero means the
    /// shape already touches/penetrates at the start pose.
    pub toi: f32,
    /// Contact point on the geometry.
    pub position: Vec3,
    /// Geometry surface normal at the contact (points toward the shape).
    pub normal: Vec3,
    pub triangle_id: TriangleId,
    pub flags: TriangleFlags,
}

/// A contact/overlap probe result, world Z-up.
#[derive(Debug, Clone, Copy)]
pub struct ContactHit {
    /// Signed distance between shape and triangle; negative = penetration depth.
    pub distance: f32,
    /// Contact point on the geometry.
    pub position: Vec3,
    /// Geometry normal at the contact (points toward the shape).
    pub normal: Vec3,
    pub triangle_id: TriangleId,
    pub flags: TriangleFlags,
}

#[derive(Default)]
pub struct ChunkStore {
    chunks: HashMap<IVec2, LoadedChunk>,
}

impl ChunkStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every `.ccol` file of a cooked scene, for tools and tests. The client
    /// goes by the manifest, and the server has them in its database.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_dir(dir: &std::path::Path) -> Result<Self, String> {
        let fail = |e: std::io::Error| format!("{}: {e}", dir.display());
        let mut store = Self::new();
        for entry in std::fs::read_dir(dir).map_err(fail)? {
            let path = entry.map_err(fail)?.path();
            if path.extension().is_some_and(|e| e == "ccol") {
                let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                let inserted = store.insert_chunk(&bytes);
                inserted.map_err(|e| format!("{}: {e}", path.display()))?;
            }
        }
        match store.is_empty() {
            true => Err(format!("{}: no .ccol file", dir.display())),
            false => Ok(store),
        }
    }

    /// A world, or a part of one, from the place and the bytes of each cell: at least
    /// one, and each made for its place. The server uses only such a world, so a
    /// program that is about to give it one asks here first.
    pub fn from_cells<B: AsRef<[u8]>>(
        cells: impl IntoIterator<Item = Result<(IVec2, B), String>>,
    ) -> Result<Self, String> {
        let mut store = Self::new();
        for cell in cells {
            let (place, bytes) = cell?;
            let before = store.len();
            let at = store
                .insert_chunk(bytes.as_ref())
                .map_err(|e| e.to_string())?;
            if at != place {
                return Err(format!("the cell for {place} is made for {at}"));
            }
            if store.len() == before {
                return Err(format!("two cells are for the same place, {at}"));
            }
        }
        match store.is_empty() {
            true => Err("a world needs at least one cell".into()),
            false => Ok(store),
        }
    }

    /// [`LoadedChunk::read`] and [`insert`](Self::insert) in one. Returns the chunk
    /// coordinate.
    pub fn insert_chunk(&mut self, bytes: &[u8]) -> Result<IVec2, ChunkLoadError> {
        LoadedChunk::read(bytes).map(|chunk| self.insert(chunk))
    }

    /// Replaces any chunk at the same coordinate. Returns the chunk coordinate.
    pub fn insert(&mut self, chunk: LoadedChunk) -> IVec2 {
        let coord = chunk.coord;
        self.chunks.insert(coord, chunk);
        coord
    }

    /// What its chunks take in memory, about: without what their lists keep in reserve.
    pub fn memory_bytes(&self) -> usize {
        let chunks = self.chunks.values().map(LoadedChunk::heap_bytes);
        let entry = std::mem::size_of::<(IVec2, LoadedChunk)>();
        chunks.sum::<usize>() + self.chunks.capacity() * entry
    }

    pub fn remove_chunk(&mut self, coord: IVec2) -> bool {
        self.chunks.remove(&coord).is_some()
    }

    pub fn clear(&mut self) {
        self.chunks.clear();
    }

    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    pub fn contains(&self, coord: IVec2) -> bool {
        self.chunks.contains_key(&coord)
    }

    pub fn coords(&self) -> impl Iterator<Item = IVec2> + '_ {
        self.chunks.keys().copied()
    }

    /// Loaded chunks in arbitrary order (debug draw / inspection).
    pub fn chunks(&self) -> impl Iterator<Item = (IVec2, &LoadedChunk)> + '_ {
        self.chunks.iter().map(|(c, chunk)| (*c, chunk))
    }

    /// Loaded chunks that a world AABB touches, in deterministic (y, x) order: of two that
    /// share a border, one can have the triangle on it.
    fn chunks_for_aabb(&self, min: Vec3, max: Vec3) -> impl Iterator<Item = (IVec2, &LoadedChunk)> {
        world_grid::chunks_touching(min, max)
            .filter_map(|c| self.chunks.get(&c).map(|chunk| (c, chunk)))
    }

    /// Cast a ray; `toi` is in units of `dir`'s length, capped at `max_toi`.
    /// Earliest hit wins; equal-TOI ties break to the lowest triangle id.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_toi: f32) -> Option<RayHit> {
        // Exact but for the last rounding, so `end` is on the side of a border where it belongs.
        let end = (origin.as_dvec3() + dir.as_dvec3() * f64::from(max_toi)).as_vec3();
        let (min, max) = (origin.min(end), origin.max(end));

        let mut best: Option<RayHit> = None;
        for (coord, chunk) in self.chunks_for_aabb(min, max) {
            let local_origin = world_grid::world_to_local(coord, origin);
            let local_end = world_grid::world_to_local(coord, end);
            let aabb = Aabb::new(
                Point::from(vec_na(local_origin.min(local_end))),
                Point::from(vec_na(local_origin.max(local_end))),
            )
            .loosened(AABB_MARGIN);

            // `local_origin` is rounded, and between two chunks that would be a crack.
            let exact_origin =
                origin.as_dvec3() - world_grid::chunk_origin(coord).as_dvec2().extend(0.0);
            let ray = RayF64::new(
                exact_origin.to_array().into(),
                VectorF64::from(dir.as_dvec3().to_array()),
            );
            chunk.for_each_candidate(&aabb, |tri, id, flags| {
                let tri = facing(triangle_widen(tri), &ray);
                let Some(hit) = tri.cast_local_ray_and_get_normal(&ray, max_toi.into(), true)
                else {
                    return;
                };
                let toi = hit.time_of_impact as f32;
                if better(toi, id, &best.map(|b| (b.toi, b.triangle_id))) {
                    best = Some(RayHit {
                        toi,
                        position: origin + dir * toi,
                        normal: vec_narrow(&hit.normal),
                        triangle_id: id,
                        flags,
                    });
                }
            });
        }
        best
    }

    /// Sweep `shape` (posed at `position`/`rotation`) along `delta`. `toi` is
    /// the fraction of `delta` travelled at impact. Impacts at `toi == 0`
    /// (already touching/penetrating) are reported with valid contact
    /// geometry. Earliest hit wins; ties break to the lowest triangle id.
    pub fn cast_shape(
        &self,
        shape: &dyn Shape,
        position: Vec3,
        rotation: Quat,
        delta: Vec3,
    ) -> Option<ShapeHit> {
        let world_pose = isometry(position, rotation);
        let start = shape.compute_aabb(&world_pose);
        let swept = start
            .merged(&start.translated(&vec_na(delta)))
            .loosened(AABB_MARGIN);

        let options = ShapeCastOptions {
            max_time_of_impact: 1.0,
            target_distance: 0.0,
            stop_at_penetration: true,
            compute_impact_geometry_on_penetration: true,
        };

        let shape_f64 = widen_shape(shape);
        let mut best: Option<ShapeHit> = None;
        for (coord, chunk) in self.chunks_for_aabb(vec_from_na(swept.mins), vec_from_na(swept.maxs))
        {
            let local_position = world_grid::world_to_local(coord, position);
            let local_pose = isometry(local_position, rotation);
            let local_aabb = shape.compute_aabb(&local_pose);
            let local_swept = local_aabb
                .merged(&local_aabb.translated(&vec_na(delta)))
                .loosened(AABB_MARGIN);

            chunk.for_each_candidate(&local_swept, |tri, id, flags| {
                if beside(tri, &local_swept) {
                    return;
                }
                let hit = match &shape_f64 {
                    Some(s64) => {
                        cast_triangle_f64(s64.as_dyn(), local_position, rotation, delta, tri)
                    }
                    None => cast_shapes(
                        &local_pose,
                        &vec_na(delta),
                        shape,
                        &Isometry::identity(),
                        &Vector::zeros(),
                        tri,
                        options,
                    )
                    .ok()
                    .flatten()
                    .map(|h| {
                        (
                            h.time_of_impact,
                            vec_from_na(h.witness2),
                            vec_glam(*h.normal2),
                        )
                    }),
                };
                let Some((toi, witness_local, normal)) = hit else {
                    return;
                };
                if better(toi, id, &best.map(|b| (b.toi, b.triangle_id))) {
                    best = Some(ShapeHit {
                        toi,
                        position: world_grid::local_to_world(coord, witness_local),
                        normal,
                        triangle_id: id,
                        flags,
                    });
                }
            });
        }
        best
    }

    /// Contact/overlap probe: all triangles within `prediction` distance of
    /// `shape` (negative `distance` = penetration). Border-duplicated
    /// triangles are deduplicated by stable id, keeping the deepest contact.
    /// Results are sorted by (distance, triangle id) — deepest first. A capsule
    /// is measured from its core segment, less the radius.
    pub fn contacts(
        &self,
        shape: &dyn Shape,
        position: Vec3,
        rotation: Quat,
        prediction: f32,
    ) -> Vec<ContactHit> {
        let world_pose = isometry(position, rotation);
        let aabb = shape
            .compute_aabb(&world_pose)
            .loosened(prediction + AABB_MARGIN);

        let shape_f64 = widen_shape(shape);
        let mut out: Vec<ContactHit> = Vec::new();
        for (coord, chunk) in self.chunks_for_aabb(vec_from_na(aabb.mins), vec_from_na(aabb.maxs)) {
            let local_position = world_grid::world_to_local(coord, position);
            let local_pose = isometry(local_position, rotation);
            let local_aabb = shape
                .compute_aabb(&local_pose)
                .loosened(prediction + AABB_MARGIN);

            chunk.for_each_candidate(&local_aabb, |tri, id, flags| {
                if beside(tri, &local_aabb) {
                    return;
                }
                let found = match &shape_f64 {
                    Some(s64) => contact_triangle_f64(
                        s64.as_dyn(),
                        local_position,
                        rotation,
                        tri,
                        prediction,
                    ),
                    None => contact(&local_pose, shape, &Isometry::identity(), tri, prediction)
                        .ok()
                        .flatten()
                        .map(|c| (c.dist, vec_from_na(c.point2), vec_glam(*c.normal2))),
                };
                let Some((distance, point_local, normal)) = found else {
                    return;
                };
                let hit = ContactHit {
                    distance,
                    position: world_grid::local_to_world(coord, point_local),
                    normal,
                    triangle_id: id,
                    flags,
                };
                // A probe touches a handful of triangles: no map needed.
                match out.iter_mut().find(|h| h.triangle_id == id) {
                    Some(existing) if hit.distance < existing.distance => *existing = hit,
                    Some(_) => {}
                    None => out.push(hit),
                }
            });
        }
        out.sort_by(|a, b| {
            (a.distance, a.triangle_id)
                .partial_cmp(&(b.distance, b.triangle_id))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        out
    }
}

/// A query shape widened to f64 for the precise cast and contact paths.
enum WideShape {
    Ball(BallF64),
    Capsule(CapsuleF64),
    Cuboid(CuboidF64),
}

impl WideShape {
    fn as_dyn(&self) -> &dyn ShapeF64 {
        match self {
            Self::Ball(s) => s,
            Self::Capsule(s) => s,
            Self::Cuboid(s) => s,
        }
    }
}

/// Shapes the game doesn't use fall back to the f32 query (`None`).
fn widen_shape(shape: &dyn Shape) -> Option<WideShape> {
    use parry3d::shape::TypedShape;
    match shape.as_typed_shape() {
        TypedShape::Ball(b) => Some(WideShape::Ball(BallF64::new(b.radius as f64))),
        TypedShape::Capsule(c) => Some(WideShape::Capsule(CapsuleF64 {
            segment: SegmentF64::new(point_widen(c.segment.a), point_widen(c.segment.b)),
            radius: c.radius as f64,
        })),
        TypedShape::Cuboid(c) => Some(WideShape::Cuboid(CuboidF64::new(VectorF64::new(
            c.half_extents.x as f64,
            c.half_extents.y as f64,
            c.half_extents.z as f64,
        )))),
        _ => None,
    }
}

/// Per-triangle shape-cast in f64; results narrowed to f32 for the public API.
fn cast_triangle_f64(
    shape: &dyn ShapeF64,
    position: Vec3,
    rotation: Quat,
    delta: Vec3,
    tri: &Triangle,
) -> Option<(f32, Vec3, Vec3)> {
    let vel = VectorF64::new(delta.x as f64, delta.y as f64, delta.z as f64);
    let options = ShapeCastOptionsF64 {
        max_time_of_impact: 1.0,
        target_distance: 0.0,
        stop_at_penetration: true,
        compute_impact_geometry_on_penetration: true,
    };
    let hit = cast_shapes_f64(
        &pose_widen(position, rotation),
        &vel,
        shape,
        &IsometryF64::identity(),
        &VectorF64::zeros(),
        &triangle_widen(tri),
        options,
    )
    .ok()??;
    Some((
        hit.time_of_impact as f32,
        vec_narrow(&hit.witness2.coords),
        vec_narrow(&hit.normal2),
    ))
}

/// Per-triangle contact in f64: in f32 one contact in 75 is off by more than
/// 0.1 mm, some by 7 mm. A capsule is measured from its core segment, which
/// stays clear of the triangle when the capsule sinks in: the normal of an
/// overlap is unreliable where triangles meet.
fn contact_triangle_f64(
    shape: &dyn ShapeF64,
    position: Vec3,
    rotation: Quat,
    tri: &Triangle,
    prediction: f32,
) -> Option<(f32, Vec3, Vec3)> {
    let (core, radius): (&dyn ShapeF64, f64) = match shape.as_capsule() {
        Some(capsule) => (&capsule.segment, capsule.radius),
        None => (shape, 0.0),
    };
    let c = contact_f64(
        &pose_widen(position, rotation),
        core,
        &IsometryF64::identity(),
        &triangle_widen(tri),
        prediction as f64 + radius,
    )
    .ok()??;
    Some((
        (c.dist - radius) as f32,
        vec_narrow(&c.point2.coords),
        vec_narrow(&c.normal2),
    ))
}

fn pose_widen(position: Vec3, rotation: Quat) -> IsometryF64<f64> {
    IsometryF64::from_parts(
        na64::Translation3::new(position.x as f64, position.y as f64, position.z as f64),
        na64::UnitQuaternion::from_quaternion(na64::Quaternion::new(
            rotation.w as f64,
            rotation.x as f64,
            rotation.y as f64,
            rotation.z as f64,
        )),
    )
}

/// The triangle with its front to the ray. parry misses one that the ray starts on and
/// leaves through its back.
fn facing(tri: TriangleF64, ray: &RayF64) -> TriangleF64 {
    match tri.scaled_normal().dot(&ray.dir) > 0.0 {
        true => TriangleF64::new(tri.a, tri.c, tri.b),
        false => tri,
    }
}

fn triangle_widen(tri: &Triangle) -> TriangleF64 {
    TriangleF64::new(point_widen(tri.a), point_widen(tri.b), point_widen(tri.c))
}

fn vec_narrow(v: &VectorF64<f64>) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

fn point_widen(p: Point<f32>) -> parry3d_f64::math::Point<f64> {
    parry3d_f64::math::Point::new(p.x as f64, p.y as f64, p.z as f64)
}

/// Earliest-TOI comparison with deterministic tie-break on lowest triangle id.
fn better(toi: f32, id: TriangleId, best: &Option<(f32, TriangleId)>) -> bool {
    match best {
        None => true,
        Some((best_toi, best_id)) => toi < *best_toi || (toi == *best_toi && id < *best_id),
    }
}

fn isometry(position: Vec3, rotation: Quat) -> Isometry<f32> {
    Isometry::from_parts(
        na::Translation3::new(position.x, position.y, position.z),
        na::UnitQuaternion::from_quaternion(na::Quaternion::new(
            rotation.w, rotation.x, rotation.y, rotation.z,
        )),
    )
}

fn vec_na(v: Vec3) -> Vector<f32> {
    Vector::new(v.x, v.y, v.z)
}

fn vec_glam(v: Vector<f32>) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn vec_from_na(p: Point<f32>) -> Vec3 {
    Vec3::new(p.x, p.y, p.z)
}

fn corners(tri: &Triangle) -> [Vec3; 3] {
    [tri.a, tri.b, tri.c].map(vec_from_na)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::format::{write_chunk, ChunkData};
    use crate::world_grid::CHUNK_SIZE;
    use parry3d::shape::{Ball, Capsule, Cuboid};

    /// A chunk at `coord` with a full-chunk ground quad at world z = 0
    /// (two triangles, ids `base_id` / `base_id + 1`, flags 7).
    fn ground_chunk(coord: IVec2, base_id: u64) -> Vec<u8> {
        let s = CHUNK_SIZE;
        let chunk = ChunkData {
            coord,
            local_aabb: ([0.0, 0.0, 0.0], [s, s, 0.0]),
            trimesh: Some(TriMeshSection {
                vertices: vec![[0.0, 0.0, 0.0], [s, 0.0, 0.0], [s, s, 0.0], [0.0, s, 0.0]],
                indices: vec![[0, 1, 2], [0, 2, 3]],
                triangle_ids: vec![base_id, base_id + 1],
                triangle_flags: vec![7, 7],
            }),
            heights: None,
        };
        write_chunk(&chunk, 1).unwrap()
    }

    fn store_with_ground() -> ChunkStore {
        let mut store = ChunkStore::new();
        store
            .insert_chunk(&ground_chunk(IVec2::new(0, 0), 100))
            .unwrap();
        store
    }

    #[test]
    fn raycast_down_hits_ground() {
        let store = store_with_ground();
        let hit = store
            .raycast(Vec3::new(10.0, 20.0, 5.0), Vec3::new(0.0, 0.0, -1.0), 100.0)
            .unwrap();
        assert!((hit.toi - 5.0).abs() < 1e-5);
        assert!(hit.position.abs_diff_eq(Vec3::new(10.0, 20.0, 0.0), 1e-4));
        assert!(hit.normal.abs_diff_eq(Vec3::Z, 1e-5));
        assert_eq!(hit.flags, 7);
    }

    #[test]
    fn raycast_miss_and_range_cap() {
        let store = store_with_ground();
        // Outside the chunk on XY.
        assert!(store
            .raycast(
                Vec3::new(-10.0, -10.0, 5.0),
                Vec3::new(0.0, 0.0, -1.0),
                100.0
            )
            .is_none());
        // Too short to reach the ground.
        assert!(store
            .raycast(Vec3::new(10.0, 10.0, 5.0), Vec3::new(0.0, 0.0, -1.0), 2.0)
            .is_none());
    }

    #[test]
    fn raycast_tie_breaks_to_lowest_id() {
        let store = store_with_ground();
        // The quad diagonal (x == y) is shared by both triangles: equal TOI.
        let hit = store
            .raycast(Vec3::new(30.0, 30.0, 5.0), Vec3::new(0.0, 0.0, -1.0), 10.0)
            .unwrap();
        assert_eq!(hit.triangle_id, 100);
    }

    #[test]
    fn shape_cast_ball_onto_ground() {
        let store = store_with_ground();
        let hit = store
            .cast_shape(
                &Ball::new(0.5),
                Vec3::new(10.0, 10.0, 5.0),
                Quat::IDENTITY,
                Vec3::new(0.0, 0.0, -10.0),
            )
            .unwrap();
        assert!((hit.toi - 0.45).abs() < 1e-4);
        assert!(hit.position.abs_diff_eq(Vec3::new(10.0, 10.0, 0.0), 1e-3));
        assert!(hit.normal.abs_diff_eq(Vec3::Z, 1e-4));
        assert_eq!(hit.flags, 7);
    }

    #[test]
    fn shape_cast_reports_initial_penetration_at_zero_toi() {
        let store = store_with_ground();
        let hit = store
            .cast_shape(
                &Ball::new(0.5),
                // Strictly inside one triangle (off the quad diagonal): a
                // per-triangle EPA against an edge gives a lateral normal.
                Vec3::new(10.0, 20.0, 0.2),
                Quat::IDENTITY,
                Vec3::new(0.0, 0.0, -1.0),
            )
            .unwrap();
        assert_eq!(hit.toi, 0.0);
        assert!(hit.normal.abs_diff_eq(Vec3::Z, 1e-4));
    }

    #[test]
    fn contacts_report_penetration_depth() {
        let store = store_with_ground();
        let hits = store.contacts(
            &Ball::new(0.5),
            Vec3::new(10.0, 10.0, 0.3),
            Quat::IDENTITY,
            0.0,
        );
        assert!(!hits.is_empty());
        assert!((hits[0].distance + 0.2).abs() < 1e-4);
        assert!(hits[0].normal.abs_diff_eq(Vec3::Z, 1e-4));
    }

    #[test]
    fn border_duplicates_resolve_to_single_consistent_hit() {
        // Both chunks carry a copy of the same border geometry with the same
        // stable ids — mimicking cooked border duplication.
        let s = CHUNK_SIZE;
        let mut store = ChunkStore::new();
        for coord in [IVec2::new(0, 0), IVec2::new(1, 0)] {
            // World quad x ∈ [62, 66], y ∈ [0, 64], z = 0, expressed chunk-local.
            let ox = coord.x as f32 * s;
            let verts = [
                [62.0 - ox, 0.0, 0.0],
                [66.0 - ox, 0.0, 0.0],
                [66.0 - ox, s, 0.0],
                [62.0 - ox, s, 0.0],
            ];
            let chunk = ChunkData {
                coord,
                local_aabb: ([verts[0][0], 0.0, 0.0], [verts[1][0], s, 0.0]),
                trimesh: Some(TriMeshSection {
                    vertices: verts.to_vec(),
                    indices: vec![[0, 1, 2], [0, 2, 3]],
                    triangle_ids: vec![500, 501],
                    triangle_flags: vec![1, 1],
                }),
                heights: None,
            };
            store
                .insert_chunk(&write_chunk(&chunk, 1).unwrap())
                .unwrap();
        }

        // Ray straight down onto the duplicated strip, right at the border.
        let hit = store
            .raycast(Vec3::new(64.0, 32.0, 5.0), Vec3::new(0.0, 0.0, -1.0), 10.0)
            .unwrap();
        assert!((hit.toi - 5.0).abs() < 1e-4);
        assert_eq!(hit.triangle_id, 500);

        // Sweep crossing the border sees one hit with consistent attribution.
        let sweep = store
            .cast_shape(
                &Ball::new(0.5),
                Vec3::new(60.0, 32.0, 5.0),
                Quat::IDENTITY,
                Vec3::new(8.0, 0.0, -10.0),
            )
            .unwrap();
        assert!(sweep.toi > 0.0 && sweep.toi <= 1.0);
        assert!(sweep.triangle_id == 500 || sweep.triangle_id == 501);
    }

    /// Dropping a triangle must never change a result: each one `beside` drops
    /// is cast in full here and must not be hit.
    #[test]
    fn a_triangle_beside_the_sweep_is_never_hit() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../content/collision/greybox");
        let store = ChunkStore::from_dir(dir.as_ref()).unwrap();
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut random = |lo: f32, hi: f32| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            lo + (hi - lo) * ((seed >> 40) as f32 / (1u64 << 24) as f32)
        };
        let shapes: [&dyn Shape; 3] = [
            &Ball::new(0.5),
            &Capsule::new(Point::new(0.0, 0.0, -0.5), Point::new(0.0, 0.0, 0.5), 0.4),
            &Cuboid::new(Vector::new(0.3, 0.6, 0.9)),
        ];
        let prediction = 0.1;
        let (mut swept_past, mut out_of_reach, mut kept) = (0, 0, 0);
        for n in 0..6000 {
            let shape = shapes[n % 3];
            // Every other pose straddles a chunk border.
            let x = if n % 2 == 0 {
                (random(-2.0, 2.0) as i32) as f32 * CHUNK_SIZE + random(-0.5, 0.5)
            } else {
                random(-200.0, 200.0)
            };
            let y = random(-200.0, 200.0);
            let Some(ground) = store.raycast(Vec3::new(x, y, 200.0), Vec3::NEG_Z, 400.0) else {
                continue;
            };
            let position = ground.position + Vec3::Z * random(-0.5, 2.0);
            let rotation = Quat::from_euler(
                glam::EulerRot::XYZ,
                random(-3.0, 3.0),
                random(-3.0, 3.0),
                random(-3.0, 3.0),
            );
            let delta = Vec3::new(random(-1.0, 1.0), random(-1.0, 1.0), random(-1.0, 1.0));
            let wide = widen_shape(shape).unwrap();
            for (coord, chunk) in store.chunks() {
                let local_position = world_grid::world_to_local(coord, position);
                let pose = isometry(local_position, rotation);
                let start = shape.compute_aabb(&pose);
                let swept = start
                    .merged(&start.translated(&vec_na(delta)))
                    .loosened(AABB_MARGIN);
                chunk.for_each_candidate(&swept, |tri, i, _| {
                    if !beside(tri, &swept) {
                        kept += 1;
                        return;
                    }
                    swept_past += 1;
                    let hit =
                        cast_triangle_f64(wide.as_dyn(), local_position, rotation, delta, tri);
                    assert!(hit.is_none(), "cast {n}: triangle {i} of {coord}: {hit:?}");
                });
                let near = start.loosened(prediction + AABB_MARGIN);
                chunk.for_each_candidate(&near, |tri, i, _| {
                    if beside(tri, &near) {
                        out_of_reach += 1;
                        let hit = contact(&pose, shape, &Isometry::identity(), tri, prediction);
                        assert!(
                            matches!(hit, Ok(None)),
                            "contact {n}: triangle {i} of {coord}: {hit:?}"
                        );
                    }
                });
            }
        }
        for count in [swept_past, out_of_reach, kept] {
            assert!(count > 1000, "{swept_past}, {out_of_reach}, {kept}");
        }
    }

    #[test]
    fn insert_rejects_corrupt_bytes() {
        let mut store = ChunkStore::new();
        assert!(matches!(
            store.insert_chunk(b"not a chunk"),
            Err(ChunkLoadError::Format(_))
        ));
        assert!(store.is_empty());
    }

    #[test]
    fn remove_and_clear() {
        let mut store = store_with_ground();
        assert!(store.contains(IVec2::new(0, 0)));
        assert!(store.remove_chunk(IVec2::new(0, 0)));
        assert!(!store.remove_chunk(IVec2::new(0, 0)));
        assert!(store.is_empty());
    }
}
