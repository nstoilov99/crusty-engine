//! Input names in scene components. Read the same field marks as the Inspector.
//! A closed file is only a warning. A rename is one command per open scene.

use super::{InputPage, Named, Selected};
use crate::engine::assets::{asset_source::AssetFiles, AssetType};
use crate::engine::ecs::{components::EntityGuid, ComponentRegistry, Name, SceneView};
use crate::engine::editor::{
    asset_browser::AssetRegistry, document::SceneDocument, hierarchy_panel::HierarchyPanel,
    input_names::InputName, settings_crusty::SettingsState, Change, ChangeCommand, Part,
};
use crate::engine::scene::{is_prefab, scene_format::Prefab, SceneFile};
use schema::{Step, Value};
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct InputUsers {
    pub open: Vec<String>,
    pub scenes: Vec<String>,
    pub other: Vec<String>,
    pub unchecked: Vec<String>,
    pub pictures: HashMap<String, &'static str>,
    pub rename: bool,
    pub playing: bool,
}

impl Selected {
    /// A context and an action may have the same name.
    fn fields<'a>(&self, ty: &'a schema::Type, value: &Value) -> Vec<&'a schema::Field> {
        ty.fields()
            .iter()
            .filter(|field| {
                let name = match (self, InputName::of(&field.flags)) {
                    (Self::Action(name), Some(InputName::Action(_)))
                    | (Self::Context(name), Some(InputName::Context)) => name,
                    _ => return false,
                };
                matches!(value.field(&field.key), Some(Value::Text(text)) if text == name)
            })
            .collect()
    }

    fn visit(
        &self,
        registry: &ComponentRegistry,
        world: &hecs::World,
        mut found: impl FnMut(hecs::Entity, &schema::Name, &[&schema::Field]),
    ) {
        for component in registry.iter() {
            if !component
                .ty
                .fields()
                .iter()
                .any(|field| InputName::of(&field.flags).is_some())
            {
                continue;
            }
            for (entity, _) in world.query::<&EntityGuid>().iter() {
                let Some(value) = component.read(world, entity) else {
                    continue;
                };
                let fields = self.fields(component.ty, &value);
                if !fields.is_empty() {
                    found(entity, &component.ty.key, &fields);
                }
            }
        }
    }

    fn used_in(
        &self,
        registry: &ComponentRegistry,
        files: &AssetFiles,
        path: &str,
    ) -> Result<bool, String> {
        let bytes = files.read_bytes(path).map_err(|err| err.to_string())?;
        let entities = if is_prefab(path) {
            Prefab::parse(registry, bytes, &mut Vec::new())?.entities
        } else {
            SceneFile::parse(registry, bytes, &mut Vec::new())?.entities
        };
        Ok(entities.iter().any(|entity| {
            entity.components.iter().any(|(key, value)| {
                registry
                    .get(key)
                    .is_some_and(|component| !self.fields(component.ty, value).is_empty())
            })
        }))
    }
}

impl InputPage {
    pub(crate) fn asked_about(&self) -> Option<Selected> {
        if let Some(selected) = &self.deleting {
            return Some(selected.clone());
        }
        match &self.naming.as_ref()?.what {
            Named::Action(name) => Some(Selected::Action(name.clone())),
            Named::Context(name) => Some(Selected::Context(name.clone())),
            _ => None,
        }
    }
}

impl SettingsState {
    /// Once when Rename or Delete opens. Open tabs supersede the saved scene.
    pub fn input_users<'a>(
        &mut self,
        registry: &ComponentRegistry,
        files: &AssetFiles,
        assets: &AssetRegistry,
        scenes: impl Iterator<Item = (&'a str, &'a str, &'a hecs::World)>,
        playing: bool,
    ) {
        // Recheck on return from editing the scene, never read the files every frame.
        let mut scenes = scenes;
        if !self.project_open {
            self.input.refresh_uses = true;
        } else if std::mem::take(&mut self.input.refresh_uses) && !self.input.remaining.is_empty() {
            let opened: Vec<_> = scenes.by_ref().collect();
            self.input.remaining.retain(|usage| {
                if let Some((_, _, world)) = opened.iter().find(|(path, _, _)| *path == usage.path)
                {
                    let mut found = false;
                    usage.from.visit(registry, world, |_, _, _| found = true);
                    found
                } else {
                    usage
                        .from
                        .used_in(registry, files, &usage.path)
                        .unwrap_or(true)
                }
            });
            return;
        }
        let Some(selected) = self.input.asked_about() else {
            self.input.users = None;
            return;
        };
        if self.input.users.is_some() {
            return;
        }
        let mut users = InputUsers {
            rename: !playing,
            playing,
            ..Default::default()
        };
        let mut opened = Vec::new();
        for (path, title, world) in scenes {
            if is_prefab(path) {
                continue;
            }
            opened.push(path);
            let scene = if path.is_empty() {
                title.to_string()
            } else {
                std::path::Path::new(path)
                    .file_stem()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| title.into())
            };
            let before = users.open.len();
            selected.visit(registry, world, |entity, _, _| {
                let name = world
                    .get::<&Name>(entity)
                    .map(|name| name.0.clone())
                    .unwrap_or_else(|_| "Unnamed entity".into());
                let label = format!("{name} in {scene}");
                let icon = HierarchyPanel::entity_icon_stem(SceneView::new(world), entity);
                users.pictures.insert(label.clone(), icon);
                users.open.push(label);
            });
            if users.open.len() > before {
                users.scenes.push(scene);
            }
        }
        users.open.sort();
        for path in assets
            .paths(AssetType::Scene)
            .into_iter()
            .chain(assets.paths(AssetType::Prefab))
        {
            if opened.contains(&path.as_str()) {
                continue;
            }
            match selected.used_in(registry, files, &path) {
                Ok(true) => users.other.push(path),
                Ok(false) => (),
                Err(_) => users.unchecked.push(format!("Couldn’t check {path}")),
            }
        }
        users.other.sort();
        self.input.users = Some(users);
    }

    pub fn take_input_rename(&mut self) -> Option<InputRename> {
        self.input.rename.take()
    }
}

pub struct InputRename {
    /// A repair from the warning opens and changes this scene alone.
    pub scene: Option<String>,
    pub(in crate::engine::editor) from: Selected,
    pub(in crate::engine::editor) to: String,
}

impl InputRename {
    pub fn command(&self, doc: &SceneDocument) -> Option<(ChangeCommand, hecs::Entity)> {
        if self.scene.as_deref().is_some_and(|path| path != doc.path) {
            return None;
        }
        let old = match &self.from {
            Selected::Action(old) | Selected::Context(old) => old,
        };
        if old == &self.to || is_prefab(doc.path) {
            return None;
        }
        let mut changes = Vec::new();
        let mut first = None;
        self.from
            .visit(doc.registry, doc.world, |entity, key, fields| {
                let Some(id) = crate::engine::ecs::hierarchy::id_of(doc.world, entity) else {
                    return;
                };
                first.get_or_insert(entity);
                for field in fields {
                    changes.push(Change {
                        id,
                        part: Part::Component(key.clone()),
                        path: vec![Step::Field(field.key.clone())],
                        value: Some(Value::Text(self.to.clone())),
                    });
                }
            });
        Some((
            ChangeCommand::new(changes, format!("Rename input “{old}” to “{}”", self.to)),
            first?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::assets::asset_source::AssetFiles;
    use crate::engine::ecs::ComponentRegistry;
    use crate::engine::editor::{document::Roots, CommandHistory};
    use game_shared::components::PlayerInput;

    #[test]
    fn one_undo_per_scene_restores_every_use_of_the_action_and_leaves_contexts_alone() {
        let mut world = hecs::World::new();
        let player = PlayerInput {
            mapping_context: "jump".into(),
            sprint_action: "jump".into(),
            ..Default::default()
        };
        let first = world.spawn((player,));
        let second = world.spawn((PlayerInput::default(),));
        let mut doc = SceneDocument {
            world: &mut world,
            registry: &ComponentRegistry::engine(),
            roots: &mut Roots::new(vec![first, second]),
            files: &AssetFiles::in_folder("."),
            path: "scenes/run.scene",
        };
        doc.sync();
        let mut history = CommandHistory::new(10);
        let mut rename = InputRename {
            scene: Some("scenes/other.scene".into()),
            from: Selected::Action("jump".into()),
            to: "spring".into(),
        };
        assert!(rename.command(&doc).is_none());
        rename.scene = Some(doc.path.into());
        let (command, selected) = rename.command(&doc).unwrap();
        assert!([first, second].contains(&selected));
        history.execute(Box::new(command), &mut doc).unwrap();
        let read =
            |doc: &SceneDocument, entity| (*doc.world.get::<&PlayerInput>(entity).unwrap()).clone();
        assert_eq!(read(&doc, first).mapping_context, "jump");
        assert_eq!(read(&doc, first).sprint_action, "spring");
        assert_eq!(read(&doc, second).jump_action, "spring");
        assert!(rename.command(&doc).is_none());
        history.undo(&mut doc).unwrap();
        assert_eq!(read(&doc, first).sprint_action, "jump");
        assert_eq!(read(&doc, first).jump_action, "jump");
        assert_eq!(read(&doc, second).jump_action, "jump");
        assert!(!history.is_dirty());
        history.redo(&mut doc).unwrap();
        assert_eq!(read(&doc, first).jump_action, "spring");
    }
}
