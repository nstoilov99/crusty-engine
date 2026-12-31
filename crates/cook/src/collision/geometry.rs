//! Cooks a scene's static geometry into `.ccol` collision chunks.
//!
//! Sources:
//! - Mesh entities: `MeshRenderer` + `StaticCollision` marker. Geometry comes
//!   from the canonical Z-up accessor (`super::mesh`) and is
//!   transformed by the full hierarchy world matrix — matches the renderer.
//!   Built-in `__primitive__/` mesh paths resolve through the same accessor
//!   (no model load).
//! - The ground of the cells that a scene streams (M16.8): its heights, as they are.
//! - The props of its lists (M16.12) whose kind has a mesh for it.
//! - Primitive entities: fixed `RigidBody` + non-sensor `Collider`,
//!   tessellated to triangles. They stand where [`WorldPlace`] says, without the
//!   scale: `PhysicsWorld` makes the bodies of the running game in the same way.
//!
//! Pipeline of the triangles: gather → drop degenerates → subdivide oversized triangles →
//! weld (1e-4 m, pre-assignment so chunk borders share identical vertices) →
//! assign each triangle to every chunk its AABB overlaps → emit. Output is
//! deterministic: entities sorted by GUID, triangles keep source order,
//! chunks sorted by coordinate — re-cooking an unchanged scene is
//! byte-identical.

use std::collections::{BTreeMap, HashMap};

use glam::{IVec2, Mat4, Vec3, Vec4};
use hecs::World;
use rust_engine::engine::math::exact_rot;

use game_shared::collision::format::{
    write_chunk, ChunkData, CollisionManifest, HeightSection, ManifestChunk, TriMeshSection,
    HEIGHTS_VERSION, TRIANGLES_VERSION,
};
use game_shared::collision::{entity_id, prop_id};
use game_shared::hash::fnv1a_64;
use game_shared::props::Prop;
use game_shared::terrain::CellHeights;
use game_shared::world_grid::{self, CHUNK_SIZE};

use super::mesh::{model_collision_geometry, primitive_collision_geometry, CollisionMeshGeometry};
use rust_engine::engine::assets::model_loader::Model;
use rust_engine::engine::ecs::components::{EntityGuid, MeshRenderer, Transform};
use rust_engine::engine::ecs::hierarchy::{self, WorldPlace};
use rust_engine::engine::physics::{
    Collider, ColliderShape, RigidBody, RigidBodyType, StaticCollision,
};

/// Written to chunk headers and the manifest, for information: the format version
/// governs whether they can be loaded, and the version of the rule whether they are
/// made again.
const COOKER_VERSION_HASH: u32 = 1;

const WELD_EPSILON: f32 = 1e-4;
/// Triangles whose AABB spans more than this many chunks on X or Y are
/// midpoint-subdivided pre-weld to bound border duplication.
const MAX_TRI_SPAN_CHUNKS: f32 = 2.0;
const SPHERE_SEGMENTS: usize = 16;
const SPHERE_RINGS: usize = 8;

/// The heights of cells, each once.
pub type Ground = HashMap<IVec2, CellHeights>;

/// What a world has beside its entities.
#[derive(Default)]
pub struct Streamed {
    pub ground: Ground,
    /// The meshes that the kinds of prop collide with.
    pub shapes: Vec<Option<CollisionMeshGeometry>>,
    /// The lists that have some of those kinds, each with its path.
    pub props: Vec<(String, Vec<Prop>)>,
}

pub struct CookedScene {
    /// `.ccol` file bytes per non-empty chunk, sorted by coord (y, then x).
    pub chunks: Vec<(IVec2, Vec<u8>)>,
    pub manifest: CollisionManifest,
    pub warnings: Vec<String>,
}

struct SourceTri {
    v: [Vec3; 3],
    /// [`stable_id`].
    id: u64,
}

/// Cook the static collision of an already-loaded scene world.
///
/// `load_model` resolves a `MeshRenderer::mesh_path` to a loaded model. No file I/O
/// happens here — callers write the returned bytes. `progress` is told how much
/// is done, from 0 to 1.
pub fn cook_scene(
    world: &World,
    scene_name: &str,
    streamed: Streamed,
    load_model: &mut dyn FnMut(&str) -> Option<Model>,
    progress: &dyn Fn(f32),
) -> Result<CookedScene, String> {
    let mut warnings = Vec::new();
    let mut tris = gather_mesh_triangles(world, load_model, progress, &mut warnings);
    tris.extend(gather_primitive_triangles(world, &mut warnings));

    let tris = subdivide_oversized(drop_degenerate(tris, &mut warnings), &mut warnings);
    let (positions, tris) = weld(tris);
    let format_version = match streamed.ground.is_empty() {
        true => TRIANGLES_VERSION,
        false => HEIGHTS_VERSION,
    };
    let chunks = assign_and_emit(&positions, &tris, streamed)?;

    let manifest = CollisionManifest {
        scene: scene_name.to_string(),
        format_version,
        cooker_hash: COOKER_VERSION_HASH,
        chunk_size: CHUNK_SIZE,
        chunks: chunks
            .iter()
            .map(|(coord, bytes)| ManifestChunk {
                coord: [coord.x, coord.y],
                content_hash: fnv1a_64(bytes),
            })
            .collect(),
    };
    Ok(CookedScene {
        chunks,
        manifest,
        warnings,
    })
}

// ------------------------------------------------------------------ gather

fn sorted_by_guid<C>(world: &World, mut visit: impl FnMut(hecs::Entity, uuid::Uuid))
where
    C: hecs::Query,
{
    let mut entities: Vec<(uuid::Uuid, hecs::Entity)> = world
        .query::<&EntityGuid>()
        .with::<C>()
        .iter()
        .map(|(e, guid)| (guid.0, e))
        .collect();
    entities.sort_by_key(|(guid, _)| *guid.as_bytes());
    for (guid, entity) in entities {
        visit(entity, guid);
    }
}

fn gather_mesh_triangles(
    world: &World,
    load_model: &mut dyn FnMut(&str) -> Option<Model>,
    progress: &dyn Fn(f32),
    warnings: &mut Vec<String>,
) -> Vec<SourceTri> {
    // (guid, mesh_path, world matrix), sorted by GUID so that the order is always the same.
    let mut sources: Vec<(uuid::Uuid, String, Mat4)> = Vec::new();
    let entities: Vec<(uuid::Uuid, hecs::Entity)> = world
        .query::<&EntityGuid>()
        .with::<(&MeshRenderer, &StaticCollision)>()
        .iter()
        .map(|(e, guid)| (guid.0, e))
        .collect();
    for (guid, entity) in entities {
        let mesh_path = world
            .get::<&MeshRenderer>(entity)
            .expect("queried")
            .mesh_path
            .clone();
        sources.push((
            guid,
            mesh_path,
            hierarchy::get_world_transform(world, entity),
        ));
    }
    sources.sort_by_key(|(guid, _, _)| *guid.as_bytes());

    let mut out = Vec::new();
    // Loading takes most of the time; the rest counts as one more mesh.
    let steps = sources.len() + 1;
    for (done, (guid, mesh_path, m)) in sources.into_iter().enumerate() {
        progress(done as f32 / steps as f32);
        // Nobody has picked one yet. Nothing is drawn there either.
        if mesh_path.is_empty() {
            warnings.push(format!("entity {guid}: it has no mesh — skipped"));
            continue;
        }
        let geoms = if mesh_path.starts_with("__primitive__/") {
            let Some(geom) = primitive_collision_geometry(&mesh_path) else {
                warnings.push(format!(
                    "entity {guid}: unknown primitive mesh '{mesh_path}' — skipped"
                ));
                continue;
            };
            vec![geom]
        } else {
            let Some(model) = load_model(&mesh_path) else {
                // The caller knows why.
                continue;
            };
            let (geoms, skinned) = model_collision_geometry(&model);
            if skinned > 0 {
                warnings.push(format!(
                    "entity {guid}: mesh '{mesh_path}' has {skinned} skinned submesh(es) — skipped"
                ));
            }
            geoms
        };
        let flip = m.determinant() < 0.0;
        let mut tri_index: u32 = 0;
        for geom in geoms {
            for tri in geom.indices.as_chunks::<3>().0 {
                let mut v = [Vec3::ZERO; 3];
                for (k, &i) in tri.iter().enumerate() {
                    let p = geom.positions[i as usize];
                    let w = m * Vec4::new(p.x, p.y, p.z, 1.0);
                    v[k] = Vec3::new(w.x, w.y, w.z);
                }
                if flip {
                    v.swap(1, 2);
                }
                out.push(SourceTri {
                    v,
                    id: stable_id(&guid, tri_index),
                });
                tri_index += 1;
            }
        }
    }
    out
}

fn gather_primitive_triangles(world: &World, warnings: &mut Vec<String>) -> Vec<SourceTri> {
    let mut out = Vec::new();
    sorted_by_guid::<(&Transform, &RigidBody, &Collider)>(world, |entity, guid| {
        let rb = world.get::<&RigidBody>(entity).expect("queried");
        let col = world.get::<&Collider>(entity).expect("queried");
        if rb.body_type != RigidBodyType::Static || col.is_sensor {
            return;
        }
        let place = WorldPlace::of(world, entity);
        if place.is_scaled() {
            warnings.push(format!(
                "entity {guid}: a primitive collider ignores a scale, of parents too, at runtime and in cooking (a rotation that is not of unit length counts as one)"
            ));
        }
        let local = match &col.shape {
            ColliderShape::Cuboid { half_extents } => {
                tessellate_cuboid(Vec3::new(half_extents.x, half_extents.y, half_extents.z))
            }
            ColliderShape::Ball { radius } => tessellate_capsule(*radius, 0.0),
            ColliderShape::Capsule {
                half_height,
                radius,
            } => tessellate_capsule(*radius, *half_height),
        };
        for (tri_index, tri) in local.into_iter().enumerate() {
            let v = tri.map(|p| exact_rot::rotate(place.rotation(), p) + place.position());
            out.push(SourceTri {
                v,
                id: stable_id(&guid, tri_index as u32),
            });
        }
    });
    out
}

/// The entity's GUID and the number of the triangle in it, hashed.
fn stable_id(guid: &uuid::Uuid, tri_index: u32) -> u64 {
    let mut bytes = [0u8; 20];
    bytes[..16].copy_from_slice(guid.as_bytes());
    bytes[16..].copy_from_slice(&tri_index.to_le_bytes());
    entity_id(fnv1a_64(&bytes))
}

// -------------------------------------------------------------- filtering

fn is_degenerate(v: &[Vec3; 3]) -> bool {
    let has_area = (v[1] - v[0]).cross(v[2] - v[0]).length_squared() > 1e-12;
    !has_area || !v.iter().all(|p| p.is_finite())
}

fn drop_degenerate(tris: Vec<SourceTri>, warnings: &mut Vec<String>) -> Vec<SourceTri> {
    let before = tris.len();
    let out: Vec<SourceTri> = tris.into_iter().filter(|t| !is_degenerate(&t.v)).collect();
    let dropped = before - out.len();
    if dropped > 0 {
        warnings.push(format!(
            "dropped {dropped} degenerate/non-finite triangle(s)"
        ));
    }
    out
}

fn subdivide_oversized(tris: Vec<SourceTri>, warnings: &mut Vec<String>) -> Vec<SourceTri> {
    let max_span = MAX_TRI_SPAN_CHUNKS * CHUNK_SIZE;
    let mut out = Vec::with_capacity(tris.len());
    let mut split_count = 0usize;
    for tri in tris {
        let before = out.len();
        subdivide_rec(tri, max_span, 0, &mut out);
        if out.len() - before > 1 {
            split_count += 1;
        }
    }
    if split_count > 0 {
        warnings.push(format!(
            "subdivided {split_count} oversized triangle(s) (> {MAX_TRI_SPAN_CHUNKS} chunks); \
             consider splitting the source geometry"
        ));
    }
    out
}

fn subdivide_rec(tri: SourceTri, max_span: f32, depth: u32, out: &mut Vec<SourceTri>) {
    let min = tri.v[0].min(tri.v[1]).min(tri.v[2]);
    let max = tri.v[0].max(tri.v[1]).max(tri.v[2]);
    let span = max - min;
    if depth >= 16 || (span.x <= max_span && span.y <= max_span) {
        out.push(tri);
        return;
    }
    // Split the longest edge at its midpoint; both halves keep the source id
    // (earliest-TOI-per-id query semantics stay correct).
    let mut longest = 0;
    let mut best = -1.0f32;
    for e in 0..3 {
        let len = (tri.v[(e + 1) % 3] - tri.v[e]).length_squared();
        if len > best {
            best = len;
            longest = e;
        }
    }
    let (a, b, c) = (longest, (longest + 1) % 3, (longest + 2) % 3);
    let mid = (tri.v[a] + tri.v[b]) * 0.5;
    subdivide_rec(
        SourceTri {
            v: [tri.v[a], mid, tri.v[c]],
            id: tri.id,
        },
        max_span,
        depth + 1,
        out,
    );
    subdivide_rec(
        SourceTri {
            v: [mid, tri.v[b], tri.v[c]],
            id: tri.id,
        },
        max_span,
        depth + 1,
        out,
    );
}

// ----------------------------------------------------------------- welding

struct WeldedTri {
    indices: [u32; 3],
    id: u64,
}

fn weld(tris: Vec<SourceTri>) -> (Vec<Vec3>, Vec<WeldedTri>) {
    let inv_eps = 1.0 / WELD_EPSILON;
    let mut map: HashMap<[i64; 3], u32> = HashMap::new();
    let mut positions: Vec<Vec3> = Vec::new();
    let mut out = Vec::with_capacity(tris.len());
    for tri in &tris {
        let mut indices = [0u32; 3];
        for (k, p) in tri.v.iter().enumerate() {
            let key = [
                (p.x * inv_eps).round() as i64,
                (p.y * inv_eps).round() as i64,
                (p.z * inv_eps).round() as i64,
            ];
            indices[k] = *map.entry(key).or_insert_with(|| {
                positions.push(*p);
                (positions.len() - 1) as u32
            });
        }
        out.push(WeldedTri {
            indices,
            id: tri.id,
        });
    }
    (positions, out)
}

// ---------------------------------------------------------------- chunking

/// The triangles of a chunk, which has vertices of its own.
#[derive(Default)]
struct ChunkBuild {
    remap: HashMap<u32, u32>,
    trimesh: TriMeshSection,
    ground: Option<CellHeights>,
}

impl ChunkBuild {
    fn local_aabb(&self) -> ([f32; 3], [f32; 3]) {
        let vertices = self.trimesh.vertices.iter().copied().map(Vec3::from);
        let ground = self.ground.iter().flat_map(|heights| heights.iter());
        // Any height may be at any corner: the ground fills its cell.
        let ground = ground.flat_map(|&z| [0.0, CHUNK_SIZE].map(|at| Vec3::new(at, at, z)));
        let none = (Vec3::MAX, Vec3::MIN);
        let all = vertices.chain(ground);
        let (min, max) = all.fold(none, |(min, max), at| (min.min(at), max.max(at)));
        (min.to_array(), max.to_array())
    }
}

fn assign_and_emit(
    positions: &[Vec3],
    tris: &[WeldedTri],
    streamed: Streamed,
) -> Result<Vec<(IVec2, Vec<u8>)>, String> {
    // By row and column, as they are written.
    let mut chunks: BTreeMap<(i32, i32), ChunkBuild> = BTreeMap::new();
    for (cell, heights) in streamed.ground {
        chunks.entry((cell.y, cell.x)).or_default().ground = Some(heights);
    }
    for tri in tris {
        // Welded triangles that collapsed to zero area contribute nothing.
        if tri.indices[0] == tri.indices[1]
            || tri.indices[1] == tri.indices[2]
            || tri.indices[0] == tri.indices[2]
        {
            continue;
        }
        let p = tri.indices.map(|i| positions[i as usize]);
        let min = p[0].min(p[1]).min(p[2]);
        let max = p[0].max(p[1]).max(p[2]);
        for coord in world_grid::chunks_overlapping(min, max) {
            let build = chunks.entry((coord.y, coord.x)).or_default();
            let mut local = [0u32; 3];
            for (k, &gi) in tri.indices.iter().enumerate() {
                local[k] = *build.remap.entry(gi).or_insert_with(|| {
                    let lp = world_grid::world_to_local(coord, positions[gi as usize]);
                    build.trimesh.vertices.push([lp.x, lp.y, lp.z]);
                    (build.trimesh.vertices.len() - 1) as u32
                });
            }
            build.trimesh.indices.push(local);
            build.trimesh.triangle_ids.push(tri.id);
            build.trimesh.triangle_flags.push(0);
        }
    }

    for (list, props) in &streamed.props {
        for (i, prop) in props.iter().enumerate() {
            if let Some(shape) = &streamed.shapes[prop.kind as usize] {
                add_prop(&mut chunks, shape, prop, &format!("{list}#{i}"));
            }
        }
    }

    let chunks = chunks.into_iter().map(|((y, x), build)| {
        let coord = IVec2::new(x, y);
        let data = ChunkData {
            coord,
            local_aabb: build.local_aabb(),
            trimesh: Some(build.trimesh),
            heights: build
                .ground
                .map(|heights| HeightSection { flags: 0, heights }),
        };
        let bytes = write_chunk(&data, COOKER_VERSION_HASH);
        Ok((coord, bytes.map_err(|e| format!("cell {coord}: {e}"))?))
    });
    chunks.collect()
}

/// Its triangles, each in the chunks that it overlaps. They are not welded: a prop touches no
/// other, and its mesh is made for this. `name` is another one for each prop.
fn add_prop(
    chunks: &mut BTreeMap<(i32, i32), ChunkBuild>,
    shape: &CollisionMeshGeometry,
    prop: &Prop,
    name: &str,
) {
    let matrix = prop.matrix();
    let place = |at: &Vec3| matrix.transform_point3(*at);
    let positions: Vec<Vec3> = shape.positions.iter().map(place).collect();
    // The number of each corner in the chunks that have it.
    let mut remap: HashMap<(IVec2, u32), u32> = HashMap::new();
    for (number, tri) in shape.indices.as_chunks::<3>().0.iter().enumerate() {
        let p = tri.map(|i| positions[i as usize]);
        if is_degenerate(&p) {
            continue;
        }
        let id = prop_id(fnv1a_64(format!("{name}#{number}").as_bytes()));
        let (min, max) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
        for coord in world_grid::chunks_overlapping(min, max) {
            let trimesh = &mut chunks.entry((coord.y, coord.x)).or_default().trimesh;
            let local = tri.map(|i| {
                *remap.entry((coord, i)).or_insert_with(|| {
                    let at = world_grid::world_to_local(coord, positions[i as usize]);
                    trimesh.vertices.push(at.to_array());
                    trimesh.vertices.len() as u32 - 1
                })
            });
            trimesh.indices.push(local);
            trimesh.triangle_ids.push(id);
            trimesh.triangle_flags.push(0);
        }
    }
}

// ------------------------------------------------------------ tessellation

/// 12 triangles, CCW outward winding, Z-up local space.
fn tessellate_cuboid(he: Vec3) -> Vec<[Vec3; 3]> {
    let c = |sx: f32, sy: f32, sz: f32| Vec3::new(sx * he.x, sy * he.y, sz * he.z);
    let quads = [
        // +X, -X, +Y, -Y, +Z, -Z (each CCW viewed from outside)
        [
            c(1., -1., -1.),
            c(1., 1., -1.),
            c(1., 1., 1.),
            c(1., -1., 1.),
        ],
        [
            c(-1., 1., -1.),
            c(-1., -1., -1.),
            c(-1., -1., 1.),
            c(-1., 1., 1.),
        ],
        [
            c(1., 1., -1.),
            c(-1., 1., -1.),
            c(-1., 1., 1.),
            c(1., 1., 1.),
        ],
        [
            c(-1., -1., -1.),
            c(1., -1., -1.),
            c(1., -1., 1.),
            c(-1., -1., 1.),
        ],
        [
            c(-1., -1., 1.),
            c(1., -1., 1.),
            c(1., 1., 1.),
            c(-1., 1., 1.),
        ],
        [
            c(-1., 1., -1.),
            c(1., 1., -1.),
            c(1., -1., -1.),
            c(-1., -1., -1.),
        ],
    ];
    let mut out = Vec::with_capacity(12);
    for q in quads {
        out.push([q[0], q[1], q[2]]);
        out.push([q[0], q[2], q[3]]);
    }
    out
}

/// Lat-long tessellation of a capsule with axis +Z (half_height = 0 gives a
/// ball). The equator ring is emitted twice, offset ±half_height — the strip
/// between the two copies forms the cylinder wall. Pole rings collapse to
/// points; the resulting zero-area triangles are welded/dropped downstream.
fn tessellate_capsule(radius: f32, half_height: f32) -> Vec<[Vec3; 3]> {
    use std::f32::consts::PI;
    let mut rings: Vec<Vec<Vec3>> = Vec::new();
    let half_rings = SPHERE_RINGS / 2;
    let mut push_ring = |lat: f32, z_off: f32| {
        let (rz, rl) = (radius * libm::sinf(lat), radius * libm::cosf(lat));
        rings.push(
            (0..SPHERE_SEGMENTS)
                .map(|j| {
                    let a = 2.0 * PI * j as f32 / SPHERE_SEGMENTS as f32;
                    Vec3::new(rl * libm::cosf(a), rl * libm::sinf(a), rz + z_off)
                })
                .collect(),
        );
    };
    for i in 0..=half_rings {
        push_ring(
            -PI / 2.0 + PI / 2.0 * i as f32 / half_rings as f32,
            -half_height,
        );
    }
    for i in 0..=half_rings {
        push_ring(PI / 2.0 * i as f32 / half_rings as f32, half_height);
    }

    let mut out = Vec::new();
    for w in rings.windows(2) {
        let (lo, hi) = (&w[0], &w[1]);
        for j in 0..SPHERE_SEGMENTS {
            let jn = (j + 1) % SPHERE_SEGMENTS;
            out.push([lo[j], lo[jn], hi[jn]]);
            out.push([lo[j], hi[jn], hi[j]]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::collision::format::read_chunk;

    fn no_models(_: &str) -> Option<Model> {
        None
    }

    fn fixed_cuboid(world: &mut World, pos: Vec3, half: f32) {
        world.spawn((
            EntityGuid(uuid::Uuid::new_v4()),
            Transform::new(pos),
            RigidBody::fixed(),
            Collider::cuboid(half, half, half),
        ));
    }

    #[test]
    fn cooks_fixed_cuboid_into_chunk() {
        let mut world = World::new();
        fixed_cuboid(&mut world, Vec3::new(10.0, 10.0, 0.0), 1.0);
        let cooked =
            cook_scene(&world, "test", Streamed::default(), &mut no_models, &|_| {}).unwrap();
        assert_eq!(cooked.chunks.len(), 1);
        assert_eq!(cooked.chunks[0].0, IVec2::new(0, 0));
        let data = read_chunk(&cooked.chunks[0].1).unwrap();
        assert_eq!(data.trimesh.as_ref().unwrap().indices.len(), 12);
        assert_eq!(data.trimesh.as_ref().unwrap().vertices.len(), 8); // welded corners
        assert_eq!(cooked.manifest.chunks.len(), 1);
    }

    #[test]
    fn cooks_primitive_mesh_without_model_loader() {
        let mut world = World::new();
        world.spawn((
            EntityGuid(uuid::Uuid::new_v4()),
            Transform::new(Vec3::new(10.0, 10.0, 0.0)),
            MeshRenderer {
                mesh_path: "__primitive__/Cube".to_string(),
                ..Default::default()
            },
            StaticCollision,
        ));
        let cooked =
            cook_scene(&world, "test", Streamed::default(), &mut no_models, &|_| {}).unwrap();
        assert!(cooked.warnings.is_empty(), "{:?}", cooked.warnings);
        assert_eq!(cooked.chunks.len(), 1);
        let data = read_chunk(&cooked.chunks[0].1).unwrap();
        assert_eq!(data.trimesh.as_ref().unwrap().indices.len(), 12);
    }

    /// Beside each other in the cell that has both, and the box is around both.
    #[test]
    fn the_ground_is_cooked_as_heights() {
        let mut world = World::new();
        fixed_cuboid(&mut world, Vec3::new(70.0, 10.0, 0.0), 1.0);
        let heights = |z| -> CellHeights { Box::new([z; 33 * 33]) };
        let ground = [(IVec2::ZERO, heights(3.0)), (IVec2::X, heights(4.0))];
        let ground = Streamed {
            ground: ground.into(),
            ..Default::default()
        };
        let cooked = cook_scene(&world, "test", ground, &mut no_models, &|_| {}).unwrap();
        assert_eq!(cooked.manifest.format_version, HEIGHTS_VERSION);
        let [(west, first), (east, second)] = &cooked.chunks[..] else {
            panic!("{:?}", cooked.manifest.chunks);
        };
        assert_eq!((*west, *east), (IVec2::ZERO, IVec2::X));
        let [first, second] = [first, second].map(|bytes| read_chunk(bytes).unwrap());
        assert_eq!(first.trimesh, None);
        assert_eq!(first.heights.unwrap().heights, heights(3.0));
        assert_eq!(first.local_aabb, ([0.0, 0.0, 3.0], [64.0, 64.0, 3.0]));
        assert_eq!(second.heights.unwrap().heights, heights(4.0));
        assert_eq!(second.local_aabb, ([0.0, 0.0, -1.0], [64.0, 64.0, 4.0]));
        let ids = second.trimesh.unwrap().triangle_ids;
        assert!(ids.len() == 12 && ids.iter().all(|id| id >> 62 == 2));
    }

    /// Each corner once in a chunk, and one id for a triangle in all chunks that have it.
    #[test]
    fn a_prop_is_in_the_cells_that_it_reaches() {
        let corners = [
            (0.0, 0.0, 1.0),
            (1.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            (-1.0, -1.0, 0.0),
        ];
        let pyramid = CollisionMeshGeometry {
            positions: corners.map(Vec3::from).to_vec(),
            // The last one has no area.
            indices: vec![0, 1, 2, 0, 2, 3, 0, 3, 1, 1, 1, 2],
        };
        let prop = |kind, x| Prop {
            kind,
            place: Vec3::new(x, 10.0, 5.0),
            size: 2.0,
            heading: glam::Vec2::Y,
        };
        let streamed = || Streamed {
            ground: Ground::new(),
            shapes: vec![None, Some(pyramid.clone())],
            props: vec![
                (
                    "a".into(),
                    vec![prop(0, 200.0), prop(1, 20.0), prop(1, 64.0)],
                ),
                ("b".into(), vec![prop(1, 20.0)]),
            ],
        };
        let cook = || {
            let no_models = &mut no_models;
            cook_scene(&World::new(), "test", streamed(), no_models, &|_| {}).unwrap()
        };
        let cooked = cook();
        assert_eq!(cooked.chunks, cook().chunks);
        let cells: Vec<IVec2> = cooked.chunks.iter().map(|(cell, _)| *cell).collect();
        assert_eq!(
            cells,
            [IVec2::ZERO, IVec2::X],
            "none for a prop without a shape"
        );
        let [west, east] = [0, 1].map(|i| {
            let chunk = read_chunk(&cooked.chunks[i].1).unwrap();
            chunk.trimesh.unwrap()
        });
        // One triangle of the prop on the border only touches it, and that counts for the east.
        assert_eq!(
            (west.vertices.len(), west.indices.len()),
            (3 * 4, 3 * 3 - 1)
        );
        assert_eq!((east.vertices.len(), east.indices.len()), (4, 3));
        assert!(east.triangle_ids.iter().all(|id| id >> 62 == 1));
        let ids: std::collections::BTreeSet<_> = west.triangle_ids.iter().collect();
        assert_eq!(ids.len(), 8);
        let shared = east.triangle_ids.iter().filter(|id| ids.contains(id));
        assert_eq!(shared.count(), 2);
        // Turned to the left: its X axis points along Y.
        let of_first = &west.vertices[..4];
        assert!(of_first.contains(&[20.0, 12.0, 5.0]) && of_first.contains(&[20.0, 10.0, 7.0]));
    }

    #[test]
    fn border_cuboid_duplicates_into_both_chunks() {
        let mut world = World::new();
        // Straddles the x = 64 chunk border.
        fixed_cuboid(&mut world, Vec3::new(CHUNK_SIZE, 10.0, 0.0), 1.0);
        let cooked =
            cook_scene(&world, "test", Streamed::default(), &mut no_models, &|_| {}).unwrap();
        let coords: Vec<IVec2> = cooked.chunks.iter().map(|(c, _)| *c).collect();
        assert_eq!(coords, vec![IVec2::new(0, 0), IVec2::new(1, 0)]);
        // The -X face (x = 63) lies wholly in chunk (0,0), the +X face (x = 65)
        // wholly in (1,0); the remaining 8 spanning triangles duplicate into both.
        for (_, bytes) in &cooked.chunks {
            let data = read_chunk(bytes).unwrap();
            assert_eq!(data.trimesh.as_ref().unwrap().indices.len(), 10);
        }
    }

    #[test]
    fn dynamic_and_sensor_colliders_excluded() {
        let mut world = World::new();
        world.spawn((
            EntityGuid(uuid::Uuid::new_v4()),
            Transform::new(Vec3::ZERO),
            RigidBody::dynamic(),
            Collider::cuboid(1.0, 1.0, 1.0),
        ));
        world.spawn((
            EntityGuid(uuid::Uuid::new_v4()),
            Transform::new(Vec3::new(5.0, 5.0, 0.0)),
            RigidBody::fixed(),
            Collider::cuboid(1.0, 1.0, 1.0).as_sensor(),
        ));
        let cooked =
            cook_scene(&world, "test", Streamed::default(), &mut no_models, &|_| {}).unwrap();
        assert!(cooked.chunks.is_empty());
    }

    #[test]
    fn deterministic_recook() {
        let mut world = World::new();
        let guid = uuid::Uuid::from_u128(42);
        world.spawn((
            EntityGuid(guid),
            Transform::new(Vec3::new(3.0, 4.0, 5.0)),
            RigidBody::fixed(),
            Collider::capsule(1.0, 0.5),
        ));
        let a = cook_scene(&world, "test", Streamed::default(), &mut no_models, &|_| {}).unwrap();
        let b = cook_scene(&world, "test", Streamed::default(), &mut no_models, &|_| {}).unwrap();
        assert_eq!(a.chunks, b.chunks);
        assert_eq!(a.manifest, b.manifest);
    }

    /// Where the running game has its body, too, also when a rotation is not of unit
    /// length.
    #[test]
    fn a_child_is_cooked_where_it_stands_in_the_world() {
        let id = || EntityGuid(uuid::Uuid::from_u128(42));
        let wall = || (id(), RigidBody::fixed(), Collider::cuboid(2.0, 0.5, 0.5));
        let mut nested = World::new();
        let mut parent = Transform::new(Vec3::new(10.0, 20.0, 1.0));
        parent.rotation = glam::Quat::from_rotation_z(1.0) * 1.4;
        let parent = nested.spawn((parent,));
        let child = nested.spawn(wall());
        let _ = nested.insert_one(child, Transform::new(Vec3::new(3.0, 1.0, 2.0)));
        assert!(hierarchy::set_parent(&mut nested, child, parent));
        let place = WorldPlace::of(&nested, child);
        assert!(place.position().distance(Vec3::new(10.0, 20.0, 1.0)) > 3.0);

        let mut flat = World::new();
        let root = flat.spawn(wall());
        let mut transform = Transform::new(place.position());
        transform.rotation = place.rotation();
        let _ = flat.insert_one(root, transform);

        let mut physics = rust_engine::engine::physics::PhysicsWorld::new();
        physics.follow(&nested);
        let cook = |world: &World| {
            cook_scene(world, "test", Streamed::default(), &mut no_models, &|_| {}).unwrap()
        };
        let (nested, flat) = (cook(&nested), cook(&flat));
        // Drawn, it is bigger than its body, as with a scale.
        assert_eq!((nested.warnings.len(), flat.warnings.len()), (1, 0));
        assert_eq!(nested.chunks, flat.chunks);

        let [(coord, bytes)] = &nested.chunks[..] else {
            panic!("it is in the middle of one");
        };
        assert_eq!(*coord, IVec2::ZERO);
        let (min, max) = read_chunk(bytes).unwrap().local_aabb;
        let body = physics.collider_set.iter().next().expect("a body").1;
        let body = body.compute_aabb();
        for axis in 0..3 {
            assert!((min[axis] - body.mins[axis]).abs() < 1e-3, "{axis}");
            assert!((max[axis] - body.maxs[axis]).abs() < 1e-3, "{axis}");
        }
    }

    #[test]
    fn oversized_triangle_is_subdivided() {
        // A giant floor triangle spanning many chunks must cook without a
        // single chunk holding a triangle bigger than the span limit.
        let mut world = World::new();
        fixed_cuboid(&mut world, Vec3::ZERO, 200.0);
        let cooked =
            cook_scene(&world, "test", Streamed::default(), &mut no_models, &|_| {}).unwrap();
        assert!(cooked.warnings.iter().any(|w| w.contains("subdivided")));
        for (coord, bytes) in &cooked.chunks {
            let data = read_chunk(bytes).unwrap();
            assert_eq!(data.coord, *coord);
        }
    }

    #[test]
    fn capsule_tessellation_is_closed_and_finite() {
        let tris = tessellate_capsule(0.5, 1.0);
        assert!(!tris.is_empty());
        for t in &tris {
            assert!(t.iter().all(|p| p.is_finite()));
            // Everything within radius+half_height of origin.
            assert!(t.iter().all(|p| p.length() <= 1.5 + 1e-4));
        }
    }
}
