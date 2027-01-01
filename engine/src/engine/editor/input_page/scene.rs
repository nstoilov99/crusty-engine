//! Input names in scene components. Read the same field marks as the Inspector.
//! Closed scenes are saved with the input file. Open scenes use their command histories.

use super::{InputPage, Named, Selected};
use crate::engine::assets::{asset_source::AssetFiles, AssetType};
use crate::engine::ecs::{components::EntityGuid, ComponentRegistry, Name, SceneView};
use crate::engine::editor::{
    asset_browser::AssetRegistry, document::SceneDocument, hierarchy_panel::HierarchyPanel,
    input_names::InputName, settings_crusty::SettingsState, Change, ChangeCommand, Part,
};
use crate::engine::input::input_file;
use crate::engine::scene::{is_prefab, scene_format::Prefab, SceneFile};
use crate::engine::utils::save_together::{Saved, Saving};
use schema::{Step, Value};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// A step of settings history, including which scenes the user agreed to change.
#[derive(Clone, PartialEq)]
pub(crate) struct Rename {
    pub from: Selected,
    pub to: Selected,
    pub paths: Vec<String>,
}

#[derive(Default)]
pub(super) struct Targets {
    pub registry: Option<Arc<ComponentRegistry>>,
    pub open: Vec<String>,
    playing: bool,
}

#[derive(Default)]
pub(crate) struct InputUsers {
    pub open: Vec<String>,
    pub paths: Vec<String>,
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

    fn name(&self) -> &str {
        match self {
            Self::Action(name) | Self::Context(name) => name,
        }
    }
}

pub(super) fn common(a: &[Rename], b: &[Rename]) -> usize {
    a.iter().zip(b).take_while(|(a, b)| a == b).count()
}

impl InputPage {
    pub(super) fn write_input(
        &mut self,
        files: &AssetFiles,
    ) -> Result<(), Box<dyn std::error::Error>> {
        // Undo can cross a save. Walk back the old branch before applying the new one.
        let same = common(&self.saved_renames, &self.renames);
        let old = &self.saved_renames[same..];
        let new = &self.renames[same..];
        let back = old.iter().rev().map(|r| (&r.to, &r.from));
        let next = new.iter().map(|r| (&r.from, &r.to));
        let changes: Vec<_> = back
            .chain(next)
            .map(|(from, to)| InputRename {
                scene: None,
                from: from.clone(),
                to: to.name().to_owned(),
            })
            .collect();
        if self.targets.playing {
            return Err("Stop the game to rename inputs in scenes.".into());
        }
        let registry = self
            .targets
            .registry
            .as_ref()
            .ok_or("Scene list unavailable")?;
        let root = files.folder().ok_or("The game files are packed")?;
        let mut saving = Saving::start(&root)?;
        let mut writes = vec![(
            input_file::INPUT_FILE.to_owned(),
            input_file::text_of(&self.edited)?.into_bytes(),
        )];
        // Re-read once at save, preserving unrelated edits and excluding every live tab.
        let paths: BTreeSet<_> = old
            .iter()
            .chain(new)
            .flat_map(|r| &r.paths)
            .filter(|path| !self.targets.open.contains(path))
            .collect();
        for path in paths {
            let bytes = files.read_bytes(path)?;
            let mut scene = SceneFile::parse(registry, bytes, &mut Vec::new())
                .map_err(|why| format!("{path}: {why}"))?;
            let mut changed = false;
            for (key, value) in scene
                .entities
                .iter_mut()
                .flat_map(|entity| &mut entity.components)
            {
                let Some(component) = registry.get(key) else {
                    continue;
                };
                for rename in &changes {
                    for field in rename.from.fields(component.ty, value) {
                        if let Some(text) = value.field_mut(&field.key) {
                            *text = Value::Text(rename.to.clone());
                            changed = true;
                        }
                    }
                }
            }
            if changed {
                writes.push((path.clone(), scene.to_text(registry).into_bytes()));
            }
        }
        if let Saved::Later(why) = saving.save(&writes)? {
            drop(saving);
            let _finished = files
                .finish_saves()
                .map_err(|err| format!("Could not finish saving input: {why}. {err}"))?;
        }
        self.ready.extend(changes);
        Ok(())
    }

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
        registry: &Arc<ComponentRegistry>,
        files: &AssetFiles,
        assets: &AssetRegistry,
        scenes: impl Iterator<Item = (&'a str, &'a str, &'a hecs::World)>,
        playing: bool,
    ) {
        let pending = self.input.renames != self.input.saved_renames;
        if !self.project_open {
            self.input.refresh_uses = true;
            if !pending {
                return;
            }
        }
        let targets = &mut self.input.targets;
        targets.playing = playing;
        targets.registry = Some(registry.clone());
        // A tab may have opened or closed while the rename waited for Save.
        let opened: Vec<_> = scenes.collect();
        if !targets
            .open
            .iter()
            .map(String::as_str)
            .eq(opened.iter().map(|it| it.0))
        {
            targets.open = opened.iter().map(|it| it.0.to_owned()).collect();
        }
        if !self.project_open {
            return;
        }
        // Recheck on return from editing the scene, never read the files every frame.
        if std::mem::take(&mut self.input.refresh_uses) && !self.input.remaining.is_empty() {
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
        for (path, title, world) in opened {
            if is_prefab(path) {
                continue;
            }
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
            if users.open.len() > before && !path.is_empty() {
                users.paths.push(path.into());
            }
        }
        users.open.sort();
        for path in assets
            .paths(AssetType::Scene)
            .into_iter()
            .chain(assets.paths(AssetType::Prefab))
        {
            if self.input.targets.open.contains(&path) && !is_prefab(&path) {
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
        self.input
            .rename
            .take()
            .or_else(|| self.input.ready.pop_front())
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
