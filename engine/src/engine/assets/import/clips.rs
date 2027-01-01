//! The clips of a source: reading them all, and what its `.import` file has of them.

use super::rule::{found_clips, run, CLIPS};
use super::{is_source, ImportFile, ImportedClip};
use crate::engine::assets::asset_source::{clean, AssetFiles};
use crate::engine::assets::mesh_import::{
    load_anim_binary_from_bytes, read_anim, write_anim_binary,
};
use crate::engine::assets::model_loader::RawAnimationClip;
use std::error::Error;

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
/// `.import` file of the source, which then holds the names of its clips too. Writes nothing
/// if the source has lost a clip with events by now: they would have no place, also where the
/// `.import` file still has that clip.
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
    let found = record(files, asset)?;
    ImportFile::try_edit(files, asset, |import| {
        for clip in clips {
            let is_there = found.iter().any(|it| it.name == clip.name);
            if !is_there && !clip.events.is_empty() {
                return Err(format!(
                    "'{asset}' has no clip '{}' any more, so its markers have no place. \
                     Import that clip again, or delete its markers",
                    clip.name
                ));
            }
            if let Some(named) = import.clips.iter_mut().find(|c| c.name == clip.name) {
                named.events = clip.events.clone();
            }
        }
        Ok(())
    })
}

/// Writes the clips of a source to its `.import` file that are not in it yet, or
/// look different now. Until then a new clip can become another one, when the source
/// has two of its name and their order changes.
pub fn record_clips(files: &AssetFiles, source: &str) -> Result<(), Box<dyn Error>> {
    record(files, source).map(drop)
}

/// As [`record_clips`]. Returns the clips that the source has now.
fn record(files: &AssetFiles, source: &str) -> Result<Vec<ImportedClip>, Box<dyn Error>> {
    let folder = files.folder().ok_or("a pak has no sources")?;
    let made = run(&folder, &clean(source), |name| name == CLIPS)?;
    let found = found_clips(&made)?.unwrap_or_default();
    let recorded = ImportFile::read(files, source)?.clips;
    let is_recorded = |clip: &ImportedClip| {
        let same = recorded.iter().find(|other| other.name == clip.name);
        same.is_some_and(|other| other.take.is_like(&clip.take))
    };
    let new: Vec<_> = found.iter().filter(|clip| !is_recorded(clip)).collect();
    if !new.is_empty() {
        ImportFile::edit(files, source, |import| {
            for clip in new {
                match import.clips.iter_mut().find(|c| c.name == clip.name) {
                    Some(recorded) => recorded.take = clip.take,
                    None => import.clips.push(clip.clone()),
                }
            }
        })?;
    }
    Ok(found)
}
