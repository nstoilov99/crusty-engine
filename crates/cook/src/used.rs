//! Which files of the project a package needs: those that its scenes name, and what these
//! name in turn.

use crate::binary;
use game_shared::terrain::Sector;
use rust_engine::engine::assets::asset_source::clean;
use rust_engine::engine::assets::import::{split_clip, ImportFile};
use rust_engine::engine::assets::pak::Source;
use rust_engine::engine::collision::{paint_list_rel, world_manifest_rel};
use std::collections::{BTreeMap, VecDeque};

/// For each file that is needed, why it is. `roots` are needed whatever names them, each
/// with its reason.
///
/// Any text in a file that is the path of another counts as a name of it. So a file can be
/// here that is not needed after all, but none is missing whose path is written out.
pub fn used(
    files: &BTreeMap<String, Source>,
    roots: Vec<(String, String)>,
) -> Result<BTreeMap<String, String>, String> {
    // However a path is spelled, as the pak finds it.
    let key = |path: &str| clean(path).to_lowercase();
    let mut keys = BTreeMap::new();
    for path in files.keys() {
        if let Some(other) = keys.insert(key(path), path) {
            return Err(format!(
                "content/{other} and content/{path} have the same name but for its case"
            ));
        }
    }
    let find = |name: &str| keys.get(&key(split_clip(name).0)).copied();
    let mut used = BTreeMap::new();
    let mut new = VecDeque::from(roots);
    while let Some((path, why)) = new.pop_front() {
        if used.contains_key(&path) {
            continue;
        }
        let source = files.get(&path).ok_or(format!("content/{path}: {why}"))?;
        used.insert(path.clone(), why);
        let mut names = names_in(&path, source).map_err(|e| format!("content/{path}: {e}"))?;
        names.push(ImportFile::path(&path));
        for made_for in [world_manifest_rel(&path), paint_list_rel(&path)] {
            let Some(name) = made_for else {
                continue;
            };
            // The game would find it in the pak, but the cook has not: ground without collision.
            if let Some(other) = find(&name).filter(|found| **found != name) {
                return Err(format!("content/{other} has to be named {name}"));
            }
            names.push(name);
        }
        for name in names {
            // A material names its textures from its own folder.
            let beside = path
                .rsplit_once('/')
                .map(|(dir, _)| format!("{dir}/{name}"));
            let found = [find(&name), beside.and_then(|name| find(&name))];
            for found in found.into_iter().flatten() {
                new.push_back((found.clone(), format!("in {path}")));
            }
        }
    }
    Ok(used)
}

/// What a file of a kind that can name others has between two quotes, and what it has
/// between two such texts. A path has no quote in it, so none is missing.
fn names_in(path: &str, source: &Source) -> Result<Vec<String>, String> {
    let path = path.to_lowercase();
    let is_sector = path.ends_with(".heights");
    if !is_sector && !path.ends_with(".claw") && !binary::is_text(&path) {
        return Ok(Vec::new());
    }
    let read;
    let bytes = match source {
        Source::File(file) => {
            read = std::fs::read(file).map_err(|e| e.to_string())?;
            &read
        }
        Source::Bytes(bytes) => bytes,
    };
    if is_sector {
        return Ok(vec![Sector::read(bytes)?.material().to_string()]);
    }
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let names = text.lines().flat_map(|line| line.split('"').skip(1));
    Ok(names.map(str::to_string).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(files: &[(&str, &str)]) -> BTreeMap<String, Source> {
        let files = files.iter();
        // A sector is given by its material.
        let bytes = |path: &str, text: &str| match path.ends_with(".HEIGHTS") {
            true => Source::Bytes(Sector::new(text, |_, _| 0.0).to_bytes()),
            false => Source::Bytes(text.into()),
        };
        files
            .map(|(path, text)| (path.to_string(), bytes(path, text)))
            .collect()
    }

    fn root(path: &str) -> Vec<(String, String)> {
        vec![(path.to_string(), "asked for".to_string())]
    }

    #[test]
    fn what_a_file_names_is_used_and_what_that_names_too() {
        let files = files(&[
            (
                "scenes/a.scene",
                r#"(mesh: "./Models//Hero.fbx", clip: "Clips.fbx#Walk", graph: "g/a.graph", none: "gone.png")"#,
            ),
            (
                "world/a.world.ron",
                r#"(sectors: [(heights: "terrain/a/0_0.heights")])"#,
            ),
            (
                "world/a.paint.ron",
                r#"(materials: [(material: "walls/moss.material")], sectors: [(far: "paint/a/0_0.far")])"#,
            ),
            ("walls/moss.material", "()"),
            ("paint/a/0_0.far", "no text"),
            ("terrain/a/0_0.HEIGHTS", "walls/ground.material"),
            ("walls/ground.material", "()"),
            ("models/hero.fbx", "a model"),
            (
                "models/hero.fbx.import",
                r#"(materials: {"skin": "walls/a.material"})"#,
            ),
            // It names itself, and one of two textures: which one, only the game knows.
            (
                "walls/a.material",
                r#"(albedo: "a.png", parent: "walls/a.material")"#,
            ),
            ("walls/a.png", "a picture"),
            ("a.png", "another picture"),
            ("Clips.fbx", "clips"),
            (
                "g/a.graph",
                r#"(regions: {2: (clip: "g/key.curve")}, script: "door.claw")"#,
            ),
            ("g/key.curve", "()"),
            ("g/door.claw", "play(\"s/open.wav\") # \"s/shut.wav\""),
            ("s/open.wav", "a sound"),
            ("s/shut.wav", "a sound"),
            ("models/unused.mesh", ""),
            ("scenes/b.scene", "not even RON"),
        ]);
        let used = used(&files, root("scenes/a.scene")).expect("all is there");
        let left: Vec<_> = files
            .keys()
            .filter(|path| !used.contains_key(*path))
            .collect();
        assert_eq!(left, ["models/unused.mesh", "scenes/b.scene"]);
        assert_eq!(used["scenes/a.scene"], "asked for");
        assert_eq!(used["terrain/a/0_0.HEIGHTS"], "in world/a.world.ron");
        assert_eq!(used["walls/ground.material"], "in terrain/a/0_0.HEIGHTS");
        assert_eq!(used["walls/moss.material"], "in world/a.paint.ron");
        assert_eq!(used["g/door.claw"], "in g/a.graph");
    }

    #[test]
    fn a_root_that_is_missing_and_two_files_with_one_name_are_errors() {
        let error = used(&files(&[]), root("b.scene")).expect_err("missing");
        assert_eq!(error, "content/b.scene: asked for");
        let named = files(&[("scenes/a.scene", "()"), ("world/A.world.ron", "()")]);
        let error = used(&named, root("scenes/a.scene")).expect_err("the cook does not find it");
        assert_eq!(
            error,
            "content/world/A.world.ron has to be named world/a.world.ron"
        );
        let files = files(&[("a.png", ""), ("A.png", "")]);
        let error = used(&files, Vec::new()).expect_err("which one?");
        assert!(
            error.starts_with("content/A.png and content/a.png"),
            "{error}"
        );
    }
}
