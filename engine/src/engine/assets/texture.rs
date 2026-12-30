//! Pictures on their way to the GPU. In the project's folder they are PNGs and the like;
//! [`cook`] makes of them what the GPU reads, which is all that a pak has.

#[cfg(feature = "asset-disk")]
mod cook;
mod file;
#[cfg(feature = "asset-disk")]
mod pack;
#[cfg(feature = "asset-disk")]
mod rule;
mod upload;

#[cfg(all(test, feature = "asset-disk"))]
pub(crate) use cook::cook;
pub use file::{Holds, Texels};
#[cfg(feature = "asset-disk")]
pub use pack::replace_textures;
#[cfg(feature = "asset-disk")]
pub(super) use rule::{cooked, kept};
pub use upload::{upload_picture, TextureUploads};

#[cfg(feature = "asset-disk")]
use std::error::Error;

/// Decodes a picture. Its extension says what it is, like `image::open`: not every format
/// can be told by its bytes. If that is wrong, the bytes do.
#[cfg(feature = "asset-disk")]
pub(super) fn picture_of(path: &str, bytes: &[u8]) -> Result<image::RgbaImage, Box<dyn Error>> {
    let picture = match image::ImageFormat::from_path(path) {
        Ok(format) => image::load_from_memory_with_format(bytes, format)
            .or_else(|e| image::load_from_memory(bytes).map_err(|_| e))?,
        Err(_) => image::load_from_memory(bytes)?,
    };
    Ok(picture.to_rgba8())
}

/// The path of a cooked texture in the pak.
pub(super) fn in_the_pak(path: &str, holds: Holds) -> String {
    format!("{path}#{}", holds.name())
}
