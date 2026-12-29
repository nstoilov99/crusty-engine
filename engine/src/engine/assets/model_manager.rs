use crate::engine::rendering::common::GpuAllocator;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::Arc;
use vulkano::device::Device;

use super::asset_source;
use super::handle::{AssetId, Handle};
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

/// Prefers the native `.mesh` beside a source file, which loads faster.
fn read_model(relative: &str) -> Result<Model, Box<dyn std::error::Error>> {
    let mesh_relative = mesh_path_for(relative);
    let effective_path =
        if !asset_source::is_pak() && asset_source::resolve(&mesh_relative).exists() {
            println!("Loading native mesh: {}", mesh_relative);
            mesh_relative
        } else {
            println!("Loading model: {}", relative);
            relative.to_string()
        };

    if asset_source::is_pak() {
        let data = asset_source::read_bytes(&effective_path)?;
        load_model_from_bytes(&data, &effective_path)
    } else {
        let fs_path = asset_source::resolve(&effective_path);
        load_model(&fs_path.to_string_lossy())
    }
}

/// Convert a source model path to its native `.mesh` sibling path.
/// e.g. `"models/Duck.glb"` → `"models/Duck.mesh"`
fn mesh_path_for(relative: &str) -> String {
    let p = std::path::Path::new(relative);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("unknown");
    if let Some(parent) = p.parent().filter(|p| !p.as_os_str().is_empty()) {
        format!("{}/{}.mesh", parent.display(), stem)
    } else {
        format!("{}.mesh", stem)
    }
}
