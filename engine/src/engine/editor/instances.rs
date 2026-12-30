//! Editing the instances of prefabs: what an edit does to their overrides (ADR 0008,
//! decisions 10 and 13).

use std::collections::{HashMap, HashSet};
use std::io;

use hecs::Entity;
use schema::{New, Step, Value};
use uuid::Uuid;

use super::commands::{
    check_ids, find_all, put_all, put_back, remove_all, serialize_all, take_out, Command, Edited,
    Part as EditedPart, Subtree, GONE, ID_IS_TAKEN,
};
use super::document::{children_of, id_of, SceneDocument};
use super::play_mode::Selected;
use super::selection::Selection;
use crate::engine::ecs::components::EditorVisibility;
use crate::engine::ecs::hierarchy::{set_parent, Children};
use crate::engine::ecs::KeptData;
use crate::engine::scene::instance::{part_of, unlinked, without_case, Instance};
use crate::engine::scene::links::{content_hash, is_of_the_place, Change, Override, Part};
use crate::engine::scene::scene_format::parse_id;
use crate::engine::scene::scene_serializer::spawn_subtrees;
use crate::engine::scene::EntityData;

/// What an override is of.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub at: Vec<Uuid>,
    pub part: Part,
    pub path: Vec<Step>,
}

impl Target {
    pub fn of(it: &Override) -> Self {
        Self {
            at: it.at.clone(),
            part: it.part.clone(),
            path: it.path.clone(),
        }
    }

    fn is_of(&self, it: &Override) -> bool {
        it.has_target(&self.at, &self.part, &self.path)
    }

    fn find(&self, list: &[Override]) -> Option<usize> {
        list.iter().position(|it| self.is_of(it))
    }
}

/// An override and its place in the list, or that there is none.
type State = Option<(usize, Override)>;

/// Changes the list of overrides of one instance. Once that is done, the way back.
#[derive(Debug)]
pub(super) struct ListEdit {
    root: Uuid,
    /// One after another.
    entries: Vec<(Target, State)>,
    /// What the scene has added below the parts that it takes out: they go with them.
    added: Vec<Subtree>,
    /// Whether these are out of the scene.
    is_out: bool,
}

impl ListEdit {
    fn new(root: Uuid, entries: Vec<(Target, State)>) -> Self {
        Self {
            root,
            entries,
            added: Vec::new(),
            is_out: false,
        }
    }

    /// What makes `new` to `old` again.
    pub fn back(root: Uuid, old: &[Override], new: &[Override]) -> Self {
        let came = new.iter().map(Target::of);
        let came = came.filter(|target| target.find(old).is_none());
        let changed = old.iter().enumerate().filter(|(_, it)| !new.contains(it));
        let changed = changed.map(|(at, it)| (Target::of(it), Some((at, it.clone()))));
        let entries = came.map(|target| (target, None)).chain(changed);
        Self::new(root, entries.collect())
    }

    pub fn did_nothing(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether it is of the same instance.
    pub fn is_same_as(&self, other: &Self) -> bool {
        self.root == other.root
    }

    /// Whether it can be done.
    pub fn check(&self, doc: &SceneDocument) -> Result<Entity, String> {
        let root = doc.find(self.root).ok_or(GONE)?;
        match doc.world.satisfies::<&Instance>(root) {
            Ok(true) => Ok(root),
            _ => Err("the object is no instance of a prefab any more".into()),
        }
    }

    /// Changes the list, and the world where that has the part. Returns whether all had a
    /// place. An error has changed nothing.
    pub fn swap(&mut self, doc: &mut SceneDocument) -> Result<bool, String> {
        let root = self.check(doc)?;
        let is_removal =
            |(target, state): &(Target, State)| target.part == Part::Entity && state.is_some();
        if self.entries.iter().any(is_removal) {
            let mut added = self.added_below(doc, root);
            take_out(doc, &mut added)?;
            (self.added, self.is_out) = (added, true);
            return self.turn(doc, root);
        }
        let did_all = self.turn(doc, root)?;
        if std::mem::take(&mut self.is_out) {
            if let Err(error) = put_back(doc, &self.added) {
                self.is_out = true;
                self.turn(doc, root)?;
                return Err(error);
            }
        }
        Ok(did_all)
    }

    /// What there is below the parts by now, which the prefab may have in other places than
    /// the last time, and what was there then.
    fn added_below(&self, doc: &SceneDocument, root: Entity) -> Vec<Subtree> {
        let mut added: HashSet<Uuid> = self.added.iter().map(|it| it.id).collect();
        if let Ok(instance) = doc.world.get::<&Instance>(root) {
            let there = parts_there(doc, &instance, root);
            for (target, _) in &self.entries {
                let part = (instance.base.as_ref()).and_then(|base| base.part(&target.at));
                let part = part.and_then(|part| there.get(&part.id()?));
                let mut open: Vec<Entity> = part.copied().into_iter().collect();
                while let Some(part) = open.pop() {
                    for child in children_of(doc.world, part) {
                        match id_of(doc.world, child) {
                            Some(id) if !there.contains_key(&id) => _ = added.insert(id),
                            _ => open.push(child),
                        }
                    }
                }
            }
        }
        if added.is_empty() {
            return Vec::new();
        }
        let is_one = |entity| id_of(doc.world, entity).is_some_and(|id| added.contains(&id));
        let found = doc.topmost(is_one).into_iter();
        found
            .filter_map(|entity| id_of(doc.world, entity).map(Subtree::of))
            .collect()
    }

    fn turn(&mut self, doc: &mut SceneDocument, root: Entity) -> Result<bool, String> {
        let Ok(instance) = doc.world.get::<&Instance>(root) else {
            return Err(GONE.into());
        };
        let mut list = instance.link.overrides.clone();
        let mut back = Vec::new();
        for (target, state) in &self.entries {
            let old = target.find(&list).map(|at| (at, list.remove(at)));
            if let Some((at, it)) = state {
                list.insert((*at).min(list.len()), it.clone());
            }
            back.push((target.clone(), old));
        }
        back.reverse();
        let mut there = parts_there(doc, &instance, root);
        let base = instance.base.as_ref().map(|base| {
            let targets = back.iter().filter_map(|(target, _): &(Target, State)| {
                Some((target.clone(), base.part(&target.at)?.id()?))
            });
            (base.with(&list), targets.collect::<Vec<_>>())
        });
        drop(instance);

        let mut did_all = true;
        if let Some((parts, targets)) = base {
            let wanted: HashMap<Uuid, &EntityData> =
                parts.iter().filter_map(|it| Some((it.id()?, it))).collect();
            let comes = |(target, id): &(Target, Uuid)| {
                target.part == Part::Entity && wanted.contains_key(id) && !there.contains_key(id)
            };
            if targets.iter().any(comes) {
                let ids = doc.ids();
                let mut new = wanted.keys().filter(|id| !there.contains_key(id));
                if new.any(|id| ids.contains(id)) {
                    return Err(ID_IS_TAKEN.into());
                }
            }
            // The whole before what is in it.
            let longest = targets.iter().map(|(it, _)| it.path.len()).max();
            for length in 0..=longest.unwrap_or(0) {
                for (target, id) in targets.iter().filter(|(it, _)| it.path.len() == length) {
                    let entity = there.get(id).copied();
                    match (wanted.get(id), entity) {
                        (None, Some(entity)) if target.part == Part::Entity => {
                            doc.remove(entity);
                            there.retain(|_, entity| doc.world.contains(*entity));
                        }
                        (Some(_), None) if target.part == Part::Entity => {
                            bring_back(doc, &parts, *id, &mut there);
                        }
                        (Some(wanted), Some(entity)) => {
                            did_all &= write(doc, entity, target, wanted);
                        }
                        _ => {}
                    }
                }
            }
        }
        if let Ok(mut instance) = doc.world.get::<&mut Instance>(root) {
            instance.link.overrides = list;
        }
        self.entries = back;
        Ok(did_all)
    }

    /// `later` was done after this one, and is undone together with it.
    pub fn take_in(&mut self, later: Self, doc: &SceneDocument) {
        let older = std::mem::take(&mut self.entries);
        let is_older = |target: &Target| older.iter().any(|(it, _)| it == target);
        let mut entries = later.entries;
        entries.retain(|(target, _)| !is_older(target));
        entries.extend(older);
        // Without what one step did and another one took back.
        let root = doc.find(self.root);
        let instance = root.and_then(|root| doc.world.get::<&mut Instance>(root).ok());
        if let Some(mut instance) = instance {
            let list = &mut instance.link.overrides;
            entries.retain(|(target, old)| {
                let now = target.find(list);
                if now.map(|at| &list[at]) != old.as_ref().map(|(_, it)| it) {
                    return true;
                }
                if let (Some(now), Some((at, _))) = (now, old) {
                    let it = list.remove(now);
                    list.insert((*at).min(list.len()), it);
                }
                false
            });
        }
        self.entries = entries;
    }
}

/// Gives the place that `target` names the value that `wanted` has there.
fn write(doc: &mut SceneDocument, entity: Entity, target: &Target, wanted: &EntityData) -> bool {
    let path = without_case(&target.path).to_vec();
    let (part, value) = match &target.part {
        Part::Name => (EditedPart::Name, Some(Value::Text(wanted.name.clone()))),
        Part::Component(key) => {
            let whole = wanted.component(key);
            let component = doc.registry.get(key);
            let is_known = component
                .zip(whole)
                .is_some_and(|(component, whole)| component.unknown_in(whole).is_some());
            if !is_known {
                // It goes, or this build cannot make it, but keeps it.
                let Value::Struct(mut kept) = KeptData::components_of(doc.world, entity) else {
                    return false;
                };
                if let Some(component) = component {
                    component.remove(doc.world, entity);
                }
                kept.retain(|(other, _)| other != key);
                kept.extend(whole.map(|whole| (key.clone(), whole.clone())));
                KeptData::set_components(doc.world, entity, kept);
                return true;
            }
            let value = whole.and_then(|whole| whole.at(&path)).cloned();
            (EditedPart::Component(key.clone()), value)
        }
        Part::Entity => return true,
    };
    let mut edited = Edited::read(doc, entity, &part);
    if value.is_none() && !edited.has(&path) {
        return true;
    }
    let before = Vec::new();
    let new = value.map_or(New::Nothing, |value| New::Value { value, before });
    let done = edited.put(&path, new).is_ok() && edited.check(doc).is_ok();
    if done {
        edited.write(doc);
    }
    done
}

/// The parts of the instance that are in the world.
fn parts_there(doc: &SceneDocument, instance: &Instance, root: Entity) -> HashMap<Uuid, Entity> {
    let base = instance.base.as_ref();
    let found = base.map(|base| base.entities(doc.world, root));
    let found = found.into_iter().flatten();
    found
        .filter_map(|(_, entity)| Some((id_of(doc.world, entity)?, entity)))
        .collect()
}

/// Makes the part with this id again, and what is below it.
fn bring_back(
    doc: &mut SceneDocument,
    parts: &[EntityData],
    id: Uuid,
    there: &mut HashMap<Uuid, Entity>,
) {
    let parent_of = |part: &EntityData| parse_id(part.parent.as_ref()?.guid.as_deref()?);
    let mut wanted = HashSet::from([id]);
    let below: Vec<EntityData> = parts
        .iter()
        .filter(|part| {
            let is_below = parent_of(part).is_some_and(|parent| wanted.contains(&parent));
            let own = part.id();
            (is_below || own == Some(id)) && {
                wanted.extend(own);
                true
            }
        })
        .cloned()
        .collect();
    let parent = below.first().and_then(parent_of);
    let Some(parent_entity) = parent.and_then(|parent| there.get(&parent).copied()) else {
        return;
    };
    let (Some(entity), new) = spawn_subtrees(doc.registry, doc.world, &below) else {
        return;
    };
    there.extend(new);
    // The prefab's own children stand in its order, before the others.
    let siblings = parts.iter().filter(|part| parent_of(part) == parent);
    let before: HashSet<Uuid> = siblings
        .map_while(|part| part.id().filter(|own| *own != id))
        .collect();
    set_parent(doc.world, entity, parent_entity);
    let children = children_of(doc.world, parent_entity);
    let is_before = |it: &&Entity| id_of(doc.world, **it).is_some_and(|it| before.contains(&it));
    let index = children.iter().filter(is_before).count();
    if let Ok(mut children) = doc.world.get::<&mut Children>(parent_entity) {
        children.move_to_index(entity, index);
    }
}

/// Takes in what was written past the commands, as an override of the instance with this
/// root, so that an edit after it does not count as the one that made it.
pub(super) fn note_all(doc: &mut SceneDocument, root: Entity) {
    let found = {
        let Ok(instance) = doc.world.get::<&Instance>(root) else {
            return;
        };
        instance.compare(doc.registry, doc.world, root)
    };
    if let Ok(mut instance) = doc.world.get::<&mut Instance>(root) {
        instance.link.overrides = found;
    }
}

/// An edit of parts of instances: what is named, and the lists before it.
pub(super) struct PartEdits {
    /// The entity, the root of its instance, and where it is in that. Only those with
    /// something named.
    parts: Vec<(Entity, Entity, Vec<Uuid>)>,
    named: Vec<(usize, Part, Vec<Step>)>,
}

impl PartEdits {
    /// `changes`: what an edit is to change, with the entities.
    pub fn begin<'a>(
        doc: &mut SceneDocument,
        changes: impl Iterator<Item = (Entity, &'a EditedPart, &'a [Step], bool)>,
    ) -> Result<Self, String> {
        let mut edits = Self {
            parts: Vec::new(),
            named: Vec::new(),
        };
        for (entity, part, path, is_removed) in changes {
            let known = edits.parts.iter().position(|(it, ..)| *it == entity);
            let (root, at) = match known.map(|place| &edits.parts[place]) {
                Some((_, root, at)) => (*root, at.clone()),
                None => match part_of(doc.world, entity) {
                    Some(part) => part,
                    None => continue,
                },
            };
            let (part, path) = match (part, path) {
                (EditedPart::Name, _) => (Part::Name, Vec::new()),
                (EditedPart::Component(key), path) => (Part::Component(key.clone()), path.to_vec()),
                (EditedPart::Kept, [Step::Field(key), ..]) => {
                    (Part::Component(key.clone()), Vec::new())
                }
                (EditedPart::Kept, _) => continue,
            };
            if at.is_empty() && is_of_the_place(&part, &path) {
                if is_removed {
                    return Err("an instance of a prefab always has a place".into());
                }
                continue;
            }
            let base = doc.world.get::<&Instance>(root);
            if base.is_ok_and(|it| it.base.is_none()) {
                return Err("its prefab is missing, so nobody knows what is different".into());
            }
            let place = known.unwrap_or_else(|| {
                edits.parts.push((entity, root, at));
                edits.parts.len() - 1
            });
            edits.named.push((place, part, path));
        }
        // What was written past the commands is not of this edit.
        for (entity, root, at) in &edits.parts {
            compare_part(doc, *entity, *root, at, |_, _| {});
        }
        Ok(edits)
    }

    /// Whether what a command does there is the instance's own, and no override.
    pub fn is_own(&self, entity: Entity, part: &EditedPart, path: &[Step]) -> bool {
        let known = self.parts.iter().find(|(it, ..)| *it == entity);
        let Some((_, _, at)) = known else {
            return true;
        };
        let part = match part {
            EditedPart::Name => Part::Name,
            EditedPart::Component(key) => Part::Component(key.clone()),
            EditedPart::Kept => return false,
        };
        at.is_empty() && is_of_the_place(&part, path)
    }

    /// Finds what the edit did to the lists, and gives the ways back.
    pub fn end(self, doc: &mut SceneDocument) -> Vec<ListEdit> {
        let mut before: Vec<(Entity, Vec<Override>)> = Vec::new();
        for (place, (entity, root, at)) in self.parts.iter().enumerate() {
            if !before.iter().any(|(it, _)| it == root) {
                if let Ok(instance) = doc.world.get::<&Instance>(*root) {
                    before.push((*root, instance.link.overrides.clone()));
                }
            }
            let named = self.named.iter().filter(|(it, ..)| *it == place);
            compare_part(doc, *entity, *root, at, |instance, list| {
                for (_, part, path) in named {
                    instance.settle(at, part, path, list);
                }
            });
        }
        let back = |(root, old): (Entity, Vec<Override>)| {
            let instance = doc.world.get::<&Instance>(root).ok()?;
            let id = id_of(doc.world, root)?;
            Some(ListEdit::back(id, &old, &instance.link.overrides))
        };
        let edits = before.into_iter().filter_map(back);
        edits.filter(|edit| !edit.did_nothing()).collect()
    }
}

/// Has the list of the instance say what its part `entity` is by now, after `then`.
fn compare_part(
    doc: &mut SceneDocument,
    entity: Entity,
    root: Entity,
    at: &[Uuid],
    then: impl FnOnce(&Instance, &mut Vec<Override>),
) {
    let found = {
        let Ok(instance) = doc.world.get::<&Instance>(root) else {
            return;
        };
        let mut list = instance.compare_part(doc.registry, doc.world, entity, at);
        then(&instance, &mut list);
        list
    };
    if let Ok(mut instance) = doc.world.get::<&mut Instance>(root) {
        instance.link.overrides = found;
    }
}

/// Takes parts out of instances: an override each.
pub(super) fn without_parts(
    doc: &SceneDocument,
    parts: impl Iterator<Item = (Entity, Vec<Uuid>)>,
) -> Vec<ListEdit> {
    let mut edits: Vec<ListEdit> = Vec::new();
    for (root, at) in parts {
        let Some(root) = id_of(doc.world, root) else {
            continue;
        };
        let target = Target {
            at: at.clone(),
            part: Part::Entity,
            path: Vec::new(),
        };
        let gone = Override {
            at,
            part: Part::Entity,
            path: Vec::new(),
            change: Change::Remove,
        };
        let entry = (target, Some((usize::MAX, gone)));
        match edits.iter_mut().find(|edit| edit.root == root) {
            Some(edit) => edit.entries.push(entry),
            None => edits.push(ListEdit::new(root, vec![entry])),
        }
    }
    edits
}

/// Takes overrides of an instance back: what they were of is as the prefab has it.
pub struct RevertCommand {
    edit: ListEdit,
    is_first: bool,
    did_all: bool,
}

impl RevertCommand {
    /// `root`: the id of the instance.
    pub fn new(root: Uuid, targets: Vec<Target>) -> Self {
        let entries = targets.into_iter().map(|target| (target, None));
        Self {
            edit: ListEdit::new(root, entries.collect()),
            is_first: true,
            did_all: true,
        }
    }
}

impl Command for RevertCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        let root = self.edit.check(doc)?;
        if std::mem::take(&mut self.is_first) {
            note_all(doc, root);
            if let Ok(instance) = doc.world.get::<&Instance>(root) {
                let list = &instance.link.overrides;
                let entries = &mut self.edit.entries;
                entries.retain(|(target, _)| target.find(list).is_some());
            }
        }
        self.did_all = self.edit.swap(doc)?;
        Ok(Vec::new())
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.did_all = self.edit.swap(doc)?;
        Ok(Vec::new())
    }

    fn did_nothing(&self) -> bool {
        self.edit.did_nothing()
    }

    fn did_all(&self) -> bool {
        self.did_all
    }

    fn description(&self) -> &str {
        "Revert to Prefab"
    }
}

const NO_INSTANCE: &str = "it is no instance of a prefab that is there";

/// Makes plain entities of an instance, with the ids that they have. The instances inside
/// its prefab stay some.
pub struct UnlinkCommand {
    subtree: Subtree,
    /// What it is next. Once it was unlinked, that is what it was then: later edits are of
    /// those entities, whatever the prefab has by now.
    other: Vec<EntityData>,
}

impl UnlinkCommand {
    /// `root`: the id of the instance.
    pub fn new(root: Uuid) -> Self {
        Self {
            subtree: Subtree::of(root),
            other: Vec::new(),
        }
    }

    fn swap(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        let subtree = std::slice::from_mut(&mut self.subtree);
        serialize_all(doc, subtree)?;
        let resolved = doc.resolve(self.other.clone(), &mut Vec::new())?;
        check_ids(doc, &resolved, subtree)?;
        remove_all(doc, subtree)?;
        self.other = std::mem::take(&mut self.subtree.data);
        put_all(doc, std::slice::from_ref(&self.subtree), resolved);
        Ok(vec![self.subtree.id])
    }
}

impl Command for UnlinkCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        if self.other.is_empty() {
            let root = doc.find(self.subtree.id).ok_or(GONE)?;
            self.other = unlinked(doc.registry, doc.world, root);
        }
        if self.other.is_empty() {
            return Err(NO_INSTANCE.into());
        }
        self.swap(doc)
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.swap(doc)
    }

    fn description(&self) -> &str {
        "Unlink Prefab"
    }
}

/// What became of the instances when [`update_instances`] was called.
#[derive(Debug, Default, PartialEq)]
pub struct Updated {
    /// Whether some were built again.
    pub is_new: bool,
    /// What the user should know of these.
    pub messages: Vec<String>,
    /// Why others stay as they are.
    pub error: Option<String>,
}

/// The instances of prefabs that have another content than when they were made.
fn changed_instances(doc: &SceneDocument) -> HashSet<Entity> {
    let mut now: HashMap<String, io::Result<u64>> = HashMap::new();
    let mut changed = HashSet::new();
    for (entity, instance) in doc.world.query::<&Instance>().iter() {
        let is_changed = |(path, old): (&String, &Option<u64>)| {
            let read = || doc.files.read_bytes(path).map(|file| content_hash(&file));
            let now = now.entry(path.clone()).or_insert_with(read);
            now.as_ref().ok() != old.as_ref()
        };
        if instance.files.iter().any(is_changed) {
            changed.insert(entity);
        }
    }
    changed
}

/// Whether [`update_instances`] has something to do.
pub fn has_changed_prefabs(doc: &SceneDocument) -> bool {
    !changed_instances(doc).is_empty()
}

/// Builds the instances again whose prefabs have another content than when they were made,
/// with what is different about them. Those of a prefab that cannot be used, such as one that is
/// half written, stay as they are.
///
/// It is no edit: the scene is as saved as it was. The entities are other ones.
pub fn update_instances(doc: &mut SceneDocument, selection: &mut Selection) -> Updated {
    let mut updated = Updated::default();
    if let Err(error) = try_update(doc, selection, &mut updated) {
        updated.error = Some(error);
    }
    updated
}

fn try_update(
    doc: &mut SceneDocument,
    selection: &mut Selection,
    updated: &mut Updated,
) -> Result<(), String> {
    let changed = changed_instances(doc);
    if changed.is_empty() {
        return Ok(());
    }
    let roots = doc.topmost(|entity| changed.contains(&entity));
    let ids = roots.iter().filter_map(|root| id_of(doc.world, *root));
    let mut subtrees: Vec<Subtree> = ids.map(Subtree::of).collect();
    serialize_all(doc, &mut subtrees)?;
    let resolve = |subtrees: &[Subtree], messages: &mut Vec<String>| {
        messages.clear();
        let all = subtrees.iter().flat_map(|subtree| subtree.data.clone());
        doc.resolve(all.collect(), messages)
    };
    let mut resolved = resolve(&subtrees, &mut updated.messages)?;
    if !resolved.broken.is_empty() {
        updated.error = Some(resolved.missing.join("; "));
        let is_broken = |(_, instance): &&(Uuid, Instance)| {
            let mut broken = resolved.broken.iter();
            broken.any(|path| instance.files.contains_key(path))
        };
        let broken = resolved.instances.iter().filter(is_broken);
        let broken: HashSet<Uuid> = broken.map(|(id, _)| *id).collect();
        subtrees.retain(|subtree| {
            let mut ids = subtree.data.iter().filter_map(EntityData::id);
            !ids.any(|id| broken.contains(&id))
        });
        resolved = resolve(&subtrees, &mut updated.messages)?;
    }
    if subtrees.is_empty() {
        return Ok(());
    }
    check_ids(doc, &resolved, &subtrees)?;
    // Not in a file, and the user's.
    let mut hidden = Vec::new();
    let mut open = find_all(doc, &subtrees)?;
    while let Some(entity) = open.pop() {
        if let Ok(shown) = doc.world.get::<&EditorVisibility>(entity) {
            hidden.extend(id_of(doc.world, entity).map(|id| (id, *shown)));
        }
        if let Ok(children) = doc.world.get::<&Children>(entity) {
            open.extend(&children.0);
        }
    }
    let selected = Selected::of(doc, selection);
    remove_all(doc, &mut subtrees)?;
    let new = put_all(doc, &subtrees, resolved);
    for (id, shown) in hidden {
        if let Some(entity) = new.get(&id) {
            // Not undone: no file has it.
            let _ = doc.world.insert_one(*entity, shown);
        }
    }
    selected.restore(doc, selection);
    updated.is_new = true;
    Ok(())
}
