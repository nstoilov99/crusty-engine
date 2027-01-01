//! What the editor and `cargo xtask import-anim` do to assets in the content folder: a
//! source is added, moved or deleted, and its `.import` file changes with it.

use super::rule::{check_model, files_named_in, name_clips, settings_for};
use super::{contents, is_source, Contents, ImportFile, Replacement};

use crate::engine::assets::asset_source::{beside, clean, free_file_name, stem, AssetFiles};
use crate::engine::assets::mesh_import::{export_materials, MeshImportSettings};
use crate::engine::assets::model_loader::load_model_with_pictures;
use crate::engine::utils::atomic_file::atomic_write;
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::error::Error;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

// The editor saves here while it imports in the background.
static EDITS: Mutex<()> = Mutex::new(());

impl ImportFile {
    /// Changes the file of this asset. It is read again for that, so that what
    /// somebody else wrote to another part of it stays.
    pub fn edit(
        files: &AssetFiles,
        asset: &str,
        change: impl FnOnce(&mut Self),
    ) -> Result<(), Box<dyn Error>> {
        Self::try_edit(files, asset, |import| {
            change(import);
            Ok(())
        })
    }

    /// As [`edit`](Self::edit). After an error the file is as before.
    pub(super) fn try_edit(
        files: &AssetFiles,
        asset: &str,
        change: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), Box<dyn Error>> {
        let _one_at_a_time = EDITS.lock();
        let folder = files.folder().ok_or("a pak cannot be written to")?;
        let mut import = Self::read(files, asset)?;
        change(&mut import)?;
        let path = folder.join(Self::path(&clean(asset)));
        atomic_write(&path, import.to_text()?)
            .map_err(|e| format!("{}: {e}", path.display()).into())
    }
}

/// Moves an asset within the content folder, and its `.import` file with it.
/// Refuses if there is one of either at the new place, and if a source would lose the
/// files that it names.
pub fn move_asset(files: &AssetFiles, from: &str, to: &str) -> Result<(), Box<dyn Error>> {
    let folder = files.folder().ok_or("a pak cannot be written to")?;
    let (from, to) = (&*clean(from), &*clean(to));
    let file = |path: &str| folder.join(path);
    let imports = (ImportFile::path(from), ImportFile::path(to));
    for (old, new) in [(from, to), (&imports.0, &imports.1)] {
        // On Windows a name in another case is the same file.
        let is_same = || file(old).canonicalize().ok() == file(new).canonicalize().ok();
        if file(new).exists() && !is_same() {
            return Err(format!("'{new}' already exists").into());
        }
    }
    if is_source(from) && Path::new(from).parent() != Path::new(to).parent() {
        // A broken one can be moved too.
        let named = files_named_in(from, &std::fs::read(file(from))?).unwrap_or_default();
        let is_there = |other: &&String| file(&clean(&beside(from, other))).exists();
        if let Some(other) = named.model.iter().chain(&named.pictures).find(is_there) {
            return Err(format!(
                "it needs '{other}', which would stay behind: move them together in a file manager"
            )
            .into());
        }
    }
    std::fs::rename(file(from), file(to))?;
    let import = file(&ImportFile::path(from));
    if import.exists() {
        // Together or not at all: the model without it is another one.
        std::fs::rename(&import, file(&ImportFile::path(to)))
            .inspect_err(|_| drop(std::fs::rename(file(to), file(from))))?;
    }
    Ok(())
}

/// Deletes an asset and its `.import` file.
pub fn delete_asset(files: &AssetFiles, asset: &str) -> io::Result<()> {
    let folder = files.folder().ok_or(io::ErrorKind::ReadOnlyFilesystem)?;
    std::fs::remove_file(folder.join(asset))?;
    match std::fs::remove_file(folder.join(ImportFile::path(asset))) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// A source that was put into the content folder.
#[derive(Debug)]
pub struct Added {
    /// Its path there.
    pub source: String,
    pub contents: Contents,
    pub bones: usize,
    /// How many `.material` files were written.
    pub materials: usize,
}

/// Copies a source into a folder of the content, with the files that it names, and
/// writes its materials and its `.import` file. A file that is there already stays
/// as it is: a source whose name is taken gets another, `Duck_1.glb`.
pub fn add(
    files: &AssetFiles,
    from: &Path,
    to: &str,
    settings: &MeshImportSettings,
) -> Result<Added, Box<dyn Error>> {
    add_as(files, from, None, to, settings)
}

/// [`add`] for a source that is called something else there: `as_name`, with its ending.
/// Somebody chose that one, so it is an error if another file has it.
pub fn add_as(
    files: &AssetFiles,
    from: &Path,
    as_name: Option<&str>,
    to: &str,
    settings: &MeshImportSettings,
) -> Result<Added, Box<dyn Error>> {
    add_model(files, from, as_name, to, settings, None)
}

pub(super) fn add_model(
    files: &AssetFiles,
    from: &Path,
    as_name: Option<&str>,
    to: &str,
    settings: &MeshImportSettings,
    replace: Option<&Replacement>,
) -> Result<Added, Box<dyn Error>> {
    let folder = files.folder().ok_or("a pak cannot be written to")?;
    let name = from.file_name().unwrap_or_default().to_string_lossy();
    if !is_source(&name) {
        return Err("is not an FBX, glTF or OBJ file".into());
    }
    let bytes = std::fs::read(from)?;
    // Read whole first, so that one that is broken leaves nothing behind.
    // The pictures also when nobody wants its materials: they are copied, and a package
    // has them.
    let (model, pictures) = load_model_with_pictures(from)?;
    let mut settings = settings_for(&name, settings);
    settings.animation_only &= !model.animations.is_empty();
    check_model(&model, &settings)?;

    let mut copies: BTreeMap<PathBuf, Vec<u8>> = BTreeMap::new();
    let named = files_named_in(&name, &bytes)?;
    for other in named.model.iter().chain(&named.pictures) {
        let other = clean(other);
        if other.starts_with("..") {
            return Err(format!("names '{other}', which is not in its folder or below").into());
        }
        let file = from.with_file_name(&other);
        // The reader did without it, so it is one that may be missing.
        let Ok(bytes) = std::fs::read(&file) else {
            continue;
        };
        let copy = folder.join(clean(&format!("{to}/{other}")));
        if std::fs::read(&copy).is_ok_and(|there| there != bytes) {
            return Err(format!("needs '{other}', and another file of that name is there").into());
        }
        copies.insert(copy, bytes);
    }

    let (source, previous) = match replace {
        Some(review) => (
            review.asset().to_owned(),
            ImportFile::read(files, review.asset())?,
        ),
        None => {
            let source = free_source(&folder, to, as_name.unwrap_or(&name), &bytes);
            if let Some(chosen) = as_name.map(|name| clean(&format!("{to}/{name}"))) {
                if source != chosen {
                    return Err(format!("'{chosen}' is there already").into());
                }
            }
            (source, ImportFile::default())
        }
    };
    let clips = name_clips(&previous.clips, &model.animations, stem(&source))?;
    std::fs::create_dir_all(folder.join(to))?;
    for (copy, bytes) in &copies {
        put(copy, bytes)?;
    }

    let with_materials = settings.import_materials && !settings.animation_only;
    let (materials, written) = match with_materials {
        true => export_materials(&folder, &source, &model, &pictures)?,
        false => Default::default(),
    };
    if let Some(review) = replace {
        let _one_at_a_time = EDITS.lock();
        review.write_model(
            &bytes,
            &ImportFile {
                settings,
                materials,
                clips,
                ..previous
            },
        )?;
    } else {
        ImportFile::edit(files, &source, |import| {
            import.settings = settings;
            import.materials = materials;
            import.clips = clips;
        })?;
        // Last: without its settings, whoever finds it would import it in another way.
        put(&folder.join(&source), &bytes)
            .inspect_err(|_| drop(std::fs::remove_file(folder.join(ImportFile::path(&source)))))?;
    }
    Ok(Added {
        contents: contents(files, &source)?,
        source,
        bones: model.bones.len(),
        materials: written,
    })
}

/// Writes a file, unless there is one.
fn put(file: &Path, bytes: &[u8]) -> Result<(), String> {
    if file.exists() {
        return Ok(());
    }
    let folder = file.parent().map_or(Ok(()), std::fs::create_dir_all);
    // Not over one that another editor puts there now.
    let new = folder.and_then(|()| File::create_new(file));
    let written = new.and_then(|mut new| {
        new.write_all(bytes)
            .inspect_err(|_| drop(std::fs::remove_file(file)))
    });
    written.map_err(|e| format!("{}: {e}", file.display()))
}

/// The path for a new source. The same file without an `.import` beside it is
/// one that somebody copied there, and is taken as it is.
fn free_source(folder: &Path, to: &str, name: &str, bytes: &[u8]) -> String {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let path = |name: &str| clean(&format!("{to}/{name}"));
    let is_taken = |name: &str| {
        let source = path(name);
        let other = std::fs::read(folder.join(&source)).is_ok_and(|there| there != bytes);
        other || folder.join(ImportFile::path(&source)).exists()
    };
    path(&free_file_name(stem, extension, is_taken))
}
