//! What an import makes of a model's source file.
//!
//! The source is the asset: a scene names `models/Duck.glb`, and a graph names
//! a clip in it, `Defeated.fbx#Walk`. Their `.mesh` and `.anim` are made when
//! they are read, and kept in a cache beside the content folder that can be
//! deleted at any time. A packaged game has them in its pak, as
//! `models/Duck.glb.mesh` and `Defeated.fbx#Walk.anim`, and no source.
//!
//! What people decide about a source is in a file beside it, `Duck.glb.import`.

use super::asset_source::{clean, AssetFiles};
use super::mesh_import::{MaterialSlot, MeshImportSettings};
use super::model_loader::AnimEventMarker;
use serde::{Deserialize, Serialize};
use std::error::Error;

#[cfg(feature = "asset-disk")]
mod rule;
#[cfg(feature = "asset-disk")]
pub use rule::*;

/// The `.import` file of a source. Also that of a `.mesh` without one, which has
/// material slots and nothing else. A source without the file is imported with
/// the defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportFile {
    version: u32,
    #[serde(default)]
    pub settings: MeshImportSettings,
    /// The material of each part of the mesh, in their order.
    #[serde(default)]
    pub materials: Vec<MaterialSlot>,
    #[serde(default)]
    pub clips: Vec<ImportedClip>,
}

/// A clip that was given its name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportedClip {
    /// What stands behind the `#`.
    pub name: String,
    /// Its name in the source, which several clips can have.
    pub source: String,
    /// Tells it from others of that name.
    pub take: Take,
    #[serde(default)]
    pub events: Vec<AnimEventMarker>,
}

/// What a clip looks like, before the settings of the import. Not a hash, for the
/// last bit of a key can differ between Linux and Windows.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Take {
    pub seconds: f32,
    pub keys: usize,
    /// Of the size of every time and value.
    pub sum: f32,
    /// Of every time and value, each times a weight that comes from its place.
    pub shape: f32,
}

impl Default for ImportFile {
    fn default() -> Self {
        Self {
            version: Self::VERSION,
            settings: Default::default(),
            materials: Vec::new(),
            clips: Vec::new(),
        }
    }
}

impl ImportFile {
    const VERSION: u32 = 1;

    /// The path of the file that belongs to this asset.
    pub fn path(asset: &str) -> String {
        format!("{asset}.import")
    }

    /// The file of this asset, or the defaults if there is none.
    pub fn read(files: &AssetFiles, asset: &str) -> Result<Self, Box<dyn Error>> {
        let path = Self::path(&clean(asset));
        // Asked first, for a file that is read and missing is a fault of the pak.
        if !files.exists(&path) {
            return Ok(Self::default());
        }
        let file = Self::parse(&files.read_bytes(&path)?);
        file.map_err(|e| format!("'{path}': {e}").into())
    }

    fn parse(bytes: &[u8]) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Header {
            version: u32,
        }
        let header: Header = ron::de::from_bytes(bytes).map_err(|e| e.to_string())?;
        if header.version != Self::VERSION {
            return Err(format!(
                "is of version {}, and this engine reads version {}",
                header.version,
                Self::VERSION
            ));
        }
        ron::de::from_bytes(bytes).map_err(|e| e.to_string())
    }

    /// What a packaged game reads of it: the materials.
    #[cfg(feature = "asset-disk")]
    fn for_the_pak(&self) -> Self {
        Self {
            materials: self.materials.clone(),
            ..Default::default()
        }
    }
}

/// Whether a model is imported from this file.
pub fn is_source(path: &str) -> bool {
    let extension = path.rsplit_once('.').map(|(_, extension)| extension);
    extension.is_some_and(|extension| {
        ["gltf", "glb", "obj", "fbx"]
            .iter()
            .any(|source| extension.eq_ignore_ascii_case(source))
    })
}

/// The file that a name is of, and the clip in it: `Defeated.fbx#Walk` is `Walk`
/// of `Defeated.fbx`. Any other name is that of a file.
pub fn split_clip(name: &str) -> (&str, Option<&str>) {
    match name.rsplit_once('#') {
        Some((source, clip)) if is_source(source) => (source, Some(clip)),
        _ => (name, None),
    }
}

/// Whether the name is that of an animation clip, or of a file of clips.
pub fn is_clip(name: &str) -> bool {
    split_clip(name).1.is_some() || name.ends_with(".anim")
}

/// The file that an import makes for this name. `None` for a name that is
/// already that of the file.
fn product(name: &str) -> Option<String> {
    let (source, clip) = split_clip(name);
    let extension = if clip.is_some() { "anim" } else { "mesh" };
    is_source(source).then(|| format!("{name}.{extension}"))
}

/// The bytes of a `.mesh` or an `.anim`: of the file that `name` is, or of the
/// import that it stands for. That one is made here if it is not there yet.
pub fn read(files: &AssetFiles, name: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    let name = &clean(name);
    let Some(product) = product(name) else {
        return Ok(files.read_bytes(name)?);
    };
    #[cfg(feature = "asset-disk")]
    if let Some(folder) = files.folder() {
        return read_import(&folder, name);
    }
    if !files.is_pak() {
        let missing = "has to be imported, which this program was built without \
                       (cargo run -p game_client --features asset-disk)";
        return Err(format!("'{name}' {missing}").into());
    }
    Ok(files.read_bytes(&product)?)
}
