//! What an import makes of a model's source file.
//!
//! The source is the asset: a scene names `models/Duck.glb`, and a graph names
//! a clip in it, `Defeated.fbx#Walk`. Their `.mesh` and `.anim` are made when
//! they are read, and kept in a cache beside the content folder that can be
//! deleted at any time. A packaged game has them in its pak, as
//! `models/Duck.glb.mesh` and `Defeated.fbx#Walk.anim`, and no source.
//!
//! What people decide about a source is in a file beside it, `Duck.glb.import`.

use super::asset_source::{clean, stem, AssetFiles};
use super::asset_type::AssetType;
use super::mesh_import::{MaterialSlot, MeshImportSettings};
use super::model_loader::AnimEventMarker;
use serde::{Deserialize, Serialize};
use std::error::Error;
use std::path::Path;

#[cfg(feature = "asset-disk")]
mod clips;
#[cfg(feature = "asset-disk")]
mod content;
#[cfg(feature = "asset-disk")]
mod replacement;
#[cfg(feature = "asset-disk")]
pub use replacement::Replacement;
#[cfg(feature = "asset-disk")]
mod pack;
#[cfg(feature = "asset-disk")]
mod rule;
#[cfg(feature = "asset-disk")]
pub use clips::{read_clips, record_clips, save_events};
#[cfg(feature = "asset-disk")]
pub use content::{add, add_as, delete_asset, move_asset, Added};
#[cfg(feature = "asset-disk")]
pub use pack::{pack_directory, replace_sources};
#[cfg(feature = "asset-disk")]
pub use rule::{contents, forget, Contents};
#[cfg(all(test, feature = "asset-disk"))]
mod tests;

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

/// What the `.import` file of a source has after the name of that.
const IMPORT_SUFFIX: &str = ".import";

/// What a clip looks like, before the settings of the import. Not a hash, for the
/// last bit of a key can differ between Linux and Windows.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Take {
    pub seconds: f32,
    pub keys: usize,
    /// Of the size of every time and value.
    pub sum: f32,
    /// Of every time and value, each times a weight that comes from its place: from 0
    /// to 96/97, in turn. Files have it, so the weights cannot change.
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

impl content_format::Content for ImportFile {
    const KIND: &'static str = "import";
}

impl ImportFile {
    const VERSION: u32 = 1;

    /// The path of the file that belongs to this asset.
    pub fn path(asset: &str) -> String {
        format!("{asset}{IMPORT_SUFFIX}")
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
        let header: Header = content_format::read_part(bytes)?;
        if header.version != Self::VERSION {
            return Err(format!(
                "is of version {}, and this engine reads version {}",
                header.version,
                Self::VERSION
            ));
        }
        content_format::read(bytes)
    }

    #[cfg(feature = "asset-disk")]
    fn to_text(&self) -> Result<String, Box<dyn Error>> {
        Ok(ron::ser::to_string_pretty(
            self,
            crate::engine::utils::project_ron::pretty(),
        )?)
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
    AssetType::from_path(Path::new(path)) == AssetType::Model
}

/// Whether this is the `.import` file of an asset, whatever its case.
pub fn is_import_file(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(IMPORT_SUFFIX)
}

/// The file that a name is of, and the clip in it: `Defeated.fbx#Walk` is `Walk`
/// of `Defeated.fbx`. Any other name is that of a file.
pub fn split_clip(name: &str) -> (&str, Option<&str>) {
    match name.rsplit_once('#') {
        Some((source, clip)) if is_source(source) => (source, Some(clip)),
        _ => (name, None),
    }
}

/// The name of a clip in a source, which [`split_clip`] takes apart again.
pub fn clip_asset(source: &str, clip: &str) -> String {
    format!("{source}#{clip}")
}

/// What an asset is called on the screen: a clip in a source by its own name, and a
/// file without its folders and its extension.
pub fn asset_label(name: &str) -> &str {
    if let (_, Some(clip)) = split_clip(name) {
        return clip;
    }
    stem(name)
}

/// Whether the name is that of an animation clip, or of a file of clips.
pub fn is_clip(name: &str) -> bool {
    split_clip(name).1.is_some() || name.ends_with(".anim")
}

/// The file that a pak has for this name of an import. `None` for a name that is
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
        return rule::read_import(&folder, name);
    }
    if !files.is_pak() {
        let missing = "has to be imported, and this program was built without the \
                       feature `asset-disk`, which does that";
        return Err(format!("'{name}' {missing}").into());
    }
    Ok(files.read_bytes(&product)?)
}
