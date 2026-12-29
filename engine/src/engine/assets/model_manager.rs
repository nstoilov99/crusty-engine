use crate::engine::rendering::common::GpuAllocator;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use vulkano::device::Device;

use super::asset_source::{self, AssetFiles};
use super::handle::{AssetId, Handle};
use super::mesh_import::read_mesh;
use super::model_loader::{load_model, load_model_from_bytes, Model};

/// Manages 3D model loading and caching
pub struct ModelManager {
    _device: Arc<Device>,
    _allocator: Arc<GpuAllocator>,
    cache: RwLock<HashMap<AssetId, Arc<Model>>>,
}

impl ModelManager {
    pub fn new(device: Arc<Device>, allocator: Arc<GpuAllocator>) -> Self {
        Self {
            _device: device,
            _allocator: allocator,
            cache: RwLock::new(HashMap::new()),
        }
    }

    /// Load model by content-relative path (e.g. `"models/Duck.glb"`).
    /// Reads via the global asset source (pak or filesystem). Caches result.
    pub fn load(&self, relative: &str) -> Result<Handle<Model>, Box<dyn std::error::Error>> {
        let id = AssetId::from_path(relative);

        {
            let cache = self.cache.read();
            if let Some(model) = cache.get(&id) {
                return Ok(Handle::new(id, model.clone()));
            }
        }

        let mut cache = self.cache.write();
        if let Some(model) = cache.get(&id) {
            return Ok(Handle::new(id, model.clone()));
        }

        let model_arc = Arc::new(read_model(relative)?);
        cache.insert(id, model_arc.clone());
        Ok(Handle::new(id, model_arc))
    }

    /// The model if it is in the cache, else read for the caller alone: a mesh
    /// that the streamer loaded is not kept here. Such a one is read and parsed
    /// whole on every call: fine for a click, not for every frame.
    pub fn peek_or_read(&self, relative: &str) -> Result<Arc<Model>, Box<dyn std::error::Error>> {
        if let Some(model) = self.cache.read().get(&AssetId::from_path(relative)) {
            return Ok(model.clone());
        }
        Ok(Arc::new(read_model(relative)?))
    }

    /// Reload model from filesystem (editor only, for hot-reload).
    /// `fs_path` is an absolute filesystem path.
    pub fn reload(&self, fs_path: &str) -> Result<(), Box<dyn std::error::Error>> {
        let relative = asset_source::to_content_relative(fs_path);
        let id = AssetId::from_path(&relative);

        println!("Reloading model: {}", fs_path);
        let model = load_model(fs_path)?;

        let mut cache = self.cache.write();
        cache.insert(id, Arc::new(model));
        Ok(())
    }

    pub fn clear_cache(&self) {
        self.cache.write().clear();
    }

    pub fn cache_size(&self) -> usize {
        self.cache.read().len()
    }
}

/// Reads the native `.mesh` beside a source file if there is one: it loads
/// faster, and a packaged game need not have the source.
fn read_model(relative: &str) -> Result<Model, Box<dyn std::error::Error>> {
    let mesh = Path::new(relative).with_extension("mesh");
    let mesh = mesh.to_string_lossy();
    if asset_source::exists(&mesh) {
        println!("Loading native mesh: {mesh}");
        return read_mesh(&AssetFiles::game(), &mesh);
    }
    println!("Loading model: {relative}");
    // From disk by its path: a `.gltf` names other files beside it.
    match asset_source::file_on_disk(relative) {
        Some(file) => {
            load_model(&file.to_string_lossy()).map_err(|e| format!("'{relative}': {e}").into())
        }
        None => load_model_from_bytes(&asset_source::read_bytes(relative)?, relative),
    }
}
