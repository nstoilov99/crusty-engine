//! The file picker and a drop on the browser must accept the same files
//! and resolve name collisions the same way.
use std::path::{Path, PathBuf};

use crate::engine::assets::asset_source::free_file_name;

pub const COPY_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "tga", "bmp", "dds", "mesh", "wav", "ogg", "mp3", "flac", "glsl", "vert",
    "frag", "comp", "spv", "scene", "material", "matinst", "prefab", "ron",
];

/// Mesh sources go through the mesh importer instead.
pub fn copy_destination(source: &Path, folder: &Path) -> Option<PathBuf> {
    let stem = source.file_stem()?.to_string_lossy();
    let ext = source.extension()?.to_string_lossy();
    let name = free_file_name(&stem, &ext, |name| folder.join(name).exists());
    Some(folder.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolves_existing_names_without_changing_the_extension() -> std::io::Result<()> {
        let folder = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&folder)?;
        let source = Path::new("other/sky.PNG");
        for name in ["sky.PNG", "sky_1.PNG", "sky_2.PNG"] {
            let path = folder.join(name);
            assert_eq!(copy_destination(source, &folder).as_ref(), Some(&path));
            std::fs::write(path, "")?;
        }
        std::fs::remove_dir_all(folder)
    }
}
