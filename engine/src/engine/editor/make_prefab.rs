//! Create Prefab: a file of an object and all below it, and an instance of that in its place
//! (ADR 0008, decision 12). Of an instance it is a variant.

use std::collections::{HashMap, HashSet};

use glam::{Quat, Vec3};
use hecs::Entity;
use schema::{Data, Name, New, Value};
use uuid::Uuid;

use super::commands::{Change, ChangeCommand, Command, Edited, Part, GONE};
use super::document::SceneDocument;
use super::instances::swap_all;
use super::scene_tab::{filename_of, name_in_folder};
use crate::engine::assets::asset_source::{clean, free_file_name, AssetFiles};
use crate::engine::ecs::components::Transform;
use crate::engine::ecs::hierarchy::{id_of, NotInScene};
use crate::engine::ecs::ComponentRegistry;
use crate::engine::scene::instance::{part_of, Instance};
use crate::engine::scene::links::{id_in, Link, TRANSFORM};
use crate::engine::scene::prefab::new_instance;
use crate::engine::scene::scene_format::parse_id;
use crate::engine::scene::scene_serializer::serialize_subtree;
use crate::engine::scene::{EntityData, Prefab};

/// The question for the name of the file, with which it begins: a link names its prefab by
/// that, so it is hard to change later.
pub struct NewPrefab {
    /// The object that it is made of.
    pub root: Uuid,
    /// Below `content/prefabs/`, without the extension.
    pub filename: String,
    pub just_opened: bool,
    /// Set to make it.
    pub commit: bool,
    /// There is a file with this name.
    pub is_taken: bool,
    is_variant: bool,
}

impl NewPrefab {
    /// For `root` with a name that is free. An error for one of which none can be made.
    pub fn new(doc: &SceneDocument, root: Entity) -> Result<Self, String> {
        let path = "prefabs/new.prefab";
        make_prefab(doc, root, path)?;
        let name = doc.world.get::<&crate::engine::ecs::Name>(root);
        let mut name = name.map_or(String::new(), |name| filename_of(&name.0));
        let is_variant = doc.world.satisfies::<&Instance>(root).unwrap_or(false);
        if is_variant {
            name += "_variant";
        }
        let is_there = |file: &str| doc.files.exists(&format!("prefabs/{file}"));
        let free = free_file_name(&name, "prefab", is_there);
        Ok(Self {
            root: id_of(doc.world, root).ok_or(GONE)?,
            filename: free.trim_end_matches(".prefab").into(),
            just_opened: true,
            commit: false,
            is_taken: false,
            is_variant,
        })
    }

    /// Of an instance it is a variant.
    pub fn title(&self) -> &'static str {
        match self.is_variant {
            true => "Create Prefab Variant",
            false => "Create Prefab",
        }
    }

    /// Its path in the content folder. `None` while the name is blank, or leads elsewhere.
    pub fn path(&self) -> Option<String> {
        let name = name_in_folder(&self.filename)?;
        Some(clean(&format!("prefabs/{name}.prefab")))
    }
}

/// A prefab that is an instance of the one at `base` and has nothing of its own yet.
pub fn variant_of(
    registry: &ComponentRegistry,
    files: &AssetFiles,
    base: &str,
) -> Result<Prefab, String> {
    let (none, messages) = (&HashSet::new(), &mut Vec::new());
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

/// What the file at `path` is to have for `root`, and what puts an instance of it there once
/// the file is written. What names an object outside `root` names nobody in the file, and is a
/// change of the instance.
pub fn make_prefab(
    doc: &SceneDocument,
    root: Entity,
    path: &str,
) -> Result<(Prefab, MakePrefabCommand), String> {
    if doc.prefab_root() == Some(root) {
        return Err("it is the root entity of a prefab already".into());
    }
    if part_of(doc.world, root).is_some_and(|(its, _)| its != root) {
        return Err("it is a part of a prefab, and is taken out of it in the tab of that".into());
    }
    let instance = doc.world.get::<&Instance>(root).ok();
    if instance.is_some_and(|instance| instance.base.is_none()) {
        return Err("its prefab is missing".into());
    }
    let id = id_of(doc.world, root).ok_or(GONE)?;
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

    let first = entities.first_mut().ok_or(GONE)?;
    let mut link = Link {
        prefab: path.into(),
        ..Link::default()
    };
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

    let (mut others, mut outside) = (Vec::new(), Vec::new());
    let mut all = doc.world.query::<()>().without::<&NotInScene>();
    for (entity, ()) in all.iter() {
        let Some(own) = id_of(doc.world, entity) else {
            continue;
        };
        for (key, old, new) in with_other_ids(doc.registry, doc, entity, &ids) {
            match ids.get(&own) {
                None => others.extend(changes(own, &key, &old, &new)),
                Some(part) if names_others(doc.registry, &key, &old, &ids) => {
                    outside.push((*part, key, new));
                }
                Some(_) => {}
            }
        }
    }
    let command = MakePrefabCommand {
        root: id,
        other: vec![new],
        others: ChangeCommand::new(others, ""),
        outside,
        description: format!("Create Prefab {}", entities[0].name),
    };
    let prefab = Prefab {
        name: entities[0].name.clone(),
        description: String::new(),
        entities,
    };
    Ok((prefab, command))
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
    others: ChangeCommand,
    /// Components of the instance that name something elsewhere, which its file cannot.
    /// Later on `other` has them.
    outside: Vec<(Uuid, Name, Value)>,
    description: String,
}

impl MakePrefabCommand {
    /// Has the new instance name what it named.
    fn name_outside(&self, doc: &mut SceneDocument) -> Result<(), String> {
        let mut all = Vec::new();
        for (id, key, wanted) in &self.outside {
            let entity = doc.find(*id).ok_or(GONE)?;
            let now = Edited::read(doc, entity, &Part::Component(key.clone()));
            let now = now.value().ok_or(GONE)?;
            all.extend(changes(*id, key, now, wanted));
        }
        ChangeCommand::new(all, "").apply(doc).map(|_| ())
    }
}

impl Command for MakePrefabCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.others.apply(doc)?;
        let mut done = swap_all(doc, self.root, &mut self.other);
        if done.is_ok() && !self.outside.is_empty() {
            if let Err(why) = self.name_outside(doc) {
                swap_all(doc, self.root, &mut self.other)?;
                done = Err(why);
            } else {
                self.outside.clear();
            }
        }
        if done.is_err() {
            self.others.revert(doc)?;
        }
        done
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        let done = swap_all(doc, self.root, &mut self.other)?;
        self.others.revert(doc)?;
        Ok(done)
    }

    fn did_all(&self) -> bool {
        self.others.did_all()
    }

    fn description(&self) -> &str {
        &self.description
    }
}
