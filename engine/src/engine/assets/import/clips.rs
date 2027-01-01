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
/// if the source has lost a clip with events by now: they would have no place.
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
    ImportFile::try_edit(files, asset, |import| {
        for clip in clips {
            match import.clips.iter_mut().find(|c| c.name == clip.name) {
                Some(named) => named.events = clip.events.clone(),
                None if clip.events.is_empty() => {}
                None => {
                    return Err(format!(
                        "'{asset}' has no clip '{}' any more, so its markers have no place. \
                         Import that clip again, or delete its markers",
                        clip.name
                    ));
                }
            }
        }
        Ok(())
    })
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
