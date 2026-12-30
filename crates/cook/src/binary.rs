//! What the editor saves as RON goes into the pak in its binary form.

use content_format::Content;
use curve_asset::parse_curve;
use game_shared::collision::format::CollisionManifest;
use game_shared::world_manifest::WorldManifest;
use node_graph_types::parse_graph;
use rust_engine::engine::animation::blend_space::parse_blend_space;
use rust_engine::engine::assets::import::ImportFile;
use rust_engine::engine::assets::mesh_import::MaterialDefinition;
use rust_engine::engine::assets::pak::Source;
use rust_engine::engine::rendering::rendering_3d::MaterialInstanceDef;
use rust_engine::engine::scene::{prefab_to_binary, scene_to_binary};
use std::collections::BTreeMap;

type Convert = fn(&[u8]) -> Result<Vec<u8>, String>;

/// How the file at this path becomes binary. `None` for one that is not RON, and for the
/// input assets, which the game does not read.
fn converter(path: &str) -> Option<Convert> {
    fn as_binary<T: Content>(file: &[u8]) -> Result<Vec<u8>, String> {
        content_format::to_binary(&content_format::read::<T>(file)?)
    }
    // As the game reads it, which refuses a newer version.
    fn parsed<T: Content, E: ToString>(content: Result<T, E>) -> Result<Vec<u8>, String> {
        content_format::to_binary(&content.map_err(|e| e.to_string())?)
    }
    // The files of before each kind had an extension of its own.
    let path = path.to_lowercase();
    if path.starts_with("collision/") && path.ends_with("/manifest.ron") {
        return Some(as_binary::<CollisionManifest>);
    }
    let name = path.strip_suffix(".ron").unwrap_or(&path);
    Some(match name.rsplit_once('.')?.1 {
        "scene" => scene_to_binary,
        "prefab" => prefab_to_binary,
        "material" => as_binary::<MaterialDefinition>,
        "matinst" => as_binary::<MaterialInstanceDef>,
        "graph" | "subgraph" | "animgraph" => |file| parsed(parse_graph(file)),
        "curve" => |file| parsed(parse_curve(file)),
        "blendspace" => |file| parsed(parse_blend_space(file)),
        "world" => as_binary::<WorldManifest>,
        // Of a mesh without a source. That of a source is binary already.
        "import" => as_binary::<ImportFile>,
        _ => return None,
    })
}

/// Whether this is a file that is RON until it is packed.
pub fn is_text(path: &str) -> bool {
    converter(path).is_some()
}

/// Puts the binary form in the place of all RON that the game reads. The paths stay.
pub fn replace_text(files: &mut BTreeMap<String, Source>) -> Result<(), String> {
    for (path, source) in files {
        let Some(convert) = converter(path) else {
            continue;
        };
        let read = match &*source {
            Source::File(file) => std::fs::read(file).map_err(|e| e.to_string()),
            Source::Bytes(bytes) => Ok(bytes.clone()),
        };
        let binary = read.and_then(|bytes| convert(&bytes));
        *source = Source::Bytes(binary.map_err(|e| format!("content/{path}: {e}"))?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_engine::engine::assets::pak;
    use rust_engine::engine::ecs::ComponentRegistry;
    use rust_engine::engine::scene::{read_scene, Prefab};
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

    /// Every file of a kind that has a binary form. What is left is not read by the game.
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
            match path.rsplit_once('.').expect(path).1 {
                "scene" => same_when_read(path, &file, |file| {
                    let scene = read_scene(&registry, file, path).expect(path);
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
                _ if path.starts_with("collision/") => is_same::<CollisionManifest>(path, &file),
                _ => is_same::<WorldManifest>(path, &file),
            }
            converted += 1;
        }
        assert!(converted > 40, "{converted}");
        // The editor alone reads these.
        let known = [
            "NewMappingContext.mappingcontext",
            "Shoot.inputaction",
            "Shoot.ron",
        ];
        left.sort_by_key(|path| known.iter().position(|known| known == path));
        assert_eq!(left, known);
    }

    /// The package would be made, and the game not start.
    #[test]
    fn a_file_of_a_newer_engine_is_not_packed() {
        for end in ["scene", "prefab", "graph", "curve", "blendspace"] {
            let text = br#"(version: 99, name: "a", entities: [], nodes: [], tracks: [])"#;
            let files = [(format!("a.{end}"), Source::Bytes(text.to_vec()))];
            let error = replace_text(&mut files.into()).expect_err(end);
            assert!(error.contains("99"), "{error}");
        }
    }
}
