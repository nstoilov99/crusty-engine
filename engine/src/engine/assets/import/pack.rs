//! What a package has in place of the sources.

use super::rule::{contents, run, CLIPS};
use super::{clip_asset, is_source, product, ImportFile};
use crate::engine::assets::asset_source::AssetFiles;
use crate::engine::assets::pak::{self, Source};
use crate::engine::assets::texture::replace_textures;
use std::collections::BTreeMap;
use std::error::Error;
use std::io;
use std::path::Path;

/// Packs all files below a folder, as [`pak::files_for`] finds them, with the imports
/// of its sources. Returns the size of the pak.
pub fn pack_directory(content: &Path, output: &Path) -> io::Result<u64> {
    let mut files = pak::files_for(content, output)?;
    replace_sources(content, &mut files)?;
    let textures = replace_textures(content, &mut files);
    textures.map_err(|e| io::Error::other(e.to_string()))?;
    pak::write(output, &files, None)
}

/// Puts what the game reads for a model in the place of its source, for all of them.
/// It is imported if it has to be.
pub fn replace_sources(content: &Path, files: &mut BTreeMap<String, Source>) -> io::Result<()> {
    let folder = AssetFiles::in_folder(content);
    let sources = files.keys().filter(|path| is_source(path));
    for source in sources.cloned().collect::<Vec<_>>() {
        let packed = for_the_pak(&folder, &source);
        files.remove(&source);
        for (path, bytes) in packed.map_err(|e| io::Error::other(e.to_string()))? {
            let other = files.insert(path.clone(), Source::Bytes(bytes));
            if other.is_some() && path != ImportFile::path(&source) {
                let twice = format!("'{path}' is also what '{source}' becomes");
                return Err(io::Error::new(io::ErrorKind::InvalidData, twice));
            }
        }
    }
    Ok(())
}

/// What a package has in place of a source: its mesh and its clips, by the paths
/// that [`super::read`] looks them up by, and its materials.
pub(super) fn for_the_pak(
    files: &AssetFiles,
    source: &str,
) -> Result<Vec<(String, Vec<u8>)>, Box<dyn Error>> {
    let folder = files.folder().ok_or("a pak has no sources")?;
    if let Some(error) = contents(files, source)?.errors(source).next() {
        return Err(error.into());
    }
    let made = run(&folder, source, |name| name != CLIPS)?;
    let mut packed = Vec::new();
    for (output, bytes) in made.files {
        let name = match output.strip_prefix('#') {
            Some(clip) => clip_asset(source, clip),
            None => source.to_string(),
        };
        let path = product(&name).ok_or_else(|| format!("'{source}' is not a source"))?;
        packed.push((path, bytes));
    }
    let import = ImportFile::read(files, source)?.for_the_pak();
    packed.push((
        ImportFile::path(source),
        content_format::to_binary(&import)?,
    ));
    Ok(packed)
}
