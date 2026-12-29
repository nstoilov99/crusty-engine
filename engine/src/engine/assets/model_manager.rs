use crate::engine::rendering::common::GpuAllocator;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::Arc;
use vulkano::device::Device;

use super::asset_source::{content_key, AssetFiles};
use super::handle::{AssetId, Handle};
use super::model_loader::{read_model, Model};

/// One for all spellings of a path.
fn id_of(relative: &str) -> AssetId {
    AssetId::from_path(&content_key(relative))
}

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
        let id = id_of(relative);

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

        println!("Loading model: {relative}");
        let model_arc = Arc::new(read_model(&AssetFiles::game(), relative)?);
        cache.insert(id, model_arc.clone());
        Ok(Handle::new(id, model_arc))
    }

    /// The model if it is in the cache, else read for the caller alone: a mesh
    /// that the streamer loaded is not kept here. Such a one is read and parsed
    /// whole on every call: fine for a click, not for every frame.
    pub fn peek_or_read(&self, relative: &str) -> Result<Arc<Model>, Box<dyn std::error::Error>> {
        if let Some(model) = self.cache.read().get(&id_of(relative)) {
            return Ok(model.clone());
        }
        Ok(Arc::new(read_model(&AssetFiles::game(), relative)?))
    }

    pub fn is_loaded(&self, relative: &str) -> bool {
        self.cache.read().contains_key(&id_of(relative))
    }

    /// Puts `model` in the place of the one that was loaded, if one was.
    pub fn replace(&self, relative: &str, model: Model) {
        if let Some(loaded) = self.cache.write().get_mut(&id_of(relative)) {
            *loaded = Arc::new(model);
        }
    }

    /// Reads the model again the next time that something asks for it.
    pub fn forget(&self, relative: &str) {
        self.cache.write().remove(&id_of(relative));
    }

    pub fn clear_cache(&self) {
        self.cache.write().clear();
    }

    pub fn cache_size(&self) -> usize {
        self.cache.read().len()
    }
}
