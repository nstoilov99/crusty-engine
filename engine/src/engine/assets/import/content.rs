//! What the editor and `cargo xtask import-anim` do to assets in the content folder: a
//! source is added, moved or deleted, and its `.import` file changes with it.

use super::rule::{files_named_in, found_clips, name_clips, run, settings_for, CLIPS};
use super::{contents, is_source, Contents, ImportFile, ImportedClip};
use crate::engine::assets::asset_source::{beside, clean, free_file_name, stem, AssetFiles};
use crate::engine::assets::mesh_import::{
    export_materials, load_anim_binary_from_bytes, read_anim, write_anim_binary, MeshImportSettings,
};
use crate::engine::assets::model_loader::{load_model, RawAnimationClip};
use crate::engine::utils::atomic_file::atomic_write;
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::error::Error;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

impl ImportFile {
    /// Changes the file of this asset. It is read again for that, so that what
    /// somebody else wrote to another part of it stays.
    pub fn edit(
        files: &AssetFiles,
        asset: &str,
        change: impl FnOnce(&mut Self),
    ) -> Result<(), Box<dyn Error>> {
        // The editor saves here while it imports in the background.
        static EDITS: Mutex<()> = Mutex::new(());
        let _one_at_a_time = EDITS.lock();
        let folder = files.folder().ok_or("a pak cannot be written to")?;
        let mut import = Self::read(files, asset)?;
        change(&mut import);
        let path = folder.join(Self::path(&clean(asset)));
        atomic_write(&path, import.to_text()?)
            .map_err(|e| format!("{}: {e}", path.display()).into())
    }
}

/// The bones and all clips of an `.anim` or of a source, each by its own name.
pub fn read_clips(
    files: &AssetFiles,
    asset: &str,
) -> Result<(Vec<String>, Vec<RawAnimationClip>), Box<dyn Error>> {
    if !is_source(asset) {
        return read_anim(files, asset);
    }
    let folder = files.folder().ok_or("a pak has no sources")?;
    let made = run(&folder, &clean(asset), |name| name.starts_with('#'))?;
    let (mut bones, mut clips) = (Vec::new(), Vec::new());
    for bytes in made.files.values() {
        let (same_bones, clip) = load_anim_binary_from_bytes(bytes)?;
        bones = same_bones;
        clips.extend(clip);
    }
    Ok((bones, clips))
}

/// Saves the events of what [`read_clips`] gave: in the `.anim`, or in the
/// `.import` file of the source, which then holds the names of its clips too.
pub fn save_events(
    files: &AssetFiles,
    asset: &str,
    bones: &[String],
    clips: &[RawAnimationClip],
) -> Result<(), Box<dyn Error>> {
    let folder = files.folder().ok_or("a pak cannot be written to")?;
    let file = folder.join(clean(asset));
    if !is_source(asset) {
        return write_anim_binary(&file, clips, bones)
            .map_err(|e| format!("'{asset}': {e}").into());
    }
    record_clips(files, asset)?;
    ImportFile::edit(files, asset, |import| {
        for clip in clips {
            if let Some(named) = import.clips.iter_mut().find(|c| c.name == clip.name) {
                named.events = clip.events.clone();
            }
        }
    })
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
        if let Some(other) = named.iter().find(is_there) {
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
    let folder = files.folder().ok_or("a pak cannot be written to")?;
    let name = from.file_name().unwrap_or_default().to_string_lossy();
    if !is_source(&name) {
        return Err("is not an FBX, glTF or OBJ file".into());
    }
    let bytes = std::fs::read(from)?;
    // Read whole first, so that one that is broken leaves nothing behind.
    let model = load_model(from)?;
    let mut settings = settings_for(&name, settings);
    settings.animation_only &= !model.animations.is_empty();

    let mut copies: BTreeMap<PathBuf, Vec<u8>> = BTreeMap::new();
    for other in files_named_in(&name, &bytes)? {
        let other = clean(&other);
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

    let source = free_source(&folder, to, &name, &bytes);
    std::fs::create_dir_all(folder.join(to))?;
    for (copy, bytes) in &copies {
        put(copy, bytes)?;
    }

    let with_materials = settings.import_materials && !settings.animation_only;
    let (materials, written) = match with_materials {
        true => export_materials(&folder, &source, &model)?,
        false => Default::default(),
    };
    let clips = name_clips(&[], &model.animations, stem(&source))?;
    ImportFile::edit(files, &source, |import| {
        import.settings = settings;
        import.materials = materials;
        import.clips = clips;
    })?;
    // Last: without its settings, whoever finds it would import it in another way.
    put(&folder.join(&source), &bytes)
        .inspect_err(|_| drop(std::fs::remove_file(folder.join(ImportFile::path(&source)))))?;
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

/// Writes the clips of a source to its `.import` file that are not in it yet, or
/// look different now. Until then a new clip can become another one, when the source
/// has two of its name and their order changes.
pub fn record_clips(files: &AssetFiles, source: &str) -> Result<(), Box<dyn Error>> {
    let folder = files.folder().ok_or("a pak has no sources")?;
    let made = run(&folder, &clean(source), |name| name == CLIPS)?;
    let mut found = found_clips(&made)?.unwrap_or_default();
    let recorded = ImportFile::read(files, source)?.clips;
    let is_recorded = |clip: &ImportedClip| {
        let same = recorded.iter().find(|other| other.name == clip.name);
        same.is_some_and(|other| other.take.is_like(&clip.take))
    };
    found.retain(|clip| !is_recorded(clip));
    if found.is_empty() {
        return Ok(());
    }
    ImportFile::edit(files, source, |import| {
        for clip in found {
            match import.clips.iter_mut().find(|c| c.name == clip.name) {
                Some(recorded) => recorded.take = clip.take,
                None => import.clips.push(clip),
            }
        }
    })
}
