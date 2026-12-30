//! What a pak has in place of the pictures.

use super::rule::cooked_of;
use super::{in_the_pak, Holds};
use crate::engine::assets::asset_source::clean;
use crate::engine::assets::asset_type::AssetType;
use crate::engine::assets::mesh_import::MaterialDefinition;
use crate::engine::assets::pak::Source;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::Path;
use std::sync::Arc;

/// Puts the cooked textures in the place of every picture in `files`: one for each thing
/// that a material in there takes it for. A picture is what a material names, whatever its
/// extension, and what looks like one, which is a colour. Gives those that had to be
/// cooked for it.
pub fn replace_textures(
    content: &Path,
    files: &mut BTreeMap<String, Source>,
) -> Result<Vec<String>, Box<dyn Error>> {
    let mut held = held_by_materials(files)?;
    let is_picture = |path: &&String| {
        AssetType::from_path(Path::new(path)) == AssetType::Texture
            || held.contains_key(&as_found(path))
    };
    let pictures: Vec<_> = files.keys().filter(is_picture).cloned().collect();
    let mut ran = Vec::new();
    for path in pictures {
        // Read once, so that all that is made of it is of the same picture.
        let picture: Arc<[u8]> = match files.remove(&path) {
            Some(Source::File(file)) => std::fs::read(file)?.into(),
            Some(Source::Bytes(bytes)) => bytes.into(),
            None => continue,
        };
        let held = held.remove(&as_found(&path));
        for holds in held.unwrap_or_else(|| BTreeSet::from([Holds::Color])) {
            let cooked = cooked_of(content, &path, holds, picture.clone());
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

#[cfg(test)]
mod tests {
    use super::super::file::{Form, Texels};
    use super::*;

    #[test]
    fn a_picture_is_cooked_for_each_slot_that_names_it() {
        let project = std::env::temp_dir().join(format!("crusty_pack_{}", std::process::id()));
        let content = project.join("content");
        std::fs::create_dir_all(content.join("walls")).expect("created");
        let brick = |x, y| image::Rgba([(x * 40) as u8, (y * 40) as u8, 99, 255]);
        let mut files = BTreeMap::new();
        // The editor does not list the last one, and shows it if a material names it.
        for name in ["walls/Brick.png", "walls/alone.png", "walls/brick.webp"] {
            let file = content.join(name);
            let picture = image::RgbaImage::from_fn(6, 4, brick);
            picture.save(&file).expect("saved");
            files.insert(name.to_string(), Source::File(file));
        }
        let material = |albedo: &str, normal: &str, ao: &str| {
            let material = MaterialDefinition {
                name: "a".into(),
                base_color_factor: [1.0; 4],
                metallic_factor: 0.0,
                roughness_factor: 1.0,
                emissive_factor: [0.0; 3],
                albedo_texture: albedo.into(),
                normal_texture: normal.into(),
                metallic_roughness_texture: String::new(),
                ao_texture: ao.into(),
            };
            Source::Bytes(ron::to_string(&material).expect("written").into())
        };
        let all = "../walls/Brick.png";
        files.insert("mats/a.material".into(), material(all, all, all));
        files.insert(
            "walls/b.material".into(),
            material("brick.webp", "", "brick.png"),
        );

        let ran = replace_textures(&content, &mut files).expect("cooked");
        let cooked = [
            ("walls/Brick.png#color", Form::Color),
            ("walls/Brick.png#normal", Form::Normal),
            ("walls/Brick.png#data", Form::Data),
            ("walls/alone.png#color", Form::Color),
            ("walls/brick.webp#color", Form::Color),
        ];
        assert!(
            ran.iter().eq(cooked.iter().map(|(name, _)| name)),
            "{ran:?}"
        );
        for (name, form) in cooked {
            let Some(Source::Bytes(file)) = files.remove(name) else {
                panic!("{name} is not there");
            };
            assert_eq!(Texels::from_file(file).expect(name).form, form, "{name}");
        }
        assert!(files.keys().eq(["mats/a.material", "walls/b.material"]));
        std::fs::remove_dir_all(&project).expect("removed");
    }
}
