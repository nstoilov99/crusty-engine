//! Direct references to an asset or to anything in a folder. Check live
//! entities first so the warning can name the object that needs repair.

use super::AssetRegistry;
use crate::engine::assets::asset_source::{clean, AssetFiles};
use crate::engine::assets::AssetType;
use crate::engine::ecs::{ComponentRegistry, Name, Parent, SceneView, World};
use crate::engine::editor::hierarchy_panel::HierarchyPanel;
use crate::engine::scene::{prefab::is_at, Instance};
use schema::Value;
use std::collections::{BTreeMap, BTreeSet};

fn refers(text: &str, path: &str) -> bool {
    // Embedded animations have keys such as "walk.fbx#Take 1".
    let (file, _) = crate::engine::assets::import::split_clip(text);
    is_at(file, path)
}

fn component_ref(value: &Value, path: &str) -> bool {
    match value {
        Value::Text(text) => refers(text, path),
        Value::List(items) => items.iter().any(|v| component_ref(v, path)),
        Value::Map(map) => map.values().any(|v| component_ref(v, path)),
        Value::Struct(fields) | Value::Choice(_, fields) => {
            fields.iter().any(|(_, v)| component_ref(v, path))
        }
        Value::Raw(text) => file_ref(text, path),
        _ => false,
    }
}

/// Whether the file with this `text` has the asset at `path` in it.
pub fn file_ref(text: &str, path: &str) -> bool {
    any_text(text, path, |it| refers(it, path))
}

/// A material names its textures from the folder that it is in.
fn material_ref(material: &str, text: &str, path: &str) -> bool {
    let folder = material.rsplit_once('/').map_or("", |(folder, _)| folder);
    any_text(text, path, |it| {
        !it.is_empty() && refers(&clean(&format!("{folder}/{it}")), path)
    })
}

/// Whether one of the texts in the file `text` is what `is_it` looks for.
fn any_text(text: &str, path: &str, is_it: impl Fn(&str) -> bool + Copy) -> bool {
    fn has(value: &ron::Value, is_it: impl Fn(&str) -> bool + Copy) -> bool {
        use ron::Value::*;
        match value {
            String(text) => is_it(text),
            Map(map) => map.iter().any(|(_, v)| has(v, is_it)),
            Seq(items) => items.iter().any(|v| has(v, is_it)),
            Option(Some(value)) => has(value, is_it),
            _ => false,
        }
    }
    // Most files never mention this name. Do not deserialize them all.
    let leaf = path.rsplit('/').next().unwrap_or(path);
    if !text.contains(leaf) {
        return false;
    }
    match ron::from_str::<ron::Value>(text) {
        Ok(value) => has(&value, is_it),
        // A partially edited document can still contain a valid link.
        Err(_) => text.split('"').skip(1).step_by(2).any(is_it),
    }
}

/// The kinds of files that can have another one in them.
pub(super) const WITH_LINKS: [AssetType; 7] = {
    use AssetType::*;
    [Scene, Prefab, Material, Graph, AnimGraph, Table, BlendSpace]
};

pub fn files_with_links(registry: &AssetRegistry) -> Vec<String> {
    let files = WITH_LINKS.into_iter().flat_map(|kind| registry.paths(kind));
    files.collect()
}

#[derive(Clone, Debug, Default)]
pub struct AssetUses {
    // Each open file counts once, no matter how many entities refer to the asset.
    scenes: BTreeMap<String, Vec<(String, &'static str)>>,
    current: Option<String>,
    documents: BTreeSet<String>,
    pub unreadable: usize,
}

impl AssetUses {
    /// An open scene, for several assets, each with what is known of it. The components of
    /// every entity are read once.
    pub fn scene(
        assets: &mut [(&str, Self)],
        components: &ComponentRegistry,
        world: &World,
        file: &str,
        current: bool,
    ) {
        let mut assets: Vec<_> = assets.iter_mut().filter(|it| !is_at(file, it.0)).collect();
        if assets.is_empty() {
            return;
        }
        for entity in world.iter() {
            let id = entity.entity();
            let link = entity.get::<&Instance>();
            let values = components.read(world, id);
            let refers_to = |path: &str| {
                link.as_ref()
                    .is_some_and(|it| refers(&it.link.prefab, path))
                    || values.iter().any(|(_, v)| component_ref(v, path))
            };
            let mut users = assets.iter_mut().filter(|it| refers_to(it.0)).peekable();
            if users.peek().is_none() {
                continue;
            }
            let mut object = entity
                .get::<&Name>()
                .map(|n| n.0.clone())
                .unwrap_or_else(|| "Unnamed entity".into());
            if let Some(parent) = entity.get::<&Parent>() {
                if let Ok(n) = world.get::<&Name>(parent.entity()) {
                    object = format!("{} / {object}", n.0);
                }
            }
            let icon = HierarchyPanel::entity_icon_stem(SceneView::new(world), id);
            for (_, uses) in users {
                if current {
                    uses.current = Some(file.to_owned());
                }
                let objects = uses.scenes.entry(file.to_owned()).or_default();
                objects.push((object.clone(), icon));
            }
        }
    }

    pub fn document(&mut self, path: &str, file: &str, text: &str) {
        let is_material = file.ends_with(".material");
        let refers = file_ref(text, path) || (is_material && material_ref(file, text, path));
        if !is_at(file, path) && refers {
            self.documents.insert(file.to_owned());
        }
    }

    pub fn saved(&mut self, path: &str, files: &AssetFiles, registry: &AssetRegistry) {
        Self::saved_of_all([(path, self)], files, &files_with_links(registry));
    }

    /// As [`saved`](Self::saved), of several assets, each with what is known of it: every one
    /// of the files `all` is read once.
    pub fn saved_of_all<'a>(
        assets: impl IntoIterator<Item = (&'a str, &'a mut Self)>,
        files: &AssetFiles,
        all: &[String],
    ) {
        let mut assets: Vec<_> = assets.into_iter().collect();
        for file in all {
            let ask =
                |it: &&mut (&str, &mut Self)| !is_at(file, it.0) && !it.1.scenes.contains_key(file);
            let mut asking = assets.iter_mut().filter(ask).peekable();
            if asking.peek().is_none() {
                continue;
            }
            let text = files.read_bytes(file).ok();
            let text = text.and_then(|bytes| String::from_utf8(bytes).ok());
            for (path, uses) in asking {
                match &text {
                    Some(text) => uses.document(path, file, text),
                    None => uses.unreadable += 1,
                }
            }
        }
    }

    /// The files that have it in them, scenes first. One that was never saved has no name.
    pub fn files(self) -> Vec<String> {
        let mut files = self.documents;
        for path in self.scenes.keys() {
            files.remove(path);
        }
        self.scenes
            .into_keys()
            .chain(files)
            .filter(|path| !path.is_empty())
            .collect()
    }

    pub(crate) fn heading(&self) -> String {
        let saved = self.scenes.keys().filter(|path| !path.is_empty()).count()
            + self
                .documents
                .iter()
                .filter(|file| !self.scenes.contains_key(*file))
                .count();
        let here = self.current.is_some();
        let untitled = self.scenes.contains_key("");
        let files = if saved == 1 {
            "1 file".to_owned()
        } else {
            format!("{saved} files")
        };
        match (saved, here, untitled) {
            (0, true, _) | (1, true, false) => "This scene uses it".into(),
            (0, false, true) => "An unsaved scene uses it".into(),
            (_, true, true) if self.current.as_deref() == Some("") => {
                format!("Used by {files} and this unsaved scene")
            }
            (_, true, true) => {
                format!("Used by {files}, including this scene, and an unsaved scene")
            }
            (_, false, true) => format!("Used by {files} and an unsaved scene"),
            (_, true, false) => format!("Used by {files}, including this scene"),
            _ => format!("Used by {files}"),
        }
    }

    /// Each row is a file or one of its entities and the entity's Hierarchy icon.
    pub(crate) fn rows(&self) -> Vec<(&str, Option<&'static str>)> {
        let mut rows = Vec::new();
        for (path, entities) in &self.scenes {
            let name = if path.is_empty() {
                "Untitled"
            } else {
                path.as_str()
            };
            rows.push((name, None));
            let start = rows.len();
            rows.extend(
                entities
                    .iter()
                    .map(|(name, icon)| (name.as_str(), Some(*icon))),
            );
            rows[start..].sort_unstable();
        }
        for file in &self.documents {
            if !self.scenes.contains_key(file) {
                rows.push((file.as_str(), None));
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_the_live_object_and_counts_the_same_document_only_once() {
        use crate::engine::ecs::MeshRenderer;
        let mut world = World::new();
        let parent = world.spawn((Name("Player".into()),));
        world.spawn((
            Name("Rig".into()),
            Parent::new(parent),
            MeshRenderer {
                mesh_path: "models/hero.fbx".into(),
                ..Default::default()
            },
        ));
        let path = "models/hero.fbx";
        let mut both = [path, "models/other.fbx"].map(|path| (path, AssetUses::default()));
        let components = ComponentRegistry::engine();
        AssetUses::scene(&mut both, &components, &world, "hero.scene", true);
        let [(_, mut uses), (_, other)] = both;
        assert!(other.rows().is_empty());
        for _ in 0..2 {
            uses.document(path, "move.blend", r#"(clip:"models/hero.fbx#Walk")"#);
        }
        uses.document(path, "hero.scene", r#"(mesh:"models/hero.fbx")"#);
        let rows = uses.rows();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], ("hero.scene", None));
        assert_eq!(rows[1].0, "Player / Rig");
        assert!(rows[1].1.is_some());
        assert_eq!(rows[2], ("move.blend", None));
        assert_eq!(uses.heading(), "Used by 2 files, including this scene");
        assert_eq!(uses.clone().files(), ["hero.scene", "move.blend"]);
        let mut one = [(path, uses)];
        AssetUses::scene(&mut one, &components, &world, "", false);
        let [(_, uses)] = one;
        assert_eq!(
            uses.heading(),
            "Used by 2 files, including this scene, and an unsaved scene"
        );
        assert_eq!(uses.files(), ["hero.scene", "move.blend"]);
    }

    #[test]
    fn exact_links_folders_and_embedded_clips() {
        let doc = r#"(properties:{"clip": Asset("models/a.fbx#Run")}, base:Some("m/a.material"))"#;
        assert!(file_ref(doc, "models/a.fbx"));
        assert!(file_ref(doc, "models"));
        assert!(file_ref(doc, "m/a.material"));
        assert!(!file_ref(doc, "models/a"));
        assert!(!file_ref(doc, "a.fbx"));
        assert!(!file_ref(r#"(name:"models/a.fbx backup")"#, "models/a.fbx"));
        assert!(!file_ref("// \"a.fbx\"\n()", "a.fbx"));
    }
    #[test]
    fn a_material_names_its_textures_from_its_folder() {
        let mut uses = AssetUses::default();
        let path = "textures/wood.png";
        for (file, text) in [
            (
                "mat/a.material",
                r#"(albedo_texture:"../textures/wood.png")"#,
            ),
            ("textures/b.material", r#"(albedo_texture:"wood.png")"#),
            ("c.material", r#"(albedo_texture:"textures/wood.png")"#),
            ("mat/d.material", r#"(albedo_texture:"wood.png")"#),
        ] {
            uses.document(path, file, text);
        }
        assert_eq!(
            uses.files(),
            ["c.material", "mat/a.material", "textures/b.material"]
        );
    }

    #[test]
    fn several_assets_are_looked_for_at_once() {
        let folder = std::env::temp_dir().join(format!("crusty_uses_{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        let write = |name: &str, text: &str| std::fs::write(folder.join(name), text);
        write("a.scene", r#"(mesh:"a.fbx",other:"b.fbx")"#).expect("written");
        write("b.scene", r#"(mesh:"b.fbx")"#).expect("written");
        let all = ["a.scene", "b.scene", "gone.scene"].map(String::from);
        let mut uses = [(); 2].map(|()| AssetUses::default());
        let assets = ["a.fbx", "b.fbx"].into_iter().zip(&mut uses);
        AssetUses::saved_of_all(assets, &AssetFiles::in_folder(&folder), &all);
        std::fs::remove_dir_all(&folder).expect("removed");
        assert_eq!(uses.each_ref().map(|it| it.unreadable), [1, 1]);
        let files = uses.map(AssetUses::files);
        assert_eq!(files, [vec!["a.scene"], vec!["a.scene", "b.scene"]]);
    }

    #[test]
    fn saved_documents_can_have_different_shapes() {
        for file in [
            r#"(entities:[(mesh_path:"a.fbx")])"#,
            r#"MaterialInstanceDef(base_material:"a.fbx")"#,
            r#"(samples:[(clip:"a.fbx#Walk")])"#,
            r#"(rows:{"id":(source:"a.fbx")})"#,
        ] {
            assert!(file_ref(file, "a.fbx"), "{file}");
        }
    }
}
