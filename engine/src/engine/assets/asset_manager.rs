use crate::engine::rendering::common::gpu_context::GpuContext;
use glam::Vec3;
use std::sync::Arc;

use super::model_manager::ModelManager;
use super::texture_manager::TextureManager;
use crate::engine::audio::AudioAssetManager;
use crate::engine::math::Aabb;
use crate::engine::rendering::rendering_3d::{GeometryStore, GpuMesh, Vertex3D};
use crate::MeshManager;

/// Master asset manager - provides access to all asset types
pub struct AssetManager {
    pub textures: TextureManager,
    pub models: ModelManager,
    pub meshes: Arc<parking_lot::RwLock<MeshManager>>,
    pub audio: AudioAssetManager,
    geometry: Arc<GeometryStore>,
}

impl AssetManager {
    pub fn new(gpu: &GpuContext) -> Self {
        Self {
            textures: TextureManager::new(
                gpu.device.clone(),
                gpu.queue.clone(),
                gpu.memory_allocator.clone(),
                gpu.command_buffer_allocator.clone(),
            ),
            models: ModelManager::new(gpu.device.clone(), gpu.memory_allocator.clone()),
            meshes: Arc::new(parking_lot::RwLock::new(MeshManager::new())),
            audio: AudioAssetManager::new(),
            geometry: gpu.geometry.clone(),
        }
    }

    /// Load a model and upload it to GPU, returns (mesh indices, model handle)
    pub fn load_model_gpu(
        &self,
        path: &str,
    ) -> Result<
        (
            Vec<usize>,
            super::handle::Handle<super::model_loader::Model>,
        ),
        Box<dyn std::error::Error>,
    > {
        crate::profile_function!();

        // Load model from cache
        let model_handle = self.models.load(path)?;
        let model = model_handle.get();

        // Path mapping for path-based lookup. The copy to the GPU comes later.
        let mut meshes = self.meshes.write();
        let indices = {
            crate::profile_scope!("mesh_add");
            meshes.add_model_with_path(model, &self.geometry, Some(path))?
        };

        Ok((indices, model_handle))
    }

    /// Reload model from filesystem and re-upload to GPU.
    /// `fs_path` is the absolute filesystem path (from hot-reload watcher).
    pub fn reload_model_gpu(
        &self,
        fs_path: &str,
    ) -> Result<
        (
            Vec<usize>,
            super::handle::Handle<super::model_loader::Model>,
        ),
        Box<dyn std::error::Error>,
    > {
        self.models.reload(fs_path)?;

        let relative = super::asset_source::to_content_relative(fs_path);
        // Evict only this path's stale GPU meshes; other resident (possibly
        // streamed) meshes keep their slots.
        self.meshes.write().evict_path(&relative);
        self.load_model_gpu(&relative)
    }

    /// Add procedural geometry, returns its mesh index. The next frame copies
    /// it to the GPU.
    ///
    /// If `name` is provided, the mesh is registered under that path so
    /// `MeshRenderer.mesh_path` can reference it (e.g. `"__primitive__/Cube"`).
    pub fn upload_procedural_mesh(
        &self,
        vertices: &[Vertex3D],
        indices: &[u32],
    ) -> Result<usize, Box<dyn std::error::Error>> {
        self.upload_procedural_mesh_named(vertices, indices, None)
    }

    /// Add procedural geometry with an optional content-relative name.
    pub fn upload_procedural_mesh_named(
        &self,
        vertices: &[Vertex3D],
        indices: &[u32],
        name: Option<&str>,
    ) -> Result<usize, Box<dyn std::error::Error>> {
        crate::profile_scope!("upload_procedural_mesh");

        // Compute bounding sphere for frustum culling
        let (center, radius) = compute_bounding_sphere(vertices);

        // Compute AABB for frustum culling
        let aabb = Aabb::from_points(
            vertices
                .iter()
                .map(|v| Vec3::new(v.position[0], v.position[1], v.position[2])),
        );

        let mut meshes = self.meshes.write();
        let gpu_mesh = GpuMesh::new(
            &self.geometry,
            vertices,
            indices,
            center,
            radius,
            aabb.min,
            aabb.max,
        )?;
        let index = meshes.insert_mesh(gpu_mesh);

        if let Some(path) = name {
            meshes.register_path(path, vec![index]);
        }

        Ok(index)
    }

    /// Clear all caches
    pub fn clear_all_caches(&self) {
        self.textures.clear_cache();
        self.models.clear_cache();
        self.audio.clear_cache();
    }

    /// Get total cache statistics
    pub fn cache_stats(&self) -> CacheStats {
        CacheStats {
            textures: self.textures.cache_size(),
            models: self.models.cache_size(),
            audio: self.audio.cache_size(),
        }
    }
}

/// Compute bounding sphere for a set of vertices
fn compute_bounding_sphere(vertices: &[Vertex3D]) -> (Vec3, f32) {
    if vertices.is_empty() {
        return (Vec3::ZERO, 0.0);
    }

    // Compute center as average of all positions
    let sum: Vec3 = vertices
        .iter()
        .map(|v| Vec3::new(v.position[0], v.position[1], v.position[2]))
        .sum();
    let center = sum / vertices.len() as f32;

    // Compute radius as max distance from center
    let radius = vertices
        .iter()
        .map(|v| {
            let pos = Vec3::new(v.position[0], v.position[1], v.position[2]);
            (pos - center).length()
        })
        .fold(0.0f32, f32::max);

    (center, radius)
}

#[derive(Debug, Clone, Copy)]
pub struct CacheStats {
    pub textures: usize,
    pub models: usize,
    pub audio: usize,
}

impl std::fmt::Display for CacheStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Textures: {}, Models: {}, Audio: {}",
            self.textures, self.models, self.audio
        )
    }
}
