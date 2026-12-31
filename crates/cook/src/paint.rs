//! The paint of the ground. A package has the files as they were saved, if they go together.

use crate::binary::bytes_of;
use game_shared::paint::{Far, Paint, PaintList};
use game_shared::world_manifest::WorldManifest;
use rust_engine::engine::assets::pak::Source;
use rust_engine::engine::collision::{paint_list_rel, world_manifest_rel};
use std::collections::BTreeMap;

/// Takes the files of the paint as they are now: those of a later save do not go with them.
/// To be called while nobody can save.
pub fn read(files: &mut BTreeMap<String, Source>) -> Result<(), String> {
    for (path, source) in files {
        let known = path.to_lowercase();
        let mut kinds = [".paint.ron", ".weights", ".far"].iter();
        if kinds.any(|kind| known.ends_with(kind)) {
            *source = Source::Bytes(bytes_of(path, source)?);
        }
    }
    Ok(())
}

/// An error if a scene of these has paint that the game would not draw, or with a line in it.
pub fn check(files: &BTreeMap<String, Source>) -> Result<(), String> {
    for scene in files.keys() {
        let (Some(world), Some(list)) = (world_manifest_rel(scene), paint_list_rel(scene)) else {
            continue;
        };
        if files.contains_key(&list) {
            check_list(files, &world, &list).map_err(|e| format!("content/{list}: {e}"))?;
        }
    }
    Ok(())
}

fn check_list(files: &BTreeMap<String, Source>, world: &str, list: &str) -> Result<(), String> {
    // Whatever its case, as the pak finds it.
    let bytes = |path: &str| {
        let source = files.get(path).or_else(|| {
            let mut others = files.iter();
            let same = |other: &str| other.eq_ignore_ascii_case(path);
            others.find_map(|(other, source)| same(other).then_some(source))
        });
        bytes_of(path, source.ok_or(format!("content/{path} is not there"))?)
    };
    let world: WorldManifest = content_format::read(&bytes(world)?)?;
    let list: PaintList = content_format::read(&bytes(list)?)?;
    list.check()?;
    let mut paint = Paint::new(world.sectors.iter().map(|sector| sector.coord.into()));
    for sector in &list.sectors {
        let named = |e| format!("content/{}: {e}", sector.weights);
        let weights = list.weights(sector, &bytes(&sector.weights)?);
        let weights = weights.map_err(named)?;
        if Far::of(&weights).to_bytes() != bytes(&sector.far)? {
            return Err(format!(
                "content/{} is not made from {}",
                sector.far, sector.weights
            ));
        }
        if !paint.insert(sector.coord.into(), weights) {
            return Err(format!("the world has no sector {:?}", sector.coord));
        }
    }
    paint.check_edges()
}
