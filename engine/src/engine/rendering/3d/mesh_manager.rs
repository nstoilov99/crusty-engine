use super::geometry_store::{GeometryStore, MeshGeometry, StagedMesh};
use super::shadow_mesh::coarse_levels;
use crate::engine::assets::model_loader::Model;
use crate::engine::math::Aabb;
use crate::engine::rendering::rendering_3d::Vertex3D;
use crate::engine::world::ground::GroundMesh;
use glam::Vec3;
use std::collections::HashMap;
use std::sync::Arc;

/// A mesh on the GPU and its bounds.
pub struct GpuMesh {
    pub geometry: Arc<MeshGeometry>,
    /// Bounding sphere center in local/model space (for frustum culling)
    pub center: Vec3,
    /// Bounding sphere radius (for frustum culling)
    pub radius: f32,
    /// Local-space AABB min (computed once at load time).
    pub aabb_min: Vec3,
    /// Local-space AABB max (computed once at load time).
    pub aabb_max: Vec3,
}

/// A mesh that only lacks its place on the GPU. A worker thread can make it.
pub struct StagedGpuMesh {
    mesh: StagedMesh,
    center: Vec3,
    radius: f32,
    bounds: Aabb,
}

impl StagedGpuMesh {
    /// Makes the coarse levels of a skinned mesh, which takes some milliseconds for a
    /// character.
    pub fn of_model(
        model: &Model,
        store: &GeometryStore,
    ) -> Result<Vec<Self>, Box<dyn std::error::Error>> {
        let meshes = model.meshes.iter().map(|mesh| {
            let coarse = coarse_levels(&mesh.vertices, &mesh.indices);
            Ok(Self {
                mesh: store.stage(&mesh.vertices, &mesh.indices, &coarse, None)?,
                center: mesh.center,
                radius: mesh.radius,
                bounds: Aabb::new(mesh.aabb_min, mesh.aabb_max),
            })
        });
        meshes.collect()
    }

    /// A piece of the ground.
    pub fn of_ground(
        ground: &GroundMesh,
        store: &GeometryStore,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let [whole, coarse @ ..] = &ground.levels;
        let bounds = ground.bounds;
        Ok(Self {
            mesh: store.stage(&ground.vertices, whole, coarse, Some(ground.errors))?,
            center: bounds.center(),
            radius: bounds.half_extents().length(),
            bounds,
        })
    }

    /// Its bytes reach the GPU with the next frame (`GeometryStore::upload`).
    pub fn place(self, store: &GeometryStore) -> Result<GpuMesh, Box<dyn std::error::Error>> {
        Ok(GpuMesh {
            geometry: store.place(self.mesh)?,
            center: self.center,
            radius: self.radius,
            aabb_min: self.bounds.min,
            aabb_max: self.bounds.max,
        })
    }
}

impl GpuMesh {
    /// With the coarse levels of a skinned mesh.
    pub fn new(
        store: &GeometryStore,
        vertices: &[Vertex3D],
        indices: &[u32],
        center: Vec3,
        radius: f32,
        aabb_min: Vec3,
        aabb_max: Vec3,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let coarse = coarse_levels(vertices, indices);
        Ok(Self {
            geometry: store.place(store.stage(vertices, indices, &coarse, None)?)?,
            center,
            radius,
            aabb_min,
            aabb_max,
        })
    }

    /// Their bytes reach the GPU with the next frame (`GeometryStore::upload`).
    pub fn of_model(
        model: &Model,
        store: &GeometryStore,
    ) -> Result<Vec<Self>, Box<dyn std::error::Error>> {
        place_all(StagedGpuMesh::of_model(model, store)?, store)
    }
}

fn place_all(
    staged: Vec<StagedGpuMesh>,
    store: &GeometryStore,
) -> Result<Vec<GpuMesh>, Box<dyn std::error::Error>> {
    let meshes = staged.into_iter().map(|mesh| mesh.place(store));
    meshes.collect()
}

/// Reference state of a path's meshes.
///
/// Pinned paths live for the manager's lifetime (resolver-loaded assets,
/// primitives). Streamed paths are refcounted by the world streamer and their
/// GPU slots are recycled when the count hits zero. "Pin wins": registering a
/// streamed path through the pinned API promotes it permanently.
enum RefState {
    Pinned,
    Streamed(u32),
}

struct PathEntry {
    indices: Vec<usize>,
    state: RefState,
    /// Its meshes were evicted and a streamer still holds it. Whoever loads it next
    /// gives it meshes again (`refill`).
    is_evicted: bool,
}

/// Manages GPU meshes in reusable slots.
///
/// Generic over the mesh type so the slot/refcount bookkeeping is testable
/// without a Vulkan device; the engine always uses `MeshManager<GpuMesh>`.
pub struct MeshManager<M = GpuMesh> {
    meshes: Vec<Option<M>>,
    free_slots: Vec<usize>,
    /// Map from content-relative asset path to GPU mesh slots
    path_index: HashMap<String, PathEntry>,
}

impl<M> MeshManager<M> {
    pub fn new() -> Self {
        Self {
            meshes: Vec::new(),
            free_slots: Vec::new(),
            path_index: HashMap::new(),
        }
    }

    fn alloc_slot(&mut self, mesh: M) -> usize {
        match self.free_slots.pop() {
            Some(slot) => {
                self.meshes[slot] = Some(mesh);
                slot
            }
            None => {
                self.meshes.push(Some(mesh));
                self.meshes.len() - 1
            }
        }
    }

    /// Bumps the streamed refcount if `path` is resident, returning its slots.
    /// Pinned paths return their slots without refcounting (pin wins).
    pub fn touch_streamed(&mut self, path: &str) -> Option<Vec<usize>> {
        let entry = self.path_index.get_mut(path)?;
        if let RefState::Streamed(n) = &mut entry.state {
            *n += 1;
        }
        Some(entry.indices.clone())
    }

    /// Inserts already-built meshes for a streamed path (refcount 1).
    /// Caller must ensure the path is not already resident.
    pub fn insert_streamed(&mut self, path: &str, meshes: Vec<M>) -> Vec<usize> {
        debug_assert!(
            !self.path_index.contains_key(path),
            "insert_streamed on resident path: {path}"
        );
        let indices: Vec<usize> = meshes.into_iter().map(|m| self.alloc_slot(m)).collect();
        self.path_index.insert(
            path.to_string(),
            PathEntry {
                indices: indices.clone(),
                state: RefState::Streamed(1),
                is_evicted: false,
            },
        );
        indices
    }

    /// Releases a streamed reference. On the last release the path's GPU
    /// slots are freed for reuse. No-op on pinned paths (pin wins).
    pub fn release_streamed(&mut self, path: &str) {
        let Some(entry) = self.path_index.get_mut(path) else {
            debug_assert!(false, "release_streamed on unknown path: {path}");
            return;
        };
        match &mut entry.state {
            RefState::Pinned => {}
            RefState::Streamed(n) => {
                *n -= 1;
                if *n == 0 {
                    let entry = self.path_index.remove(path).expect("entry exists");
                    for slot in entry.indices {
                        self.meshes[slot] = None;
                        self.free_slots.push(slot);
                    }
                }
            }
        }
    }

    /// Inserts a single pre-built mesh (pinned, unnamed). Returns its slot.
    pub fn insert_mesh(&mut self, mesh: M) -> usize {
        self.alloc_slot(mesh)
    }

    /// Gets a mesh by slot index
    pub fn get(&self, index: usize) -> Option<&M> {
        self.meshes.get(index).and_then(|slot| slot.as_ref())
    }

    /// Gets the first GPU mesh slot for a content-relative path.
    pub fn first_index_for_path(&self, path: &str) -> Option<usize> {
        self.path_index
            .get(path)
            .and_then(|e| e.indices.first().copied())
    }

    /// Gets all GPU mesh slots for a content-relative path.
    pub fn indices_for_path(&self, path: &str) -> Option<&[usize]> {
        self.path_index.get(path).map(|e| e.indices.as_slice())
    }

    /// Manually register a content-relative path → mesh slot mapping (pinned).
    /// Promotes an already-streamed path (pin wins).
    pub fn register_path(&mut self, path: &str, indices: Vec<usize>) {
        self.path_index.insert(
            path.to_string(),
            PathEntry {
                indices,
                state: RefState::Pinned,
                is_evicted: false,
            },
        );
    }

    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.path_index.keys().map(String::as_str)
    }

    /// Puts other meshes in the place of those of a resident path. Who streamed it
    /// still holds it.
    pub fn replace(&mut self, path: &str, meshes: Vec<M>) {
        let Some(mut entry) = self.path_index.remove(path) else {
            return;
        };
        for slot in entry.indices {
            self.meshes[slot] = None;
            self.free_slots.push(slot);
        }
        entry.indices = meshes.into_iter().map(|m| self.alloc_slot(m)).collect();
        entry.is_evicted = false;
        self.path_index.insert(path.to_string(), entry);
    }

    /// Removes a path's meshes regardless of ref state, freeing its slots. Who
    /// streamed it still holds it, without meshes.
    pub fn evict_path(&mut self, path: &str) {
        self.replace(path, Vec::new());
        match self.path_index.get_mut(path) {
            Some(entry) if matches!(entry.state, RefState::Streamed(_)) => entry.is_evicted = true,
            _ => drop(self.path_index.remove(path)),
        }
    }

    /// Number of live (occupied) mesh slots.
    pub fn mesh_count(&self) -> usize {
        self.meshes.len() - self.free_slots.len()
    }
}

impl MeshManager<GpuMesh> {
    fn add_meshes(
        &mut self,
        model: &Model,
        store: &GeometryStore,
    ) -> Result<Vec<usize>, Box<dyn std::error::Error>> {
        let meshes = GpuMesh::of_model(model, store)?.into_iter();
        Ok(meshes.map(|mesh| self.alloc_slot(mesh)).collect())
    }

    /// Gives a path that is held without meshes, since they were evicted, those of
    /// `model`.
    fn refill(
        &mut self,
        path: &str,
        model: &Model,
        store: &GeometryStore,
    ) -> Result<(), Box<dyn std::error::Error>> {
        if self.path_index.get(path).is_some_and(|e| e.is_evicted) {
            self.replace(path, GpuMesh::of_model(model, store)?);
        }
        Ok(())
    }

    /// Adds a model without a path mapping (pinned, unnamed).
    pub fn add_model(
        &mut self,
        model: &Model,
        store: &GeometryStore,
    ) -> Result<Vec<usize>, Box<dyn std::error::Error>> {
        self.add_meshes(model, store)
    }

    /// Adds a model with an optional content-relative path (pinned).
    pub fn add_model_with_path(
        &mut self,
        model: &Model,
        store: &GeometryStore,
        asset_path: Option<&str>,
    ) -> Result<Vec<usize>, Box<dyn std::error::Error>> {
        // Pin wins: a path already resident gets promoted, not added again.
        if let Some(path) = asset_path {
            self.refill(path, model, store)?;
            if let Some(entry) = self.path_index.get_mut(path) {
                entry.state = RefState::Pinned;
                return Ok(entry.indices.clone());
            }
        }

        let mesh_indices = self.add_meshes(model, store)?;

        if let Some(path) = asset_path {
            self.path_index.insert(
                path.to_string(),
                PathEntry {
                    indices: mesh_indices.clone(),
                    state: RefState::Pinned,
                    is_evicted: false,
                },
            );
        }

        Ok(mesh_indices)
    }

    /// Acquires a streamed reference to `path`, placing its meshes if they are not resident.
    /// Each acquire must be balanced by a `release_streamed`.
    pub fn acquire_streamed(
        &mut self,
        path: &str,
        staged: Vec<StagedGpuMesh>,
        store: &GeometryStore,
    ) -> Result<Vec<usize>, Box<dyn std::error::Error>> {
        if self.path_index.get(path).is_some_and(|it| it.is_evicted) {
            self.replace(path, place_all(staged, store)?);
        } else if !self.path_index.contains_key(path) {
            return Ok(self.insert_streamed(path, place_all(staged, store)?));
        }
        Ok(self.touch_streamed(path).unwrap_or_default())
    }
}

impl<M> Default for MeshManager<M> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streamed_refcount_frees_slots_on_last_release() {
        let mut mm: MeshManager<u32> = MeshManager::new();
        let indices = mm.insert_streamed("cell_a", vec![10, 11]);
        assert_eq!(indices, vec![0, 1]);
        assert_eq!(mm.mesh_count(), 2);

        assert_eq!(mm.touch_streamed("cell_a"), Some(vec![0, 1]));
        mm.release_streamed("cell_a");
        assert_eq!(mm.mesh_count(), 2); // still one ref held

        mm.release_streamed("cell_a");
        assert_eq!(mm.mesh_count(), 0);
        assert!(mm.get(0).is_none());
        assert!(mm.indices_for_path("cell_a").is_none());
    }

    #[test]
    fn a_replaced_mesh_is_still_held_by_who_streamed_it() {
        let mut mm: MeshManager<u32> = MeshManager::new();
        mm.insert_streamed("cell_a", vec![1, 2]);
        mm.touch_streamed("cell_a");
        mm.replace("cell_a", vec![3]);
        let slot = mm.first_index_for_path("cell_a").expect("resident");
        assert_eq!((mm.get(slot), mm.mesh_count()), (Some(&3), 1));

        mm.release_streamed("cell_a");
        assert_eq!(mm.mesh_count(), 1);
        mm.evict_path("cell_a");
        assert_eq!(mm.mesh_count(), 0);
        mm.replace("cell_a", vec![5]);
        assert_eq!(mm.mesh_count(), 1);
        mm.release_streamed("cell_a");
        assert_eq!(mm.mesh_count(), 0);

        mm.replace("cell_a", vec![4]);
        assert_eq!(mm.mesh_count(), 0, "nobody has it");
    }

    #[test]
    fn slots_are_reused_and_path_grouping_survives() {
        let mut mm: MeshManager<u32> = MeshManager::new();
        mm.insert_streamed("cell_a", vec![1, 2]);
        mm.insert_streamed("cell_b", vec![3]);
        mm.release_streamed("cell_a"); // frees slots 0, 1

        let indices = mm.insert_streamed("cell_c", vec![4, 5]);
        assert_eq!(indices.len(), 2);
        for &i in &indices {
            assert!(i < 2, "expected freed slot reuse, got {i}");
        }
        // Grouping intact per path after reuse
        assert_eq!(mm.indices_for_path("cell_b"), Some(&[2][..]));
        assert_eq!(mm.indices_for_path("cell_c").unwrap(), indices.as_slice());
        assert_eq!(*mm.get(indices[0]).unwrap(), 4);
        assert_eq!(*mm.get(indices[1]).unwrap(), 5);
    }

    #[test]
    fn pin_wins_over_streaming() {
        let mut mm: MeshManager<u32> = MeshManager::new();
        let indices = mm.insert_streamed("shared", vec![7]);
        // Resolver pins the same path (promotion)
        mm.register_path("shared", indices.clone());

        // Releases no longer free pinned meshes
        mm.release_streamed("shared");
        mm.release_streamed("shared");
        assert_eq!(mm.mesh_count(), 1);
        assert_eq!(mm.indices_for_path("shared"), Some(indices.as_slice()));

        // Touch on pinned returns slots without refcounting
        assert_eq!(mm.touch_streamed("shared"), Some(indices));
    }

    #[test]
    fn pinned_paths_never_freed() {
        let mut mm: MeshManager<u32> = MeshManager::new();
        let slot = mm.insert_mesh(9);
        mm.register_path("__primitive__/Cube", vec![slot]);
        mm.release_streamed("__primitive__/Cube"); // no-op
        assert_eq!(mm.mesh_count(), 1);
        assert_eq!(*mm.get(slot).unwrap(), 9);
    }
}
