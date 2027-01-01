//! Direct references to an asset or to anything in a folder. Check live
//! entities first so the warning can name the object that needs repair.

use super::AssetRegistry;
use crate::engine::assets::asset_source::{clean, with_slashes, AssetFiles};
use crate::engine::assets::AssetType;
use crate::engine::ecs::{ComponentRegistry, Name, Parent, SceneView, World};
use crate::engine::editor::hierarchy_panel::HierarchyPanel;
use crate::engine::scene::{prefab::is_at, Instance};
use schema::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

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

#[derive(Default)]
pub struct AssetUses {
    /// Each with the picture that the Hierarchy has for it.
    objects: BTreeMap<String, &'static str>,
    scenes: BTreeSet<String>,
    documents: BTreeSet<String>,
    pub unreadable: usize,
}

impl AssetUses {
    pub fn scene(
        &mut self,
        path: &str,
        components: &ComponentRegistry,
        world: &World,
        file: &str,
        name: &str,
    ) {
        if is_at(file, path) {
            return;
        }
        for entity in world.iter() {
            let id = entity.entity();
            let linked = entity
                .get::<&Instance>()
                .is_some_and(|it| refers(&it.link.prefab, path));
            if !linked
                && !components
                    .read(world, id)
                    .iter()
                    .any(|(_, v)| component_ref(v, path))
            {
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
            self.scenes.insert(file.to_owned());
            let icon = HierarchyPanel::entity_icon_stem(SceneView::new(world), id);
            self.objects.insert(format!("{object} ({name})"), icon);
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
        for asset in registry.all() {
            use AssetType::*;
            if !matches!(
                asset.asset_type,
                Scene | Prefab | Material | Graph | AnimGraph | Table | BlendSpace
            ) {
                continue;
            }
            let file = with_slashes(&asset.path);
            if is_at(&file, path) || self.scenes.contains(&file) {
                continue;
            }
            match files
                .read_bytes(&file)
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
            {
                Some(text) => self.document(path, &file, &text),
                None => self.unreadable += 1,
            }
        }
    }

    /// The files that have it in them, scenes first. One that was never saved has no name.
    pub fn files(self) -> Vec<String> {
        let all = self.scenes.into_iter().chain(self.documents);
        all.filter(|file| !file.is_empty()).collect()
    }

    /// Several entities in one open scene still refer to the same file.
    pub(crate) fn file_count(&self) -> usize {
        self.scenes
            .union(&self.documents)
            .filter(|path| !path.is_empty())
            .count()
    }

    pub fn names(self) -> Vec<String> {
        self.objects.into_keys().chain(self.documents).collect()
    }

    /// The pictures of the objects in [`Self::names`], as the Hierarchy shows them.
    pub fn pictures(&self) -> HashMap<String, &'static str> {
        let objects = self.objects.iter();
        objects.map(|(name, icon)| (name.clone(), *icon)).collect()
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
        let mut uses = AssetUses::default();
        let path = "models/hero.fbx";
        uses.scene(
            path,
            &ComponentRegistry::engine(),
            &world,
            "hero.scene",
            "this scene",
        );
        for _ in 0..2 {
            uses.document(path, "move.blend", r#"(clip:"models/hero.fbx#Walk")"#);
        }
        let pictures = uses.pictures();
        assert_eq!(pictures.len(), 1);
        assert!(pictures.contains_key("Player / Rig (this scene)"));
        assert_eq!(uses.names(), ["Player / Rig (this scene)", "move.blend"]);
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
