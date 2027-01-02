//! Input names in the components of scenes. Reads the same field marks as the Inspector.
//! A save of the input file writes the closed scenes with it. Open scenes get an undo step.

use super::{names_of, Ids, InputPage, Named, RemainingUse, Selected};
use crate::engine::assets::{asset_source::AssetFiles, AssetType};
use crate::engine::ecs::{components::EntityGuid, ComponentRegistry, Name, SceneView};
use crate::engine::editor::{
    asset_browser::AssetRegistry, console::LogMessage, document::SceneDocument,
    hierarchy_panel::HierarchyPanel, input_names::InputName, scene_tab::is_same_file,
    settings_crusty::SettingsState, Change, ChangeCommand, Part,
};
use crate::engine::input::{
    enhanced_action::{InputActionSet, Renamed},
    input_file,
};
use crate::engine::scene::{
    is_prefab,
    links::{self, Override},
    scene_format::Prefab,
    EntityData, SceneFile,
};
use crate::engine::utils::save_together::{Saved, Saving};
use schema::{Step, Type, Value};
use std::collections::{BTreeSet, HashMap};
use std::io::ErrorKind;
use std::sync::Arc;

/// What a save and the search for old names go by.
#[derive(Default)]
pub(super) struct Targets {
    registry: Option<Arc<ComponentRegistry>>,
    open: Vec<String>,
    /// All of the project, and the revision of the list that they are from.
    scenes: Vec<String>,
    revision: Option<u64>,
    /// Whether `InputPage::remaining` is what the files and the open tabs say now.
    has_looked: bool,
}

impl Targets {
    pub fn look_again(&mut self) {
        self.has_looked = false;
    }
}

#[derive(Default)]
pub(crate) struct InputUsers {
    pub open: Vec<String>,
    pub other: Vec<String>,
    pub unchecked: Vec<String>,
    pub pictures: HashMap<String, &'static str>,
    pub rename: bool,
    pub playing: bool,
}

impl Selected {
    pub(super) fn name(&self) -> &str {
        match self {
            Self::Action(name) | Self::Context(name) => name,
        }
    }

    /// An action if `other` is one, and else a context.
    pub(super) fn of_kind(other: &Self, name: &str) -> Self {
        match other {
            Self::Action(_) => Self::Action(name.into()),
            Self::Context(_) => Self::Context(name.into()),
        }
    }

    /// What this text in a field with these marks names. A context and an action may have
    /// the same name.
    fn of(flags: &[schema::Name], text: &str) -> Option<Self> {
        Some(match InputName::of(flags)? {
            InputName::Action(_) => Self::Action(text.into()),
            InputName::Context => Self::Context(text.into()),
        })
    }
}

impl Renamed {
    /// The new name of `old`.
    pub(super) fn get(&self, old: &Selected) -> Option<&String> {
        match old {
            Selected::Action(name) => self.actions.get(name),
            Selected::Context(name) => self.contexts.get(name),
        }
    }

    fn add(&mut self, old: &Selected, new: &str) {
        match old {
            Selected::Action(name) => self.actions.insert(name.clone(), new.into()),
            Selected::Context(name) => self.contexts.insert(name.clone(), new.into()),
        };
    }

    pub(in crate::engine::editor) fn one(old: &Selected, new: &str) -> Self {
        let mut one = Self::default();
        one.add(old, new);
        one
    }

    /// The same old names once `next` is renamed, too.
    fn then(&self, next: &Self) -> Self {
        let mut all = self.clone();
        for (names, next) in [
            (&mut all.actions, &next.actions),
            (&mut all.contexts, &next.contexts),
        ] {
            for new in names.values_mut() {
                if let Some(newer) = next.get(new) {
                    new.clone_from(newer);
                }
            }
            names.extend(next.clone());
        }
        all
    }

    /// Without those that mean nothing in `set`.
    fn for_set(mut self, set: &InputActionSet) -> Self {
        let has = |name: &str| set.actions.contains_key(name);
        self.actions.retain(|old, new| !has(old) && has(new));
        let has = |name: &str| set.context(name).is_some();
        self.contexts.retain(|old, new| !has(old) && has(new));
        self
    }
}

/// Calls `each` with the input names in the fields of a component.
fn each_name(
    ty: &Type,
    value: &mut Value,
    each: &mut dyn FnMut(&schema::Name, Selected, &mut String),
) {
    for (key, value) in value.fields_mut().into_iter().flatten() {
        let field = ty.fields().iter().find(|field| field.key == *key);
        if let (Some(field), Value::Text(text)) = (field, value) {
            if let Some(name) = Selected::of(&field.flags, text) {
                each(key, name, text);
            }
        }
    }
}

/// The same for all in a file, and for what its instances change in their prefabs.
fn each_name_in(
    registry: &ComponentRegistry,
    entities: &mut [EntityData],
    each: &mut dyn FnMut(Selected, &mut String),
) {
    for entity in entities {
        for (key, value) in &mut entity.components {
            if let Some(known) = registry.get(key) {
                each_name(known.ty, value, &mut |_, name, text| each(name, text));
            }
        }
        for it in entity.link.iter_mut().flat_map(|link| &mut link.overrides) {
            let Override {
                part: links::Part::Component(key),
                path,
                change: links::Change::Set(value) | links::Change::Add(value),
                ..
            } = it
            else {
                continue;
            };
            let Some(known) = registry.get(key) else {
                continue;
            };
            match (path.as_slice(), value) {
                ([], value) => each_name(known.ty, value, &mut |_, name, text| each(name, text)),
                ([Step::Field(key)], Value::Text(text)) => {
                    let field = known.ty.fields().iter().find(|field| field.key == *key);
                    if let Some(name) = field.and_then(|it| Selected::of(&it.flags, text)) {
                        each(name, text);
                    }
                }
                _ => {}
            }
        }
    }
}

/// The same for an open scene or prefab, with where each of them is.
fn each_name_in_world(
    registry: &ComponentRegistry,
    world: &hecs::World,
    mut each: impl FnMut(hecs::Entity, &schema::Name, &schema::Name, Selected),
) {
    for component in registry.iter() {
        let mut fields = component.ty.fields().iter();
        if !fields.any(|field| InputName::of(&field.flags).is_some()) {
            continue;
        }
        for (entity, _) in world.query::<&EntityGuid>().iter() {
            if let Some(mut value) = component.read(world, entity) {
                each_name(component.ty, &mut value, &mut |field, name, _| {
                    each(entity, &component.ty.key, field, name);
                });
            }
        }
    }
}

/// What the file at `path` says, unless it is gone.
fn read(files: &AssetFiles, path: &str) -> Result<Option<Vec<u8>>, String> {
    match files.read_bytes(path) {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// Those of the old names that the file at `path` has.
fn names_in_file(
    names: &Renamed,
    registry: &ComponentRegistry,
    files: &AssetFiles,
    path: &str,
) -> Result<BTreeSet<Selected>, String> {
    let mut found = BTreeSet::new();
    if let Some(file) = read(files, path)? {
        let mut entities = match is_prefab(path) {
            true => Prefab::parse(registry, file, &mut Vec::new())?.entities,
            false => SceneFile::parse(registry, file, &mut Vec::new())?.entities,
        };
        each_name_in(registry, &mut entities, &mut |name, _| {
            if names.get(&name).is_some() {
                found.insert(name);
            }
        });
    }
    Ok(found)
}

impl InputPage {
    /// What is renamed since the last save: all of it, and that which the scenes get.
    pub(super) fn renames(&self) -> [Renamed; 2] {
        let [mut all, mut in_scenes] = [Renamed::default(), Renamed::default()];
        for (old, id) in &self.saved_ids {
            let mut now = self.ids.iter().filter(|(_, it)| *it == id);
            let Some((new, _)) = now.find(|(name, _)| self.contains(name)) else {
                continue;
            };
            if old != new {
                all.add(old, new.name());
                if !self.keeps_scenes.contains(id) {
                    in_scenes.add(old, new.name());
                }
            }
        }
        [all, in_scenes]
    }

    /// The edits for a copy of unsaved work. With what is renamed, or nobody would know it
    /// after a crash.
    pub(crate) fn copy(&self) -> InputActionSet {
        let [_, in_scenes] = self.renames();
        let mut set = self.edited.clone();
        set.renamed = self.renamed.then(&in_scenes);
        set
    }

    /// Takes over such a copy.
    pub(crate) fn restore_copy(&mut self, mut set: InputActionSet) {
        let renamed = std::mem::take(&mut set.renamed);
        let mut ids = Ids::new();
        for name in names_of(&set) {
            let was = self.saved_ids.iter().find(|(old, _)| {
                let new = match renamed.get(old) {
                    Some(new) => Selected::of_kind(old, new),
                    None => (*old).clone(),
                };
                new == name
            });
            let id = was.map(|(_, id)| *id);
            let id = id.unwrap_or_else(|| self.new_id());
            ids.insert(name, id);
        }
        self.restore((set, ids));
    }

    /// Writes the input file, and with it the closed scenes that have a name which is not
    /// there any more: all of them or none.
    pub(super) fn write(&mut self, files: &AssetFiles) -> Result<(), Box<dyn std::error::Error>> {
        let [all, in_scenes] = self.renames();
        let mut set = self.edited.clone();
        set.renamed = self.renamed.then(&all).for_set(&self.edited);
        let mut messages = Vec::new();
        if in_scenes.is_empty() {
            input_file::save(files, &set)?;
        } else {
            let registry = self.targets.registry.as_ref();
            let registry = registry.ok_or("Scene list unavailable")?;
            let root = files.folder().ok_or("The game files are packed")?;
            let mut saving = Saving::start(&root)?;
            let text = input_file::text_of(&set)?;
            let mut writes = vec![(input_file::INPUT_FILE.to_owned(), text.into_bytes())];
            // Read at this moment, for the edits of others. An open tab has edits of its own.
            let is_open = |path: &str| self.targets.open.iter().any(|it| is_same_file(it, path));
            for path in self.targets.scenes.iter().filter(|path| !is_open(path)) {
                match renamed_scene(&in_scenes, registry, files, path) {
                    Ok(Some(scene)) => {
                        messages.push(LogMessage::info(format!(
                            "Saved scene: {path} (renamed inputs)"
                        )));
                        writes.push((path.clone(), scene));
                    }
                    Ok(None) => {}
                    Err(why) => messages.push(LogMessage::warning(format!(
                        "Couldn’t rename inputs in {path}: {why}"
                    ))),
                }
            }
            if let Saved::Later(why) = saving.save(&writes)? {
                drop(saving);
                let _finished = files
                    .finish_saves()
                    .map_err(|err| format!("Could not finish saving input: {why}. {err}"))?;
            }
            // While a game runs, the save before can still wait.
            self.ready = self.ready.then(&in_scenes);
        }
        self.messages.append(&mut messages);
        self.renamed = std::mem::take(&mut set.renamed);
        // A scene still has the name of what is deleted, which undo can bring back.
        let now: Ids = names_of(&set)
            .map(|name| (name.clone(), self.id_of(&name)))
            .collect();
        self.saved_ids
            .retain(|_, id| !now.values().any(|it| it == id));
        self.saved_ids.extend(now);
        self.saved = set;
        self.targets.look_again();
        Ok(())
    }

    /// What is asked about, by the name that scenes have for it until the save.
    fn asked_about(&self) -> Option<Selected> {
        let naming = self.naming.as_ref().map(|it| &it.what);
        let now = match (&self.deleting, naming) {
            (Some(selected), _) => selected.clone(),
            (_, Some(Named::Action(name))) => Selected::Action(name.clone()),
            (_, Some(Named::Context(name))) => Selected::Context(name.clone()),
            _ => return None,
        };
        let id = self.ids.get(&now);
        let saved = id.and_then(|id| self.saved_ids.iter().find(|(_, it)| *it == id));
        Some(saved.map_or(now, |(name, _)| name.clone()))
    }
}

/// The closed scene with the new names, or `None` if it has no old one.
fn renamed_scene(
    names: &Renamed,
    registry: &ComponentRegistry,
    files: &AssetFiles,
    path: &str,
) -> Result<Option<Vec<u8>>, String> {
    let Some(file) = read(files, path)? else {
        return Ok(None);
    };
    let mut scene = SceneFile::parse(registry, file, &mut Vec::new())?;
    let mut is_changed = false;
    each_name_in(registry, &mut scene.entities, &mut |name, text| {
        if let Some(new) = names.get(&name) {
            text.clone_from(new);
            is_changed = true;
        }
    });
    Ok(is_changed.then(|| scene.to_text(registry).into_bytes()))
}

impl SettingsState {
    /// Once in each frame: what a save will need, and who has the name that is asked about or
    /// an old one. The files are only read if something may be different.
    pub fn input_users<'a>(
        &mut self,
        registry: &Arc<ComponentRegistry>,
        files: &AssetFiles,
        assets: &AssetRegistry,
        scenes: impl Iterator<Item = (&'a str, &'a str, &'a hecs::World)>,
        playing: bool,
    ) {
        let shows_page = self.shows_input();
        let page = &mut self.input;
        if !self.project_open {
            page.targets.look_again();
            if page.ids == page.saved_ids {
                return;
            }
        }
        let opened: Vec<_> = scenes.collect();
        let targets = &mut page.targets;
        targets.registry = Some(registry.clone());
        let revision = Some(assets.references_revision);
        let paths = opened.iter().map(|it| it.0);
        if targets.revision != revision || !paths.clone().eq(&targets.open) {
            targets.revision = revision;
            targets.open = paths.map(str::to_owned).collect();
            targets.scenes = assets.paths(AssetType::Scene);
            targets.look_again();
        }
        if !shows_page {
            return;
        }
        if !std::mem::replace(&mut targets.has_looked, true) {
            page.look_for_old_names(registry, files, assets, &opened);
        }
        let Some(selected) = page.asked_about() else {
            page.users = None;
            return;
        };
        if page.users.is_some() {
            return;
        }
        let mut users = InputUsers {
            rename: true,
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
            let mut entities = Vec::new();
            each_name_in_world(registry, world, |entity, _, _, name| {
                if name == selected && !entities.contains(&entity) {
                    entities.push(entity);
                }
            });
            for entity in entities {
                let name = world
                    .get::<&Name>(entity)
                    .map(|name| name.0.clone())
                    .unwrap_or_else(|_| "Unnamed entity".into());
                let label = format!("{name} in {scene}");
                let icon = HierarchyPanel::entity_icon_stem(SceneView::new(world), entity);
                users.pictures.insert(label.clone(), icon);
                users.open.push(label);
            }
        }
        users.open.sort();
        let wanted = Renamed::one(&selected, "");
        let prefabs = assets.paths(AssetType::Prefab);
        for path in page.targets.scenes.iter().chain(&prefabs) {
            if page.targets.open.contains(path) && !is_prefab(path) {
                continue;
            }
            match names_in_file(&wanted, registry, files, path) {
                Ok(found) if found.is_empty() => {}
                Ok(_) => users.other.push(path.clone()),
                Err(_) => users.unchecked.push(format!("Couldn’t check {path}")),
            }
        }
        users.other.sort();
        page.users = Some(users);
    }

    /// Whether the open scenes still have a name from before a save.
    pub fn has_input_rename(&self) -> bool {
        !self.input.ready.is_empty()
    }

    /// For the open scenes, once. What a save has renamed waits until the game stops: its
    /// world is not the scene.
    pub fn take_input_rename(&mut self, playing: bool) -> Option<InputRename> {
        let page = &mut self.input;
        if page.repair.is_some() || playing || page.ready.is_empty() {
            return page.repair.take();
        }
        page.targets.look_again();
        Some(InputRename {
            scene: None,
            names: std::mem::take(&mut page.ready),
        })
    }

    /// What the last save did to scenes that are not open.
    pub fn take_input_messages(&mut self) -> Vec<LogMessage> {
        std::mem::take(&mut self.input.messages)
    }
}

impl InputPage {
    /// The open tabs and the other files that have a name from before a rename: one that the
    /// user left, that came from elsewhere, or whose tab was closed without saving.
    fn look_for_old_names(
        &mut self,
        registry: &ComponentRegistry,
        files: &AssetFiles,
        assets: &AssetRegistry,
        opened: &[(&str, &str, &hecs::World)],
    ) {
        self.remaining.clear();
        if self.renamed.is_empty() {
            return;
        }
        let mut add = |path: &str, found: BTreeSet<Selected>| {
            for from in found {
                if let Some(to) = self.renamed.get(&from) {
                    self.remaining.push(RemainingUse {
                        to: Selected::of_kind(&from, to),
                        from,
                        path: path.to_owned(),
                    });
                }
            }
        };
        // Those that wait for the end of the game are no news.
        let waits = !self.ready.is_empty();
        for (path, _, world) in opened.iter().filter(|it| !it.0.is_empty() && !waits) {
            let mut found = BTreeSet::new();
            each_name_in_world(registry, world, |_, _, _, name| {
                found.insert(name);
            });
            add(path, found);
        }
        let prefabs = assets.paths(AssetType::Prefab);
        for path in self.targets.scenes.iter().chain(&prefabs) {
            if !self.targets.open.contains(path) {
                // One that cannot be read says so when it is opened.
                let found = names_in_file(&self.renamed, registry, files, path);
                add(path, found.unwrap_or_default());
            }
        }
    }
}

/// New names for the open scenes, in one step for each.
#[derive(Debug)]
pub struct InputRename {
    /// A repair from the warning opens and changes this scene alone.
    pub scene: Option<String>,
    pub(in crate::engine::editor) names: Renamed,
}

impl InputRename {
    pub fn command(&self, doc: &SceneDocument) -> Option<(ChangeCommand, hecs::Entity)> {
        if self.scene.as_deref().is_some_and(|path| path != doc.path) || is_prefab(doc.path) {
            return None;
        }
        let mut changes = Vec::new();
        let mut first = None;
        let mut renamed = BTreeSet::new();
        each_name_in_world(doc.registry, doc.world, |entity, key, field, old| {
            let new = self.names.get(&old).filter(|new| *new != old.name());
            let Some(new) = new else {
                return;
            };
            let Some(id) = crate::engine::ecs::hierarchy::id_of(doc.world, entity) else {
                return;
            };
            first.get_or_insert(entity);
            renamed.insert((old, new));
            changes.push(Change {
                id,
                part: Part::Component(key.clone()),
                path: vec![Step::Field(field.clone())],
                value: Some(Value::Text(new.clone())),
            });
        });
        let first = first?;
        let title = match renamed.first() {
            Some((old, new)) if renamed.len() == 1 => {
                format!("Rename input “{}” to “{new}”", old.name())
            }
            _ => format!("Rename {} inputs", renamed.len()),
        };
        Some((ChangeCommand::new(changes, title), first))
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
            names: Renamed::one(&Selected::Action("jump".into()), "spring"),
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
