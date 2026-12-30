//! Create Prefab: a file of an object and all below it, and an instance of that in its place
//! (ADR 0008, decision 8). Of an instance it is a variant (decision 11).

use std::collections::{HashMap, HashSet};

use glam::{Quat, Vec3};
use hecs::Entity;
use schema::{Data, Name, New, Value};
use uuid::Uuid;

use super::commands::{Change, ChangeCommand, Command, Edited, Part, GONE};
use super::document::SceneDocument;
use super::instances::{swap_all, swap_lists, ListEdit};
use crate::engine::assets::asset_source::{
    clean, filename_of, free_file_name, name_in_folder, AssetFiles,
};
use crate::engine::ecs::components::{EditorVisibility, Name as EntityName, Transform};
use crate::engine::ecs::hierarchy::{children_of, id_of, NotInScene};
use crate::engine::ecs::ComponentRegistry;
use crate::engine::scene::instance::{part_of, Instance};
use crate::engine::scene::links::{id_in, Link, Override, TRANSFORM};
use crate::engine::scene::prefab::new_instance;
use crate::engine::scene::scene_format::parse_id;
use crate::engine::scene::scene_serializer::serialize_subtree;
use crate::engine::scene::{EntityData, Prefab};

/// The question for the name of the file, with which it begins: a link names its prefab by
/// that, so it is hard to change later.
pub struct NewPrefab {
    /// The object that it is made of.
    pub root: Uuid,
    /// In the folder, without the extension.
    pub filename: String,
    pub just_opened: bool,
    /// Set to make it.
    pub commit: bool,
    /// Why it cannot have this name.
    pub taken: Option<&'static str>,
    /// In the content folder, with a `/` at its end.
    folder: String,
    is_variant: bool,
}

/// The path of a prefab in `folder`.
fn path_in(folder: &str, name: &str) -> String {
    clean(&format!("{folder}{name}"))
}

/// The folder of a variant of the prefab at `base`, beside that, and its name without the
/// extension.
fn variant_name(base: &str) -> (&str, String) {
    let file = base.rfind('/').map_or(0, |at| at + 1);
    let (folder, file) = base.split_at(file);
    let stem = file.strip_suffix(".prefab").unwrap_or(file);
    (folder, format!("{stem}_variant"))
}

/// The path of a variant of the prefab at `base`, beside that.
pub fn free_variant_path(base: &str, is_taken: impl Fn(&str) -> bool) -> String {
    let (folder, name) = variant_name(base);
    let is_taken = |file: &str| is_taken(&path_in(folder, file));
    path_in(folder, &free_file_name(&name, "prefab", is_taken))
}

impl NewPrefab {
    /// For `root`, by its name. An error for one of which none can be made.
    pub fn new(doc: &SceneDocument, root: Entity) -> Result<Self, String> {
        let id = check(doc, root)?;
        let base = doc.world.get::<&Instance>(root).ok();
        let base = base.map(|instance| clean(&instance.link.prefab));
        let (folder, filename) = match &base {
            Some(base) => variant_name(base),
            None => {
                let name = doc.world.get::<&EntityName>(root);
                let name = name.map_or(String::new(), |name| name.0.clone());
                ("prefabs/", filename_of(&name))
            }
        };
        Ok(Self {
            root: id,
            filename,
            just_opened: true,
            commit: false,
            taken: None,
            folder: folder.into(),
            is_variant: base.is_some(),
        })
    }

    /// With a number after the name if that is taken.
    pub fn with_free_name(mut self, is_taken: impl Fn(&str) -> bool) -> Self {
        let is_taken = |file: &str| is_taken(&path_in(&self.folder, file));
        let file = free_file_name(&self.filename, "prefab", is_taken);
        self.filename = file.trim_end_matches(".prefab").into();
        self
    }

    /// Of an instance it is a variant.
    pub fn title(&self) -> &'static str {
        match self.is_variant {
            true => "Create Prefab Variant",
            false => "Create Prefab",
        }
    }

    pub fn prompt(&self) -> String {
        format!("Filename (saved to content/{}<name>.prefab):", self.folder)
    }

    /// Its path in the content folder. `None` while the name is blank, or leads elsewhere.
    pub fn path(&self) -> Option<String> {
        let name = name_in_folder(&self.filename)?;
        Some(path_in(&self.folder, &format!("{name}.prefab")))
    }
}

/// A prefab that is an instance of the one at `base` and has nothing of its own yet.
/// `messages` gets what the user should know.
pub fn variant_of(
    registry: &ComponentRegistry,
    files: &AssetFiles,
    base: &str,
    messages: &mut Vec<String>,
) -> Result<Prefab, String> {
    let none = &HashSet::new();
    let (mut root, _) = new_instance(registry, files, base, none, Vec3::ZERO, messages)?;
    if let Some(link) = &mut root.link {
        link.position = None;
    }
    Ok(Prefab {
        name: root.name.clone(),
        description: String::new(),
        entities: vec![root],
    })
}

/// The id of `root`, or why no prefab can be made of it.
fn check(doc: &SceneDocument, root: Entity) -> Result<Uuid, String> {
    if doc.prefab_root() == Some(root) {
        return Err("it is the root entity of a prefab already".into());
    }
    if part_of(doc.world, root).is_some_and(|(its, _)| its != root) {
        return Err("it is a part of a prefab: open that prefab, and create it there".into());
    }
    let instance = doc.world.get::<&Instance>(root).ok();
    if instance.is_some_and(|instance| instance.base.is_none()) {
        return Err("its prefab is missing".into());
    }
    id_of(doc.world, root).ok_or(GONE.into())
}

/// What the file at `path` is to have for `root`, and what puts an instance of it there once
/// the file is written. What names an object outside `root` names nobody in the file, and is a
/// change of the instance.
pub fn make_prefab(
    doc: &SceneDocument,
    root: Entity,
    path: &str,
) -> Result<(Prefab, MakePrefabCommand), String> {
    let id = check(doc, root)?;
    let mut entities = serialize_subtree(doc.registry, doc.world, root);

    // The ids that all of it has here, and those that it has as an instance.
    let mut ids = HashMap::new();
    for entity in &entities {
        let Some(own) = entity.id() else { continue };
        let at = if own == id { vec![] } else { vec![own] };
        for (part, inside) in entity.link.iter().flat_map(|link| &link.ids) {
            ids.insert(*part, id_in(id, &[&at[..], inside].concat()));
        }
        ids.insert(own, id_in(id, &at));
    }

    let mut link = Link {
        prefab: path.into(),
        overrides: kept_overrides(doc, &entities, id, &ids),
        ..Link::default()
    };
    let first = entities.first_mut().ok_or(GONE)?;
    if let Ok(place) = doc.world.get::<&Transform>(root) {
        (link.position, link.rotation) = (Some(place.position), Some(place.rotation));
    }
    let mut new = EntityData::new(&*first.name).with_id(id);
    new.link = Some(link);
    new.parent = first.parent.take();
    if let Some(link) = &mut first.link {
        (link.position, link.rotation) = (None, None);
    }
    if let Some(place) = first.component_mut(TRANSFORM) {
        place.set("position", Vec3::ZERO.to_value());
        place.set("rotation", Quat::IDENTITY.to_value());
    }
    for entity in &mut entities {
        entity.each_id(doc.registry, &mut |it| {
            if parse_id(it).is_some_and(|it| !ids.contains_key(&it)) {
                it.clear();
            }
        });
    }

    let (mut references, mut kept) = (Vec::new(), Vec::new());
    let mut all = doc.world.query::<()>().without::<&NotInScene>();
    for (entity, ()) in all.iter() {
        let Some(own) = id_of(doc.world, entity) else {
            continue;
        };
        for (key, old, new) in with_other_ids(doc.registry, doc, entity, &ids) {
            match ids.get(&own) {
                None => references.extend(changes(own, &key, &old, &new)),
                Some(part) if names_others(doc.registry, &key, &old, &ids) => {
                    kept.push((*part, key, new));
                }
                Some(_) => {}
            }
        }
    }
    let command = MakePrefabCommand {
        root: id,
        other: vec![new],
        references: ChangeCommand::new(references, ""),
        unseen: unseen_references(doc, &ids),
        kept,
        ids,
        description: format!("Create Prefab {}", entities[0].name),
    };
    let prefab = Prefab {
        name: entities[0].name.clone(),
        description: String::new(),
        entities,
    };
    Ok((prefab, command))
}

/// Whether nothing in the scene has the value of `it` now: its part is gone, or the prefab has
/// no place for it. `ids`: of all that is there.
fn is_unseen(instance: &Instance, it: &Override, ids: &HashSet<Uuid>) -> bool {
    let part = instance.base.as_ref().and_then(|base| base.part(&it.at));
    let is_there = part.and_then(EntityData::id);
    !is_there.is_some_and(|id| ids.contains(&id)) || instance.unused().contains(&it)
}

/// `it` with the ids that `ids` has for what its value names, and whether that names something
/// else, too.
fn renamed(
    registry: &ComponentRegistry,
    it: &Override,
    ids: &HashMap<Uuid, Uuid>,
) -> (Override, bool) {
    let mut link = Link {
        overrides: vec![it.clone()],
        ..Link::default()
    };
    let mut names_others = false;
    link.entities(registry, &mut |it| {
        let Some(id) = parse_id(it) else { return };
        match ids.get(&id) {
            Some(id) => *it = id.to_string(),
            None => names_others = true,
        }
    });
    let new = link.overrides.pop();
    (new.unwrap_or_else(|| it.clone()), names_others)
}

/// The overrides of the instances in `entities` that name something elsewhere, which the file
/// cannot, and that no component has now: as those of the new instance.
fn kept_overrides(
    doc: &SceneDocument,
    entities: &[EntityData],
    root: Uuid,
    ids: &HashMap<Uuid, Uuid>,
) -> Vec<Override> {
    let there = doc.ids();
    let mut kept = Vec::new();
    for (own, link) in entities
        .iter()
        .filter_map(|it| Some((it.id()?, it.link.as_ref()?)))
    {
        let entity = doc.find(own);
        let instance = entity.and_then(|it| doc.world.get::<&Instance>(it).ok());
        let unseen = link.overrides.iter().filter(|it| {
            let instance = instance.as_ref();
            instance.is_none_or(|instance| is_unseen(instance, it, &there))
        });
        for it in unseen {
            let (mut new, names_others) = renamed(doc.registry, it, ids);
            if names_others {
                if own != root {
                    new.at.insert(0, own);
                }
                kept.push(new);
            }
        }
    }
    kept
}

/// Has the overrides of other instances name what `ids` has for something in it, where no
/// component has their value now.
fn unseen_references(doc: &SceneDocument, ids: &HashMap<Uuid, Uuid>) -> Vec<ListEdit> {
    let there = doc.ids();
    let mut all = Vec::new();
    for (entity, instance) in doc.world.query::<&Instance>().iter() {
        let own = id_of(doc.world, entity).filter(|own| !ids.contains_key(own));
        let Some(own) = own else { continue };
        let old = &instance.link.overrides;
        let new = old.iter().map(|it| {
            let new = renamed(doc.registry, it, ids).0;
            match new != *it && is_unseen(instance, it, &there) {
                true => new,
                false => it.clone(),
            }
        });
        let edit = ListEdit::back(own, &new.collect::<Vec<_>>(), old);
        if !edit.did_nothing() {
            all.push(edit);
        }
    }
    all
}

/// The components of `entity` that name another one, as they are and with the ids that
/// `ids` has for these.
fn with_other_ids(
    registry: &ComponentRegistry,
    doc: &SceneDocument,
    entity: Entity,
    ids: &HashMap<Uuid, Uuid>,
) -> Vec<(Name, Value, Value)> {
    let components = registry.iter().filter_map(|component| {
        let old = component.read(doc.world, entity)?;
        let mut new = old.clone();
        let mut names_some = false;
        component.ty.entities(&mut new, &mut |it| {
            let Some(id) = parse_id(it) else { return };
            names_some = true;
            if let Some(id) = ids.get(&id) {
                *it = id.to_string();
            }
        });
        names_some.then(|| (component.ty.key.clone(), old, new))
    });
    components.collect()
}

fn names_others(
    registry: &ComponentRegistry,
    key: &str,
    value: &Value,
    ids: &HashMap<Uuid, Uuid>,
) -> bool {
    let mut found = false;
    if let Some(component) = registry.get(key) {
        component.ty.entities(&mut value.clone(), &mut |it| {
            found |= parse_id(it).is_some_and(|it| !ids.contains_key(&it));
        });
    }
    found
}

/// What makes the component `old` of an object to `new`.
fn changes(id: Uuid, key: &Name, old: &Value, new: &Value) -> Vec<Change> {
    let change = |put: schema::Put| {
        let value = match put.new {
            New::Nothing => None,
            New::Value { value, .. } => Some(value),
            New::Moved { .. } => return None,
        };
        Some(Change {
            id,
            part: Part::Component(key.clone()),
            path: put.path,
            value,
        })
    };
    old.changes_to(new).into_iter().filter_map(change).collect()
}

/// Puts an instance of a new prefab in the place of what that was made of. The file stays
/// when this is undone.
pub struct MakePrefabCommand {
    root: Uuid,
    /// What `root` and all below it is next.
    other: Vec<EntityData>,
    /// Of what is elsewhere in the scene and names something below it, which gets other ids.
    references: ChangeCommand,
    /// The same in overrides that no component has now.
    unseen: Vec<ListEdit>,
    /// Components of the instance that name something elsewhere, which its file cannot.
    /// Later on `other` has them.
    kept: Vec<(Uuid, Name, Value)>,
    /// The ids that all of it has now, and those that it has next.
    ids: HashMap<Uuid, Uuid>,
    description: String,
}

impl MakePrefabCommand {
    /// Has the new instance name what it named.
    fn name_outside(&self, doc: &mut SceneDocument) -> Result<(), String> {
        let mut all = Vec::new();
        for (id, key, wanted) in &self.kept {
            let entity = doc.find(*id).ok_or(GONE)?;
            let now = Edited::read(doc, entity, &Part::Component(key.clone()));
            let now = now.value().ok_or(GONE)?;
            all.extend(changes(*id, key, now, wanted));
        }
        ChangeCommand::new(all, "").apply(doc).map(|_| ())
    }

    fn swap(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        // What the user has hidden is in no file.
        let mut hidden = Vec::new();
        let mut open: Vec<_> = doc.find(self.root).into_iter().collect();
        while let Some(entity) = open.pop() {
            open.extend(children_of(doc.world, entity));
            let shown = doc.world.get::<&EditorVisibility>(entity).ok();
            let id = id_of(doc.world, entity).and_then(|id| self.ids.get(&id));
            hidden.extend(shown.zip(id).map(|(shown, id)| (*id, *shown)));
        }
        swap_lists(doc, &mut self.unseen)?;
        let done = swap_all(doc, self.root, &mut self.other);
        if done.is_err() {
            swap_lists(doc, &mut self.unseen)?;
            return done;
        }
        for (id, shown) in hidden {
            if let Some(entity) = doc.find(id) {
                // Not undone: the ids are other ones, and the rest is as it was.
                let _ = doc.world.insert_one(entity, shown);
            }
        }
        let ids = std::mem::take(&mut self.ids).into_iter();
        self.ids = ids.map(|(now, next)| (next, now)).collect();
        done
    }
}

impl Command for MakePrefabCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.references.apply(doc)?;
        let mut done = self.swap(doc);
        if done.is_ok() && !self.kept.is_empty() {
            if let Err(why) = self.name_outside(doc) {
                self.swap(doc)?;
                done = Err(why);
            } else {
                self.kept.clear();
            }
        }
        if done.is_err() {
            self.references.revert(doc)?;
        }
        done
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        let done = self.swap(doc)?;
        self.references.revert(doc)?;
        Ok(done)
    }

    fn did_all(&self) -> bool {
        self.references.did_all()
    }

    fn description(&self) -> &str {
        &self.description
    }
}
