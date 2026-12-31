//! Shared static-collision query layer.
//!
//! Cooked collision chunks (`.ccol`) are loaded and queried identically by
//! the client and the server WASM module. All cooked data and all queries
//! are Z-up world space; parry3d is the query backend (pinned to the exact
//! version the workspace lockfile resolves for rapier3d — see
//! `docs/roadmap/COMPLETED.md` ▸ Task M2).
//!
//! This crate does no I/O: callers hand chunk bytes to the store.
//!
pub mod battery;
#[cfg(not(target_arch = "wasm32"))]
pub mod cooked;
pub mod format;
pub mod heights;
pub mod store;

pub use store::{ChunkLoadError, ChunkStore, ContactHit, LoadedChunk, RayHit, ShapeHit};

/// What `use_world` of the server's module answers first when it was not
/// given a cell yet. Any other error does not go away by sending cells.
pub const CELL_MISSING: &str = "a cell is missing";

/// Stable per-triangle identity: hash of source-entity GUID + source triangle
/// index, or [`heights::ground_id`]. Powers seam dedup (a mesh's triangles on a border are
/// in the chunks on both sides, those of the ground in one) and golden-battery references.
///
/// The two highest bits say what it belongs to: 0 is the ground, 1 props, 2 entities. The
/// lowest id wins a tie, so the ground wins it.
pub type TriangleId = u64;

/// That of a triangle of an entity, made of a hash.
pub fn entity_id(hash: u64) -> TriangleId {
    2 << 62 | hash >> 2
}

/// That of a triangle of a prop, made of a hash.
pub fn prop_id(hash: u64) -> TriangleId {
    1 << 62 | hash >> 2
}

/// Per-triangle flags: material id in the low 16 bits; walkable/blocking bits
/// reserved for M6; the rest must be zero.
pub type TriangleFlags = u32;

pub const FLAGS_MATERIAL_MASK: TriangleFlags = 0xFFFF;

/// Force-walkable regardless of slope (M6 motion controller).
pub const FLAG_WALKABLE: TriangleFlags = 1 << 16;
/// Never walkable regardless of slope; wins over `FLAG_WALKABLE`.
pub const FLAG_BLOCKING: TriangleFlags = 1 << 17;

#[cfg(test)]
mod parry_pin {
    /// Validates the pinned parry3d API surface the plan relies on:
    /// `TriMesh::new` returns `Result` and builds its BVH internally.
    #[test]
    fn trimesh_builds() {
        use parry3d::math::Point;
        use parry3d::shape::TriMesh;

        let vertices = vec![
            Point::new(0.0_f32, 0.0, 0.0),
            Point::new(1.0, 0.0, 0.0),
            Point::new(0.0, 1.0, 0.0),
        ];
        let mesh = TriMesh::new(vertices, vec![[0u32, 1, 2]]).expect("valid trimesh");
        assert_eq!(mesh.num_triangles(), 1);
    }
}
