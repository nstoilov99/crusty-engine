pub mod asset_manager;
pub mod asset_source;
pub mod asset_type;
pub mod collision_geometry;
pub mod dependencies;
pub mod handle;
#[cfg(feature = "editor")]
pub mod hot_reload;
pub mod mesh_import;
pub mod metadata;
pub mod model_loader;
pub mod model_loader_fbx;
pub mod model_loader_gltf;
pub mod model_loader_obj;
pub mod model_manager;
pub mod pak;
pub mod texture;
pub mod texture_manager;

pub use asset_manager::{AssetManager, CacheStats};
#[cfg(feature = "asset-disk")]
pub use asset_source::content_root;
pub use asset_type::AssetType;
pub use dependencies::{AssetDependencies, DependencyStats};
pub use handle::{AssetId, Handle};
#[cfg(feature = "editor")]
pub use hot_reload::{HotReloadWatcher, ReloadEvent};
pub use mesh_import::{MeshImportMeta, MeshImportSettings, UpAxis};
pub use metadata::AssetMetadata;
pub use model_loader::{
    load_gltf, load_gltf_from_bytes, load_model, load_model_from_bytes, ImportedMaterial,
    LoadedMesh, Model, VertexBoneData,
};
pub use model_manager::ModelManager;
pub use texture::load_texture;
pub use texture_manager::TextureManager;
