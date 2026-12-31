//! What the editor saves as RON goes into the pak in its binary form.

use crate::Log;
use content_format::Content;
use curve_asset::parse_curve;
use game_shared::collision::format::CollisionManifest;
use game_shared::paint::PaintList;
use game_shared::table;
use game_shared::world_manifest::WorldManifest;
use node_graph_types::parse_graph;
use rust_engine::engine::animation::blend_space::parse_blend_space;
use rust_engine::engine::assets::asset_source::clean;
use rust_engine::engine::assets::import::ImportFile;
use rust_engine::engine::assets::mesh_import::MaterialDefinition;
use rust_engine::engine::assets::pak::Source;
use rust_engine::engine::assets::tables;
use rust_engine::engine::ecs::ComponentRegistry;
use rust_engine::engine::input::InputActionSet;
use rust_engine::engine::rendering::rendering_3d::MaterialInstanceDef;
use rust_engine::engine::scene::{
    prefab_to_binary, read_scene_with, resolve_prefab, scene_to_binary,
};
use std::collections::BTreeMap;
use std::io;

type Convert = fn(&[u8]) -> Result<Vec<u8>, String>;

/// How the file at this path becomes binary. `None` for one that is not RON.
fn converter(path: &str) -> Option<Convert> {
    fn as_binary<T: Content>(file: &[u8]) -> Result<Vec<u8>, String> {
        content_format::to_binary(&content_format::read::<T>(file)?)
    }
    // As the game reads it, which refuses a newer version.
    fn parsed<T: Content, E: ToString>(content: Result<T, E>) -> Result<Vec<u8>, String> {
        content_format::to_binary(&content.map_err(|e| e.to_string())?)
    }
    let path = path.to_lowercase();
    if path.starts_with("collision/") && path.ends_with("/manifest.ron") {
        return Some(as_binary::<CollisionManifest>);
    }
    Some(match &*kind_of(&path)? {
        "scene" => scene_to_binary,
        "prefab" => prefab_to_binary,
        "material" => as_binary::<MaterialDefinition>,
        "matinst" => as_binary::<MaterialInstanceDef>,
        "graph" | "subgraph" | "animgraph" => |file| parsed(parse_graph(file)),
        "curve" => |file| parsed(parse_curve(file)),
        "blendspace" => |file| parsed(parse_blend_space(file)),
        "table" => |file| tables::to_binary(file, table::types()),
        "world" => as_binary::<WorldManifest>,
        "paint" => as_binary::<PaintList>,
        "input" => as_binary::<InputActionSet>,
        // Of a mesh without a source. That of a source is binary already.
        "import" => as_binary::<ImportFile>,
        _ => return None,
    })
}

/// The extension that says what is in the file.
pub fn kind_of(path: &str) -> Option<String> {
    let path = path.to_lowercase();
    // The files of before each kind had an extension of its own.
    let name = path.strip_suffix(".ron").unwrap_or(&path);
    Some(name.rsplit_once('.')?.1.to_string())
}

/// Whether this is a file that is RON until it is packed.
pub fn is_text(path: &str) -> bool {
    converter(path).is_some()
}

/// Reads all scenes and prefabs as the game will. An error if one has a mistake, or a prefab
/// in one is not in the package: the game would go on without it.
pub fn check_links(files: &BTreeMap<String, Source>) -> Result<(), String> {
    let registry = ComponentRegistry::engine();
    let kind =
        |path: &str| kind_of(path).filter(|kind| ["scene", "prefab"].contains(&kind.as_str()));
    let key = |path: &str| clean(path).to_lowercase();
    let mut texts = BTreeMap::new();
    for (path, source) in files.iter().filter(|(path, _)| kind(path).is_some()) {
        texts.insert(key(path), bytes_of(path, source)?);
    }
    let mut read = |path: &str| {
        let text = texts.get(&key(path)).cloned();
        text.ok_or_else(|| {
            let error = format!("content/{path} is not in the package");
            io::Error::new(io::ErrorKind::NotFound, error)
        })
    };
    for path in files.keys() {
        let error = match kind(path).as_deref() {
            Some("prefab") => resolve_prefab(&registry, path, &mut read).err(),
            Some(_) => match read_scene_with(&registry, &texts[&key(path)], path, &mut read) {
                Ok(scene) => scene.missing.into_iter().next(),
                Err(error) => Some(error),
            },
            None => None,
        };
        if let Some(error) = error {
            return Err(format!("content/{path}: {error}"));
        }
    }
    Ok(())
}

pub fn bytes_of(path: &str, source: &Source) -> Result<Vec<u8>, String> {
    match source {
        Source::File(file) => std::fs::read(file).map_err(|e| format!("content/{path}: {e}")),
        Source::Bytes(bytes) => Ok(bytes.clone()),
    }
}

/// Puts the binary form in the place of all RON that the game reads. The paths stay.
pub fn replace_text(files: &mut BTreeMap<String, Source>, log: Log) -> Result<(), String> {
    for (path, source) in files {
        let Some(convert) = converter(path) else {
            continue;
        };
        let error = |e| format!("content/{path}: {e}");
        let file = bytes_of(path, source)?;
        *source = Source::Bytes(convert(&file).map_err(error)?);
        if kind_of(path).as_deref() == Some("table") {
            let table = tables::parse(&file, table::types()).map_err(error)?;
            for (row, field) in table.table().unknown_fields() {
                log(format!(
                    "content/{path}: {row}, {field}: not in the pak, for nothing reads it"
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_engine::engine::assets::pak;
    use rust_engine::engine::scene::Prefab;
    use std::path::Path;

    /// Reads the text, and what [`converter`] makes of it. Both have to be the same, and
    /// the binary form the same each time.
    fn is_same<T: Content>(path: &str, text: &[u8]) {
        same_when_read(path, text, |file| {
            as_text(content_format::read::<T>(file).expect(path))
        });
    }

    fn as_text(content: impl Content) -> String {
        ron::to_string(&content).expect("written")
    }

    fn same_when_read(path: &str, text: &[u8], read: impl Fn(&[u8]) -> String) {
        let convert = converter(path).expect(path);
        let binary = convert(text).expect(path);
        assert!(content_format::is_binary(&binary), "{path}");
        assert_eq!(convert(text).as_ref(), Ok(&binary), "{path}");
        assert_eq!(read(text), read(&binary), "{path}");
    }

    /// Every file of a kind that has a binary form.
    #[test]
    fn every_content_file_is_the_same_in_both_forms() {
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let files = pak::files_for(&content, Path::new("a.pak")).expect("listed");
        let registry = ComponentRegistry::engine();
        let (mut converted, mut left) = (0, Vec::new());
        for (path, source) in &files {
            let Source::File(file) = source else { continue };
            let file = std::fs::read(file).expect(path);
            if converter(path).is_none() {
                if ron::de::from_bytes::<ron::Value>(&file).is_ok() {
                    left.push(path.as_str());
                }
                continue;
            }
            match kind_of(path).unwrap_or_default().as_str() {
                "scene" => same_when_read(path, &file, |file| {
                    // The prefabs in it are binary too, as they are in the pak.
                    let mut prefab = |path: &str| {
                        let text = std::fs::read(content.join(path))?;
                        Ok(match content_format::is_binary(file) {
                            true => prefab_to_binary(&text).expect(path),
                            false => text,
                        })
                    };
                    let mut scene =
                        read_scene_with(&registry, file, path, &mut prefab).expect(path);
                    // With the hashes of the files.
                    scene.instances.clear();
                    assert_eq!(scene.messages, [""; 0], "{path}");
                    format!("{scene:?}")
                }),
                "prefab" => same_when_read(path, &file, |file| {
                    let prefab = Prefab::parse(&registry, file, &mut Vec::new()).expect(path);
                    format!("{prefab:?}")
                }),
                "material" => is_same::<MaterialDefinition>(path, &file),
                "matinst" => is_same::<MaterialInstanceDef>(path, &file),
                "graph" | "subgraph" | "animgraph" => {
                    same_when_read(path, &file, |file| as_text(parse_graph(file).expect(path)))
                }
                "curve" => {
                    same_when_read(path, &file, |file| as_text(parse_curve(file).expect(path)))
                }
                "blendspace" => same_when_read(path, &file, |file| {
                    as_text(parse_blend_space(file).expect(path))
                }),
                "import" => is_same::<ImportFile>(path, &file),
                "table" => same_when_read(path, &file, |file| {
                    let table = tables::parse(file, table::types()).expect(path);
                    format!("{:016x}\n{}", table.hash(), table.write_known())
                }),
                "input" => is_same::<InputActionSet>(path, &file),
                "paint" => is_same::<PaintList>(path, &file),
                _ if path.starts_with("collision/") => is_same::<CollisionManifest>(path, &file),
                _ => is_same::<WorldManifest>(path, &file),
            }
            converted += 1;
        }
        assert!(converted > 40, "{converted}");
        assert_eq!(left, [""; 0]);
    }

    /// Also where no scene has a link to it: a graph could spawn it.
    #[test]
    fn a_prefab_that_does_not_read_makes_no_package() {
        let check = |path: &str, entities: &str| {
            let text =
                format!(r#"(version: 2, name: "a", description: "", entities: [{entities}])"#);
            let files = BTreeMap::from([(path.to_string(), Source::Bytes(text.into_bytes()))]);
            check_links(&files)
        };
        for (path, entities, why) in [
            (
                "a.prefab",
                r#"(name: "a", prefab: "b.prefab")"#,
                "b.prefab is not in",
            ),
            ("a.prefab", r#"(name: "a", prefab: "A.prefab")"#, "contains"),
            ("a.prefab", "", "no entity"),
            (
                "a.prefab.scene",
                r#"(name: "a", prefab: "b.prefab")"#,
                "b.prefab is not in",
            ),
        ] {
            let error = check(path, entities).expect_err(entities);
            assert!(error.contains(why), "{error}");
        }
        assert_eq!(
            check("a.prefab.scene", r#"(name: "a", components: [])"#),
            Ok(())
        );
    }

    #[test]
    fn the_cook_says_which_fields_of_a_table_it_leaves_out() {
        let ty = &table::types()[0];
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let text = std::fs::read_to_string(content.join(ty.path)).expect("there");
        let text = text.replace("slot: 1", "note: 1, slot: 1");
        let mut files = [(ty.path.to_string(), Source::Bytes(text.into()))].into();
        let said = std::sync::Mutex::new(Vec::new());
        replace_text(&mut files, &|line| said.lock().unwrap().push(line)).expect("converted");
        let line =
            "content/data/abilities.table: strike, note: not in the pak, for nothing reads it";
        assert_eq!(said.into_inner().unwrap(), [line]);
        let packed = bytes_of(ty.path, &files[ty.path]).expect("there");
        let table = tables::parse(&packed, table::types()).expect("right");
        assert_eq!(table.table().unknown_fields().count(), 0);
    }

    /// The package would be made, and the game not start.
    #[test]
    fn a_file_of_a_newer_engine_is_not_packed() {
        for end in ["scene", "prefab", "graph", "curve", "blendspace", "table"] {
            let text = br#"(version: 99, name: "a", entities: [], nodes: [], tracks: [])"#;
            let table = br#"(version: 99, table: "Ability", rows: {})"#;
            let text = if end == "table" { &table[..] } else { text };
            let files = [(format!("a.{end}"), Source::Bytes(text.to_vec()))];
            let error = replace_text(&mut files.into(), &|_| {}).expect_err(end);
            assert!(error.contains("99"), "{error}");
        }
    }
}
