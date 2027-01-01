//! Pictures on their way to the GPU. In the project's folder they are PNGs and the like;
//! [`cook`] makes of them what the GPU reads, which is all that a pak has.

#[cfg(feature = "asset-disk")]
mod cook;
mod file;
#[cfg(feature = "asset-disk")]
mod pack;
#[cfg(feature = "asset-disk")]
mod rule;

#[cfg(all(test, feature = "asset-disk"))]
pub(crate) use cook::cook;
pub use file::{Form, Holds, Texels};
#[cfg(feature = "asset-disk")]
pub use pack::replace_textures;
#[cfg(feature = "asset-disk")]
pub(super) use rule::{cooked, kept};

use super::asset_source::AssetFiles;
use std::error::Error;

/// The cooked texture of the picture at this path below the content folder. In the project's
/// folder it is cooked for this, if the cache does not have it.
pub fn read(files: &AssetFiles, path: &str, holds: Holds) -> Result<Texels, Box<dyn Error>> {
    #[cfg(feature = "asset-disk")]
    if let Some(folder) = files.folder() {
        return Texels::from_file(cooked(&folder, path, holds)?.file);
    }
    Texels::from_file(files.read_bytes(&cooked_name(path, holds))?)
}

/// Decodes a picture. Its extension says what it is, like `image::open`: not every format
/// can be told by its bytes. If that is wrong, the bytes do.
#[cfg(feature = "asset-disk")]
pub(crate) fn decoded(path: &str, bytes: &[u8]) -> image::ImageResult<image::DynamicImage> {
    match image::ImageFormat::from_path(path) {
        Ok(format) => image::load_from_memory_with_format(bytes, format)
            .or_else(|e| image::load_from_memory(bytes).map_err(|_| e)),
        Err(_) => image::load_from_memory(bytes),
    }
}

/// The texels of [`decoded`], as every picture has them here.
#[cfg(feature = "asset-disk")]
pub(super) fn picture_of(path: &str, bytes: &[u8]) -> Result<image::RgbaImage, Box<dyn Error>> {
    Ok(decoded(path, bytes)?.to_rgba8())
}

/// What a cooked texture is called: its path in the pak, and its job in the cache.
pub(super) fn cooked_name(path: &str, holds: Holds) -> String {
    format!("{path}#{}", holds.name())
}
