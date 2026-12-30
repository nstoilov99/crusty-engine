//! What a pak has in place of the pictures.

use super::rule::cooked;
use super::{in_the_pak, Holds};
use crate::engine::assets::asset_source::clean;
use crate::engine::assets::asset_type::AssetType;
use crate::engine::assets::mesh_import::MaterialDefinition;
use crate::engine::assets::pak::Source;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::Path;

/// Puts the cooked textures in the place of every picture in `files`: one for each thing
/// that a material in there takes it for. One that no material names is a colour. Gives
/// those that had to be cooked for it.
pub fn replace_textures(
    content: &Path,
    files: &mut BTreeMap<String, Source>,
) -> Result<Vec<String>, Box<dyn Error>> {
    let mut held = held_by_materials(files)?;
    let is_picture = |path: &&String| AssetType::from_path(Path::new(path)) == AssetType::Texture;
    let pictures: Vec<_> = files.keys().filter(is_picture).cloned().collect();
    let mut ran = Vec::new();
    for path in pictures {
        files.remove(&path);
        let held = held.remove(&as_found(&path));
        for holds in held.unwrap_or_else(|| BTreeSet::from([Holds::Color])) {
            let cooked = cooked(content, &path, holds);
            let cooked = cooked.map_err(|e| format!("content/{path}: {e}"))?;
            let name = in_the_pak(&path, holds);
            if cooked.ran {
                ran.push(name.clone());
            }
            if files
                .insert(name.clone(), Source::Bytes(cooked.file))
                .is_some()
            {
                return Err(format!("content/{name} has the name of a cooked texture").into());
            }
        }
    }
    Ok(ran)
}

/// What the materials take each picture for. Of the bytes that are packed, so that both
/// say the same.
fn held_by_materials(
    files: &mut BTreeMap<String, Source>,
) -> Result<BTreeMap<String, BTreeSet<Holds>>, Box<dyn Error>> {
    let mut held: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
    for (path, source) in files {
        let lower = path.to_lowercase();
        if !lower.ends_with(".material") && !lower.ends_with(".material.ron") {
            continue;
        }
        if let Source::File(file) = source {
            *source = Source::Bytes(std::fs::read(file)?);
        }
        let Source::Bytes(bytes) = source else {
            continue;
        };
        let material: MaterialDefinition =
            content_format::read(bytes).map_err(|e| format!("content/{path}: {e}"))?;
        for (texture, holds) in material.textures(path).into_iter().flatten() {
            held.entry(as_found(&texture)).or_default().insert(holds);
        }
    }
    Ok(held)
}

/// However a path is spelled, as the pak finds it.
fn as_found(path: &str) -> String {
    clean(path).to_lowercase()
}
