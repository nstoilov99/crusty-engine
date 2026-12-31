//! Editing the instances of prefabs: what an edit does to their overrides (ADR 0008,
//! decisions 10 and 13).

use std::collections::{HashMap, HashSet};
use std::io;

use hecs::{Entity, World};
use schema::{New, Step, Value};
use uuid::Uuid;

use super::commands::{
    check_ids, put_all, remove_all, resolve_all, serialize_all, Command, Edited,
    Part as EditedPart, Subtree, GONE,
};
use super::document::SceneDocument;
use super::selection::{Selected, Selection};
use crate::engine::assets::asset_source::file_name;
use crate::engine::ecs::components::Transform;
use crate::engine::ecs::hierarchy::{children_of, id_of, mark_transform_dirty, Parent};
use crate::engine::ecs::KeptData;
use crate::engine::scene::instance::{part_of, unlinked, without_case, Instance};
use crate::engine::scene::links::{
    content_hash, is_of_the_place, Change, Override, Part, Resolved,
};
use crate::engine::scene::scene_format::parse_id;
use crate::engine::scene::scene_serializer::serialize_subtree;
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
#[derive(Debug, Default)]
pub(super) struct ListEdit {
    root: Uuid,
    /// One after another.
    entries: Vec<(Target, State)>,
    /// The parts that somebody deletes, before that is done the first time.
    parts: Vec<Uuid>,
    /// What the scene had added below those, which goes and comes with them. What stands
    /// there at another time stays, below the root, as with a prefab that lost the part.
    goes: Vec<Uuid>,
    /// That, while it is not in the scene, and where it was in the file.
    added: Vec<(usize, EntityData)>,
    /// The root of the instance when it was last looked for.
    last: Option<Entity>,
}

/// What a [`ListEdit`] of parts leads to.
struct Plan {
    back: Vec<(Target, State)>,
    added: Vec<(usize, EntityData)>,
    list: Vec<Override>,
    /// The instance after it. `None` where its parts only have to go.
    resolved: Option<Resolved>,
}

/// Looks for the roots of all of them at once: a thousand would each look through the whole
/// scene.
pub(super) fn find_roots(doc: &SceneDocument, lists: &mut [ListEdit]) {
    if lists.len() > 1 {
        let found = doc.find_all(&lists.iter().map(|it| it.root).collect());
        for list in lists {
            list.last = found.get(&list.root).copied();
        }
    }
}

/// Does all of them, or none if one cannot be done. Returns whether all had a place.
pub(super) fn swap_lists(doc: &mut SceneDocument, lists: &mut [ListEdit]) -> Result<bool, String> {
    find_roots(doc, lists);
    // One that stands below a part of another one comes after it: that one brings it back as
    // it was before.
    lists.sort_by_cached_key(|list| {
        let above = |entity: &Entity| doc.world.get::<&Parent>(*entity).ok().map(|it| it.0);
        std::iter::successors(list.entity(doc), above).count()
    });
    let plans = lists.iter().map(|list| list.plan(doc));
    let plans = plans.collect::<Result<Vec<_>, _>>()?;
    let mut did_all = true;
    for (list, plan) in lists.iter_mut().zip(plans) {
        match plan {
            Some(plan) => list.carry_out(doc, plan)?,
            None => did_all &= list.turn(doc),
        }
    }
    Ok(did_all)
}

impl ListEdit {
    fn new(root: Uuid, entries: Vec<(Target, State)>) -> Self {
        Self {
            root,
            entries,
            ..Self::default()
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

    /// The id of its instance.
    pub fn root(&self) -> Uuid {
        self.root
    }

    /// The root of its instance.
    fn entity(&self, doc: &SceneDocument) -> Option<Entity> {
        let is_it = |it: &Entity| id_of(doc.world, *it) == Some(self.root);
        self.last.filter(is_it).or_else(|| doc.find(self.root))
    }

    /// Whether it can be done.
    pub fn check(&self, doc: &SceneDocument) -> Result<Entity, String> {
        let root = self.entity(doc).ok_or(GONE)?;
        match doc.world.satisfies::<&Instance>(root) {
            Ok(true) => Ok(root),
            _ => Err("the object is no instance of a prefab any more".into()),
        }
    }

    /// Whether parts come or go, so that the entities of the instance are other ones.
    fn is_of_parts(&self) -> bool {
        (self.entries.iter()).any(|(target, _)| target.part == Part::Entity)
    }

    /// What [`carry_out`](Self::carry_out) is to do. Nothing for values, which can always be
    /// done as far as they have a place.
    fn plan(&self, doc: &SceneDocument) -> Result<Option<Plan>, String> {
        let root = self.check(doc)?;
        if !self.is_of_parts() {
            return Ok(None);
        }
        let mut data = serialize_subtree(doc.registry, doc.world, root);
        let link = data.first_mut().and_then(|root| root.link.as_mut());
        let list = &mut link.ok_or(GONE)?.overrides;
        let back = self.change(list);
        let list = list.clone();
        let mut added = Vec::new();
        if self.added.is_empty() {
            (data, added) = without(data, &self.goes);
        }
        for (at, entity) in &self.added {
            data.insert((*at).min(data.len()), entity.clone());
        }
        let is_first = !self.parts.is_empty();
        let resolved = match is_first {
            true => None,
            false => Some(resolve_all(doc, data, &[Subtree::of(self.root)])?),
        };
        Ok(Some(Plan {
            back,
            added,
            list,
            resolved,
        }))
    }

    fn carry_out(&mut self, doc: &mut SceneDocument, plan: Plan) -> Result<(), String> {
        if let Some(resolved) = plan.resolved {
            build_again(doc, &mut [Subtree::of(self.root)], resolved)?;
        } else {
            let root = self.check(doc)?;
            for id in std::mem::take(&mut self.parts) {
                if let Some(part) = doc.find(id) {
                    doc.remove(part);
                }
            }
            if let Ok(mut instance) = doc.world.get::<&mut Instance>(root) {
                instance.link.overrides = plan.list;
            }
        }
        (self.entries, self.added) = (plan.back, plan.added);
        Ok(())
    }

    /// Changes `list`, and returns the way back.
    fn change(&self, list: &mut Vec<Override>) -> Vec<(Target, State)> {
        let mut back = Vec::new();
        for (target, state) in &self.entries {
            let old = target.find(list).map(|at| (at, list.remove(at)));
            if let Some((at, it)) = state {
                list.insert((*at).min(list.len()), it.clone());
            }
            back.push((target.clone(), old));
        }
        back.reverse();
        back
    }

    /// For values alone: the entities stay.
    fn turn(&mut self, doc: &mut SceneDocument) -> bool {
        let Ok(root) = self.check(doc) else {
            return false;
        };
        let Ok(instance) = doc.world.get::<&Instance>(root) else {
            return false;
        };
        let mut list = instance.link.overrides.clone();
        let back = self.change(&mut list);
        let there = instance.base.as_ref().map(|base| {
            let parts = base.with(&list).into_iter();
            let parts = parts.filter_map(|it| Some((it.id()?, it)));
            let targets = back.iter().filter_map(|(target, _)| {
                let id = base.part(&target.at)?.id()?;
                Some((target.clone(), id))
            });
            let entities = base.entities(doc.world, root).into_values();
            let entities = entities.filter_map(|it| Some((id_of(doc.world, it)?, it)));
            (
                parts.collect::<HashMap<_, _>>(),
                targets.collect::<Vec<_>>(),
                entities.collect::<HashMap<_, _>>(),
            )
        });
        drop(instance);

        let mut did_all = true;
        if let Some((parts, mut targets, entities)) = there {
            // The whole before what is in it.
            targets.sort_by_key(|(target, _)| target.path.len());
            for (target, id) in &targets {
                if let (Some(wanted), Some(entity)) = (parts.get(id), entities.get(id)) {
                    did_all &= write(doc, *entity, target, wanted);
                }
            }
        }
        if let Ok(mut instance) = doc.world.get::<&mut Instance>(root) {
            instance.link.overrides = list;
        }
        self.entries = back;
        did_all
    }

    /// `later` was done after this one, and is undone together with it.
    pub fn take_in(&mut self, later: Self, doc: &SceneDocument) {
        let older = std::mem::take(&mut self.entries);
        let is_older = |target: &Target| older.iter().any(|(it, _)| it == target);
        let mut entries = later.entries;
        entries.retain(|(target, _)| !is_older(target));
        entries.extend(older);
        // Without what one step did and another one took back.
        let instance = self
            .entity(doc)
            .and_then(|root| doc.world.get::<&mut Instance>(root).ok());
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
    let mut path = without_case(&target.path).to_vec();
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
                    if component.is::<Transform>() {
                        mark_transform_dirty(doc.world, entity);
                    }
                }
                kept.retain(|(other, _)| other != key);
                kept.extend(whole.map(|whole| (key.clone(), whole.clone())));
                KeptData::set_components(doc.world, entity, kept);
                return true;
            }
            if component.is_some_and(|it| it.is_refused(doc.world, entity)) {
                // What this build could not make was there. All of it goes.
                if let Value::Struct(mut kept) = KeptData::components_of(doc.world, entity) {
                    kept.retain(|(other, _)| other != key);
                    KeptData::set_components(doc.world, entity, kept);
                }
                path.clear();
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

/// `data` without the entities `goes` and what is below them, and those with their places.
fn without(data: Vec<EntityData>, goes: &[Uuid]) -> (Vec<EntityData>, Vec<(usize, EntityData)>) {
    let mut gone: HashSet<Uuid> = goes.iter().copied().collect();
    let (mut stays, mut added) = (Vec::new(), Vec::new());
    for (at, entity) in data.into_iter().enumerate() {
        let is_gone = |id: &Option<String>| {
            let id = id.as_deref().and_then(parse_id);
            id.is_some_and(|id| gone.contains(&id))
        };
        let parent = entity.parent.as_ref();
        if is_gone(&entity.guid)
            || parent.is_some_and(|it| is_gone(&it.guid) || is_gone(&it.instance))
        {
            gone.extend(entity.id());
            added.push((at, entity));
        } else {
            stays.push(entity);
        }
    }
    (stays, added)
}

/// The topmost entities that the scene has added below this part of the instance.
fn added_below(world: &World, root: Entity, part: Entity) -> Vec<Uuid> {
    let mut added = Vec::new();
    let mut open = vec![part];
    while let Some(entity) = open.pop() {
        for child in children_of(world, entity) {
            match part_of(world, child).filter(|(its, _)| *its == root) {
                Some(_) => open.push(child),
                None => added.extend(id_of(world, child)),
            }
        }
    }
    added
}

/// Puts what `resolved` has in the place of `subtrees`.
fn build_again(
    doc: &mut SceneDocument,
    subtrees: &mut [Subtree],
    resolved: Resolved,
) -> Result<(), String> {
    remove_all(doc, subtrees)?;
    put_all(doc, subtrees, resolved);
    doc.apply_flags();
    Ok(())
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

/// Whether an edit of this part of the instance `root` is of the place of that, which is no
/// override, or why it cannot be made.
pub(super) fn is_own_place(
    doc: &SceneDocument,
    (root, at): (Entity, &[Uuid]),
    part: &Part,
    path: &[Step],
    is_removed: bool,
) -> Result<bool, &'static str> {
    if at.is_empty() && is_of_the_place(part, path) {
        return match is_removed {
            true => Err("an instance of a prefab always has a place"),
            false => Ok(true),
        };
    }
    match doc.world.get::<&Instance>(root) {
        Ok(it) if it.base.is_none() => {
            Err("its prefab is missing, so nobody knows what is different")
        }
        _ => Ok(false),
    }
}

/// An edit of parts of instances: what is named, and the lists before it.
pub(super) struct PartEdits {
    /// The entity, the root of its instance, and where it is in that. Only those with
    /// something named.
    parts: Vec<(Entity, Entity, Vec<Uuid>)>,
    named: Vec<Vec<(Part, Vec<Step>)>>,
    /// Where an entity is in both.
    places: HashMap<Entity, usize>,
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
            places: HashMap::new(),
        };
        for (entity, part, path, is_removed) in changes {
            let known = edits.places.get(&entity).copied();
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
            if is_own_place(doc, (root, &at), &part, &path, is_removed)? {
                continue;
            }
            let place = known.unwrap_or_else(|| {
                edits.parts.push((entity, root, at));
                edits.named.push(Vec::new());
                edits.places.insert(entity, edits.parts.len() - 1);
                edits.parts.len() - 1
            });
            edits.named[place].push((part, path));
        }
        // What was written past the commands is not of this edit.
        for (entity, root, at) in &edits.parts {
            note_part(doc, *entity, *root, at, |_, _| {});
        }
        Ok(edits)
    }

    /// Whether what a command does there is the instance's own, and no override.
    pub fn is_own(&self, entity: Entity, part: &EditedPart, path: &[Step]) -> bool {
        let Some(&place) = self.places.get(&entity) else {
            return true;
        };
        let (_, _, at) = &self.parts[place];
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
        let mut seen = HashSet::new();
        for ((entity, root, at), named) in self.parts.iter().zip(&self.named) {
            if seen.insert(*root) {
                if let Ok(instance) = doc.world.get::<&Instance>(*root) {
                    before.push((*root, instance.link.overrides.clone()));
                }
            }
            note_part(doc, *entity, *root, at, |instance, list| {
                for (part, path) in named {
                    instance.settle(at, part, path, list);
                }
            });
        }
        let back = |(root, old): (Entity, Vec<Override>)| {
            let instance = doc.world.get::<&Instance>(root).ok()?;
            let id = id_of(doc.world, root)?;
            Some(ListEdit {
                last: Some(root),
                ..ListEdit::back(id, &old, &instance.link.overrides)
            })
        };
        let edits = before.into_iter().filter_map(back);
        edits.filter(|edit| !edit.did_nothing()).collect()
    }
}

/// Has the list of the instance say what its part `entity` is by now, after `then`.
fn note_part(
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

/// Takes these parts out of their instances: an override each.
pub(super) fn without_parts(doc: &SceneDocument, parts: &[Entity]) -> Vec<ListEdit> {
    let mut edits: Vec<ListEdit> = Vec::new();
    for &part in parts {
        let place = part_of(doc.world, part);
        let ids = place.and_then(|(root, at)| {
            Some((root, id_of(doc.world, root)?, at, id_of(doc.world, part)?))
        });
        let Some((root, root_id, at, id)) = ids else {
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
            unknown: Vec::new(),
        };
        let known = edits.iter().position(|edit| edit.root == root_id);
        let known = known.unwrap_or_else(|| {
            edits.push(ListEdit::new(root_id, Vec::new()));
            edits.len() - 1
        });
        let edit = &mut edits[known];
        edit.entries.push((target, Some((usize::MAX, gone))));
        edit.parts.push(id);
        edit.goes.extend(added_below(doc.world, root, part));
    }
    edits
}

/// Takes overrides of an instance back: what they were of is as the prefab has it.
pub struct RevertCommand {
    edit: ListEdit,
    is_first: bool,
    did_all: bool,
    description: String,
}

impl RevertCommand {
    /// `root`: the id of the instance.
    pub fn new(root: Uuid, targets: Vec<Target>) -> Self {
        let entries = targets.into_iter().map(|target| (target, None));
        Self {
            edit: ListEdit::new(root, entries.collect()),
            is_first: true,
            did_all: true,
            description: "Revert to Prefab".into(),
        }
    }

    /// Their values are those of the prefab by now: they were applied to it.
    pub fn applied(root: Uuid, targets: Vec<Target>, prefab: &str) -> Self {
        Self {
            description: format!("Applied to {}", file_name(prefab)),
            ..Self::new(root, targets)
        }
    }

    /// How many it takes back.
    pub fn count(&self) -> usize {
        self.edit.entries.len()
    }

    fn swap(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.did_all = swap_lists(doc, std::slice::from_mut(&mut self.edit))?;
        let is_new = self.edit.is_of_parts();
        Ok(is_new.then_some(self.edit.root).into_iter().collect())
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
        self.swap(doc)
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        self.swap(doc)
    }

    fn did_nothing(&self) -> bool {
        self.edit.did_nothing()
    }

    fn did_all(&self) -> bool {
        self.did_all
    }

    fn description(&self) -> &str {
        &self.description
    }
}

pub(super) const NO_INSTANCE: &str = "it is no instance of a prefab that is there";

/// Makes plain entities of an instance, with the ids that they have. The instances inside
/// its prefab stay some.
pub struct UnlinkCommand {
    root: Uuid,
    /// What it is next. Once it was unlinked, that is what it was then: later edits are of
    /// those entities, whatever the prefab has by now.
    other: Vec<EntityData>,
}

impl UnlinkCommand {
    /// `root`: the id of the instance.
    pub fn new(root: Uuid) -> Self {
        Self {
            root,
            other: Vec::new(),
        }
    }
}

impl Command for UnlinkCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        if self.other.is_empty() {
            let root = doc.find(self.root).ok_or(GONE)?;
            self.other = unlinked(doc.registry, doc.world, root);
        }
        if self.other.is_empty() {
            return Err(NO_INSTANCE.into());
        }
        swap_all(doc, self.root, &mut self.other)
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        swap_all(doc, self.root, &mut self.other)
    }

    fn description(&self) -> &str {
        "Unlink Prefab"
    }
}

/// Makes an instance of another prefab of one, with the overrides that it has. Those that the
/// other one has no place for are kept, and so is what was added below a part that it does not
/// have.
pub struct RelinkCommand {
    root: Uuid,
    prefab: String,
    /// What it is next.
    other: Vec<EntityData>,
}

impl RelinkCommand {
    /// `root`: the id of the instance.
    pub fn new(root: Uuid, prefab: impl Into<String>) -> Self {
        Self {
            root,
            prefab: prefab.into(),
            other: Vec::new(),
        }
    }
}

impl Command for RelinkCommand {
    fn apply(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        if self.other.is_empty() {
            let root = doc.find(self.root).ok_or(GONE)?;
            // One inside a prefab is that prefab's affair.
            if doc.world.satisfies::<&Instance>(root) != Ok(true) {
                return Err("it is no instance of a prefab in this scene".into());
            }
            note_all(doc, root);
            let mut data = serialize_subtree(doc.registry, doc.world, root);
            let link = data.first_mut().and_then(|root| root.link.as_mut());
            let link = link.ok_or("it is no instance of a prefab")?;
            link.prefab.clone_from(&self.prefab);
            self.other = data;
        }
        swap_all(doc, self.root, &mut self.other)
    }

    fn revert(&mut self, doc: &mut SceneDocument) -> Result<Vec<Uuid>, String> {
        swap_all(doc, self.root, &mut self.other)
    }

    fn description(&self) -> &str {
        "Set Prefab"
    }
}

/// Puts `other` in the place of the entity with this id and all below it, which it is then.
pub(super) fn swap_all(
    doc: &mut SceneDocument,
    root: Uuid,
    other: &mut Vec<EntityData>,
) -> Result<Vec<Uuid>, String> {
    let entity = doc.find(root).ok_or(GONE)?;
    let now = serialize_subtree(doc.registry, doc.world, entity);
    let subtrees = &mut [Subtree::of(root)];
    let resolved = resolve_all(doc, other.clone(), subtrees)?;
    build_again(doc, subtrees, resolved)?;
    *other = now;
    Ok(vec![root])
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
/// half written, stay as they are, and so do those that one of these was added to.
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
    let resolve = |doc: &SceneDocument, subtrees: &[Subtree], messages: &mut Vec<String>| {
        let all = subtrees.iter().flat_map(|subtree| subtree.data.clone());
        match doc.resolve(all.collect(), messages) {
            Ok(resolved) if resolved.broken.is_empty() => {
                let checked = check_ids(doc, &resolved, subtrees);
                checked.map(|()| resolved).map_err(|error| (error, None))
            }
            Ok(resolved) => Err((resolved.missing.join("; "), Some(Box::new(resolved)))),
            Err(error) => Err((error, None)),
        }
    };
    let (mut refused, mut errors) = (HashSet::new(), Vec::new());
    let (mut subtrees, resolved) = loop {
        // Below one that is refused another one can stand on its own.
        let is_next = |entity: Entity| changed.contains(&entity) && !refused.contains(&entity);
        let roots = doc.topmost(is_next);
        if roots.is_empty() {
            return Ok(());
        }
        let ids = roots.iter().filter_map(|root| id_of(doc.world, *root));
        let mut subtrees: Vec<Subtree> = ids.map(Subtree::of).collect();
        serialize_all(doc, &mut subtrees)?;
        let mut messages = Vec::new();
        let error = match resolve(doc, &subtrees, &mut messages) {
            Ok(resolved) => {
                updated.messages = messages;
                break (subtrees, resolved);
            }
            Err((error, _)) => error,
        };
        let known = refused.len();
        for subtree in &subtrees {
            let Err((why, resolved)) = resolve(doc, std::slice::from_ref(subtree), &mut messages)
            else {
                continue;
            };
            refused.extend(doc.find(subtree.id));
            if !errors.contains(&why) {
                errors.push(why);
            }
            if let Some(resolved) = resolved {
                note_broken(doc, *resolved);
            }
        }
        if refused.len() == known {
            return Err(error);
        }
        updated.error = Some(errors.join("; "));
    };
    updated.messages.extend(resolved.missing.iter().cloned());
    let selected = Selected::of(doc, selection);
    build_again(doc, &mut subtrees, resolved)?;
    selected.restore(doc, selection);
    updated.is_new = true;
    Ok(())
}

/// The instances of a broken prefab are not looked at again until its file is another one.
fn note_broken(doc: &mut SceneDocument, resolved: Resolved) {
    for (id, new) in resolved.instances {
        let mut broken = resolved.broken.iter();
        if !broken.any(|path| new.files.contains_key(path)) {
            continue;
        }
        let root = doc.find(id);
        let instance = root.and_then(|root| doc.world.get::<&mut Instance>(root).ok());
        if let Some(mut instance) = instance {
            instance.files.extend(new.files);
        }
    }
}
