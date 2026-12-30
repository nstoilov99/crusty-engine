//! Links to prefabs, and the plain entities that they stand for: ADR 0008, decisions 8 to
//! 14. From data to data: the world that they go to is up to the caller.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::rc::Rc;

use glam::{Quat, Vec3};
use schema::{Data, Name, Step, Value};
use uuid::Uuid;

use super::instance::{Base, Instance};
use super::read::{find_parents, give_ids, refuse_circles, ParentInFile};
use super::scene_format::{parse_id, EntityData, ParentData, Prefab};
use crate::engine::assets::asset_source::clean;
use crate::engine::ecs::components::Transform;
use crate::engine::ecs::ComponentRegistry;

/// An entity that stands for a prefab: an instance of it.
#[derive(Debug, Clone, Default)]
pub struct Link {
    /// Its path in the content folder.
    pub prefab: String,
    /// The instance's own, and no override. `None`: as the prefab's root has it.
    pub position: Option<Vec3>,
    pub rotation: Option<Quat>,
    /// No two for one target.
    pub overrides: Vec<Override>,
    /// In no file. Of one that was made from a world: the ids of its parts there, those too
    /// that are taken out, and where they are. A copy needs them.
    pub ids: Vec<(Uuid, Vec<Uuid>)>,
}

/// Whether a file would say the same.
impl PartialEq for Link {
    fn eq(&self, other: &Self) -> bool {
        let of = |it: &Self| (it.position, it.rotation);
        self.prefab == other.prefab && of(self) == of(other) && self.overrides == other.overrides
    }
}

impl Link {
    pub(super) fn change_ids(
        &mut self,
        registry: &ComponentRegistry,
        new: &dyn Fn(Uuid) -> Option<Uuid>,
    ) {
        self.entities(registry, &mut |id| {
            if let Some(new) = parse_id(id).and_then(new) {
                *id = new.to_string();
            }
        });
    }

    /// Calls `each` with the ids of entities in the values of its overrides.
    fn entities(&mut self, registry: &ComponentRegistry, each: &mut dyn FnMut(&mut String)) {
        for it in &mut self.overrides {
            let ty = match &it.part {
                Part::Component(key) => registry.get(key).map(|known| known.ty),
                _ => None,
            };
            match (ty, &mut it.change) {
                (Some(ty), Change::Add(value)) => ty.entities(value, each),
                (Some(ty), Change::Set(value)) => {
                    if let Some(kind) = ty.kind_at(&it.path) {
                        kind.entities(value, each);
                    }
                }
                _ => {}
            }
        }
    }
}

/// What is different about one instance.
#[derive(Debug, Clone, PartialEq)]
pub struct Override {
    /// The entity, from the outer prefab to the inner one: the ids that they have in
    /// their files. Empty for the root.
    pub at: Vec<Uuid>,
    pub part: Part,
    /// Empty for the whole of it.
    pub path: Vec<Step>,
    pub change: Change,
}

/// Something of an entity.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    /// All of it, with what is below it.
    Entity,
    /// Its name, as a text.
    Name,
    /// The component with this key.
    Component(Name),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Set(Value),
    /// A component of the instance alone.
    Add(Value),
    Remove,
}

impl Override {
    /// Whether it is of what a link says itself, about the root.
    pub fn is_of_the_place(&self) -> bool {
        self.at.is_empty() && is_of_the_place(&self.part, &self.path)
    }

    pub fn has_target(&self, at: &[Uuid], part: &Part, path: &[Step]) -> bool {
        self.at == at && self.part == *part && self.path == path
    }
}

/// Whether a link says it itself, when it is of the root.
pub fn is_of_the_place(part: &Part, path: &[Step]) -> bool {
    match (part, path.first()) {
        (Part::Name | Part::Entity, _) => true,
        (Part::Component(key), None) => key == TRANSFORM,
        (Part::Component(key), Some(Step::Field(field))) => {
            key == TRANSFORM && ["position", "rotation"].contains(&&**field)
        }
        _ => false,
    }
}

/// Reads a file by its path in the content folder.
pub type ReadFile<'a> = dyn FnMut(&str) -> io::Result<Vec<u8>> + 'a;

/// What the links of a file stand for.
pub struct Resolved {
    /// Without a link, each instance with its root first.
    pub entities: Vec<EntityData>,
    /// The ids of what an instance has taken out of its prefab. Something can still refer to
    /// them, so nothing else should have one.
    pub gone: Vec<Uuid>,
    /// What is wrong with a prefab that could not be read. Its instance is an entity with
    /// nothing below it.
    pub missing: Vec<String>,
    /// The files of those that are there and cannot be used, such as one that is half written.
    pub broken: Vec<String>,
    /// In the editor, what the world is to know of the instances: by the id of the root.
    pub instances: Vec<(Uuid, Instance)>,
}

/// The number that stands for the content of a file, in this run of the program.
pub fn content_hash(file: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    file.hash(&mut hasher);
    hasher.finish()
}

/// Puts what they stand for in the place of the links in `entities`, which all have an id.
/// An error if prefabs contain each other.
pub fn resolve_links(
    registry: &ComponentRegistry,
    entities: Vec<EntityData>,
    read: &mut ReadFile,
    messages: &mut Vec<String>,
) -> Result<Resolved, String> {
    let resolver = Resolver::new(registry, read, messages);
    resolve_with(resolver, "", entities)
}

/// As [`resolve_links`], for the file at `path`: a prefab that contains it closes a circle. In
/// the editor with what a scene there has to know of its instances.
pub fn resolve_links_in(
    registry: &ComponentRegistry,
    path: &str,
    entities: Vec<EntityData>,
    read: &mut ReadFile,
    messages: &mut Vec<String>,
) -> Result<Resolved, String> {
    let mut resolver = Resolver::new(registry, read, messages);
    resolver.keep = cfg!(feature = "editor");
    resolve_with(resolver, path, entities)
}

fn resolve_with(
    mut resolver: Resolver,
    path: &str,
    entities: Vec<EntityData>,
) -> Result<Resolved, String> {
    if !path.is_empty() {
        resolver.open.push(clean(path));
    }
    resolver.outside = resolver.open.len();
    let Tree { parts, gone, .. } = resolver.entities(entities)?;
    let entities: Vec<_> = parts.into_iter().map(|part| part.data).collect();
    let gone: Vec<_> = gone.into_iter().map(|(_, id)| id).collect();
    let (missing, broken) = (resolver.missing, resolver.broken);
    let instances = resolver.instances;
    let mut seen = HashSet::new();
    if let Some(twice) = entities.iter().find(|entity| !seen.insert(entity.id())) {
        return Err(format!(
            "'{}' has an id that a part of a prefab gets",
            twice.name
        ));
    }
    if gone.iter().any(|id| seen.contains(&Some(*id))) {
        (resolver.messages).push("an entity has the id of what was taken out of a prefab".into());
    }
    Ok(Resolved {
        entities,
        gone,
        missing,
        broken,
        instances,
    })
}

/// All that is in the prefab at `path`, without a link and with the root first. An error if
/// a prefab is missing.
pub fn resolve_prefab(
    registry: &ComponentRegistry,
    path: &str,
    read: &mut ReadFile,
) -> Result<Vec<EntityData>, String> {
    let mut messages = Vec::new();
    let mut resolver = Resolver::new(registry, read, &mut messages);
    let tree = resolver.prefab(path)?;
    match (tree, resolver.missing.into_iter().next()) {
        (Some(tree), None) => Ok(tree.parts.iter().map(|part| part.data.clone()).collect()),
        (_, missing) => Err(missing.unwrap_or_default()),
    }
}

/// Whether `entities` can be the prefab at `path`. One that is missing inside it is no reason
/// against it.
pub fn check_prefab(
    registry: &ComponentRegistry,
    path: &str,
    entities: Vec<EntityData>,
    read: &mut ReadFile,
) -> Result<(), String> {
    let mut messages = Vec::new();
    let mut resolver = Resolver::new(registry, read, &mut messages);
    let path = clean(path);
    resolver.open.push(path.clone());
    let all = resolver.entities(entities)?;
    resolver.tree(&path, all).map(|_| ())
}

/// The id of a part in the instance `id`. `at` as in [`Override`].
pub(super) fn id_in(id: Uuid, at: &[Uuid]) -> Uuid {
    at.iter()
        .fold(id, |id, step| Uuid::new_v5(&id, step.as_bytes()))
}

/// An entity as its file sees it, and where an instance of that file has it.
#[derive(Debug, Clone)]
pub(super) struct Placed {
    pub at: Vec<Uuid>,
    pub data: EntityData,
    /// The innermost of the links in the prefab that it came from.
    pub of: Option<usize>,
}

/// A link that is in a prefab.
#[derive(Debug, Clone)]
pub(super) struct Inner {
    pub at: Vec<Uuid>,
    /// With the ids that those have who see `at`.
    pub link: Link,
    /// Whether its prefab could be read.
    pub is_there: bool,
    /// The one around it.
    pub within: Option<usize>,
}

/// What a file has when its links are resolved.
#[derive(Clone, Default)]
struct Tree {
    parts: Vec<Placed>,
    /// Where those were that an instance has taken out, and their ids: what refers to one
    /// must not find that of another instance.
    gone: Vec<(Vec<Uuid>, Uuid)>,
    /// Those that its parts came from. Only for the editor.
    links: Vec<Inner>,
    /// How many prefabs are inside each other in it.
    depth: usize,
}

/// As deep as prefabs can be in each other, and how many entities they can make, with those
/// that are taken out again: more is a mistake that would fill the memory.
const MOST_OPEN: usize = 64;
const MOST_ENTITIES: usize = 1_000_000;

struct Resolver<'a, 'r> {
    registry: &'a ComponentRegistry,
    read: &'a mut ReadFile<'r>,
    messages: &'a mut Vec<String>,
    missing: Vec<String>,
    broken: Vec<String>,
    /// Whether somebody asks later what an instance was made of.
    keep: bool,
    /// The files that are being read, each inside the one before, and how many of them are
    /// not read here.
    open: Vec<String>,
    outside: usize,
    /// Those that were read. `None` for one that is missing.
    prefabs: HashMap<String, Option<Rc<Tree>>>,
    /// Of the entities that were made of all of them, `gone` ones too.
    count: usize,
    /// Of each file that was asked for, and those that it needs.
    hashes: HashMap<String, Option<u64>>,
    needs: HashMap<String, BTreeSet<String>>,
    instances: Vec<(Uuid, Instance)>,
}

impl<'a, 'r> Resolver<'a, 'r> {
    fn new(
        registry: &'a ComponentRegistry,
        read: &'a mut ReadFile<'r>,
        messages: &'a mut Vec<String>,
    ) -> Self {
        Self {
            registry,
            read,
            messages,
            missing: Vec::new(),
            broken: Vec::new(),
            keep: false,
            open: Vec::new(),
            outside: 0,
            prefabs: HashMap::new(),
            count: 0,
            hashes: HashMap::new(),
            needs: HashMap::new(),
            instances: Vec::new(),
        }
    }

    fn entities(&mut self, entities: Vec<EntityData>) -> Result<Tree, String> {
        let mut all = Tree::default();
        for mut data in entities {
            let id = data.id().unwrap_or_default();
            let Some(link) = data.link.take() else {
                all.parts.push(Placed {
                    at: vec![id],
                    data,
                    of: None,
                });
                continue;
            };
            let is_inner = self.keep && self.open.len() > self.outside;
            let inner = is_inner.then(|| Inner {
                at: vec![id],
                link: link.clone(),
                is_there: true,
                within: None,
            });
            let mut instance = self.instance(id, data, link)?;
            if let Some(mut inner) = inner {
                let prefab = self.prefabs.get(&clean(&inner.link.prefab));
                inner.is_there = prefab.is_some_and(Option::is_some);
                let own = all.links.len();
                let below = |it: &mut Option<usize>| *it = Some(it.map_or(own, |it| own + 1 + it));
                instance.parts.iter_mut().for_each(|it| below(&mut it.of));
                instance
                    .links
                    .iter_mut()
                    .for_each(|it| below(&mut it.within));
                (instance.links.iter_mut()).for_each(|it| it.at.insert(0, id));
                all.links.push(inner);
                all.links.append(&mut instance.links);
            }
            let parts = instance.parts.iter_mut().map(|part| &mut part.at);
            for at in parts.chain(instance.gone.iter_mut().map(|(at, _)| at)) {
                at.insert(0, id);
            }
            all.parts.append(&mut instance.parts);
            all.gone.append(&mut instance.gone);
            all.depth = all.depth.max(instance.depth);
        }
        Ok(all)
    }

    /// What an instance has, with the ids that its file sees.
    fn instance(&mut self, id: Uuid, own: EntityData, link: Link) -> Result<Tree, String> {
        let prefab = self.prefab(&link.prefab)?;
        let made = |prefab: &Rc<Tree>| prefab.parts.len() + prefab.gone.len();
        self.count += prefab.as_ref().map_or(1, made);
        if self.count > MOST_ENTITIES {
            return Err(format!(
                "with '{}' the prefabs have more than {MOST_ENTITIES} entities",
                link.prefab
            ));
        }
        let mut tree = prefab.as_deref().cloned().unwrap_or_else(|| {
            // Its place is known, and entities below it may count on that.
            let data = EntityData::default().with(&Transform::default());
            Tree {
                parts: vec![Placed {
                    at: Vec::new(),
                    data,
                    of: None,
                }],
                ..Tree::default()
            }
        });
        let Tree {
            parts, gone, links, ..
        } = &mut tree;
        let mut ids = HashMap::new();
        for part in &mut *parts {
            let new = id_in(id, &part.at);
            ids.extend(part.data.id().map(|old| (old, new)));
            part.data.guid = Some(new.to_string());
        }
        for (at, part) in &mut *gone {
            let new = id_in(id, at);
            ids.insert(std::mem::replace(part, new), new);
        }
        for part in &mut *parts {
            part.data
                .change_ids(self.registry, &|id| ids.get(&id).copied());
        }
        for inner in &mut *links {
            let new = &|id| ids.get(&id).copied();
            inner.link.change_ids(self.registry, new);
        }
        let root = &mut parts[0].data;
        root.parent = own.parent;
        if !own.name.is_empty() {
            root.name = own.name;
        }
        if link.position.is_some() || link.rotation.is_some() {
            if root.component(TRANSFORM).is_none() {
                *root = std::mem::take(root).with(&Transform::default());
            }
            let place = [
                ("position", link.position.map(|it| it.to_value())),
                ("rotation", link.rotation.map(|it| it.to_value())),
            ];
            for (key, value) in place {
                if let (Some(value), Some(all)) = (value, root.component_mut(TRANSFORM)) {
                    all.set(key, value);
                }
            }
        }
        if self.keep && self.open.len() == self.outside {
            let base = prefab.is_some();
            let base = base.then(|| Base::new(self.registry, parts, gone, links));
            let files = self.needs.get(&clean(&link.prefab)).into_iter().flatten();
            let hash = |path: &String| (path.clone(), self.hashes.get(path).copied().flatten());
            let instance = Instance {
                files: files.map(hash).collect::<BTreeMap<_, _>>(),
                link: link.clone(),
                base,
            };
            self.instances.push((id, instance));
        }
        if prefab.is_some() {
            let name = parts[0].data.name.clone();
            let unused = apply(parts, gone, link.overrides);
            if unused > 0 {
                self.messages.push(format!(
                    "{unused} of the changes of '{name}' are to what '{}' no longer has",
                    link.prefab
                ));
            }
        }
        Ok(tree)
    }

    fn prefab(&mut self, path: &str) -> Result<Option<Rc<Tree>>, String> {
        let path = clean(path);
        let tree = self.prefab_at(path.clone())?;
        if self.keep && self.open.len() > self.outside {
            if let (Some(needs), Some(above)) = (self.needs.get(&path).cloned(), self.open.last()) {
                self.needs.entry(above.clone()).or_default().extend(needs);
            }
        }
        Ok(tree)
    }

    fn prefab_at(&mut self, path: String) -> Result<Option<Rc<Tree>>, String> {
        let known = self.prefabs.get(&path).cloned();
        let depth = known.iter().flatten().map(|tree| tree.depth).next();
        if self.open.len() + depth.unwrap_or(1) > MOST_OPEN {
            return Err(format!(
                "with '{path}' more than {MOST_OPEN} prefabs are inside each other"
            ));
        }
        if let Some(known) = known {
            return Ok(known);
        }
        if let Some(first) = self.open.iter().position(|open| *open == path) {
            let mut circle = self.open[first..].join("' contains '");
            circle += &format!("' contains '{path}");
            return Err(format!("'{circle}'"));
        }
        self.needs.insert(path.clone(), [path.clone()].into());
        let parts = match self.read_prefab(&path) {
            Ok(entities) => {
                self.open.push(path.clone());
                let parts = self.entities(entities)?;
                self.open.pop();
                self.tree(&path, parts)
            }
            Err(error) => Err(error),
        };
        let parts = match parts {
            Ok(parts) => Some(Rc::new(parts)),
            Err(error) => {
                if self.hashes.contains_key(&path) {
                    self.broken.push(path.clone());
                }
                self.missing.push(error);
                None
            }
        };
        self.prefabs.insert(path, parts.clone());
        Ok(parts)
    }

    /// The entities of its file. An error names the file.
    fn read_prefab(&mut self, path: &str) -> Result<Vec<EntityData>, String> {
        let file = (self.read)(path).map_err(|error| {
            if error.kind() != io::ErrorKind::NotFound {
                // It may be there and be written right now.
                self.hashes.insert(path.into(), None);
            }
            error.to_string()
        })?;
        if self.keep {
            self.hashes.insert(path.into(), Some(content_hash(&file)));
        }
        let mut messages = Vec::new();
        let prefab = Prefab::parse(self.registry, file, &mut messages);
        let mut entities = prefab
            .map_err(|error| format!("'{path}': {error}"))?
            .entities;
        // The root alone can have none.
        give_ids(&mut entities, path, &mut messages);
        self.say(path, messages);
        Ok(entities)
    }

    fn say(&mut self, path: &str, messages: Vec<String>) {
        let messages = messages.into_iter();
        let messages = messages.map(|message| format!("'{path}': {message}"));
        self.messages.extend(messages);
    }

    /// All that is in the prefab at `path`: each part after its parent, the root first.
    fn tree(&mut self, path: &str, all: Tree) -> Result<Tree, String> {
        let Tree {
            parts,
            mut gone,
            mut links,
            depth,
        } = all;
        let ofs: Vec<_> = parts.iter().map(|part| part.of).collect();
        let (mut ats, mut entities): (Vec<_>, Vec<_>) =
            parts.into_iter().map(|part| (part.at, part.data)).unzip();
        let refuse = |why: String| Err(format!("'{path}': {why}"));
        let mut messages = Vec::new();
        // An entity can be below a part of a prefab that is inside this one.
        let parents = find_parents(&entities, &mut messages);
        if let Err(circle) = refuse_circles(&entities, &parents) {
            return refuse(circle);
        }
        if parents.first() != Some(&ParentInFile::Root) {
            return refuse("its first entity is not the root".into());
        }
        let mut below = vec![Vec::new(); entities.len()];
        for (place, parent) in parents.iter().enumerate().skip(1) {
            let parent = match parent {
                ParentInFile::Entity(parent) | ParentInFile::Lost(parent) => *parent,
                // The prefab inside has lost it, which is no reason to lose this one, too.
                ParentInFile::Missing => 0,
                ParentInFile::Root => {
                    let name = &entities[place].name;
                    return refuse(format!("'{name}' is not below the first entity"));
                }
            };
            below[parent].push(place);
            // By its id, also where the file has the name alone: each instance has another.
            entities[place].parent = Some(ParentData {
                name: entities[parent].name.clone(),
                guid: entities[parent].guid.clone(),
                instance: None,
            });
        }
        self.say(path, messages);
        // What comes from the root, also if that is a link, has no step for it.
        let step = ats[0][0];
        let gone_ats = gone.iter_mut().map(|(at, _)| at);
        let link_ats = links.iter_mut().map(|it| &mut it.at);
        let all_ats = ats.iter_mut().chain(gone_ats).chain(link_ats);
        for at in all_ats.filter(|at| at[0] == step) {
            at.remove(0);
        }
        let mut seen = HashSet::new();
        let there = ats.iter().zip(&entities);
        let there = there.map(|(at, data)| (at, data.id().unwrap_or_default(), &*data.name));
        let there = gone.iter().map(|(at, id)| (at, *id, "")).chain(there);
        for (at, id, name) in there {
            // An override would not know which of the two it is of.
            if !(seen.insert(at.clone()) && seen.insert(vec![Uuid::nil(), id])) {
                return refuse(format!(
                    "'{name}' has the id of a part of the prefab inside"
                ));
            }
        }
        let (mut next, mut parts) = (vec![0], Vec::new());
        while let Some(place) = next.pop() {
            parts.push(Placed {
                at: std::mem::take(&mut ats[place]),
                data: std::mem::take(&mut entities[place]),
                of: ofs[place],
            });
            next.extend(below[place].iter().rev());
        }
        Ok(Tree {
            parts,
            gone,
            links,
            depth: depth + 1,
        })
    }
}

pub(crate) const TRANSFORM: &str = "Transform";

/// Changes the parts of an instance, and moves those that it takes out to `gone`. Returns
/// how many of the overrides had no target.
pub(super) fn apply(
    parts: &mut Vec<Placed>,
    gone: &mut Vec<(Vec<Uuid>, Uuid)>,
    overrides: Vec<Override>,
) -> usize {
    let (removed, mut changed): (Vec<_>, Vec<_>) = overrides
        .into_iter()
        .partition(|change| change.part == Part::Entity);
    changed.sort_by_cached_key(order);
    let mut unused = 0;
    for change in changed {
        let part = parts.iter_mut().find(|part| part.at == change.at);
        if !part.is_some_and(|part| change_part(&mut part.data, change)) {
            unused += 1;
        }
    }
    let mut taken = HashSet::new();
    for Override { at, .. } in removed {
        match parts.iter().find(|part| part.at == at) {
            Some(part) => taken.extend(part.data.id()),
            None => unused += 1,
        }
    }
    if taken.is_empty() {
        return unused;
    }
    // With what is below them: each part comes after its parent.
    parts.retain(|part| {
        let parent = part.data.parent.as_ref();
        let parent = parent.and_then(|parent| parse_id(parent.guid.as_deref()?));
        let own = part.data.id().unwrap_or_default();
        let is_gone = taken.contains(&own) || parent.is_some_and(|it| taken.contains(&it));
        if is_gone {
            taken.insert(own);
            gone.push((part.at.clone(), own));
        }
        !is_gone
    });
    unused
}

/// By which overrides are applied, whatever their order in the file is: the whole before what
/// is in it, and an entry of one kind goes before that of another kind comes.
pub(super) fn order(change: &Override) -> (usize, bool, String) {
    let case = match change.path.last() {
        Some(Step::Case(case)) => case.to_string(),
        _ => String::new(),
    };
    (change.path.len(), change.change != Change::Remove, case)
}

/// Whether it had what the override is of.
pub(super) fn change_part(data: &mut EntityData, change: Override) -> bool {
    let path = &change.path[..];
    match (change.part, change.change) {
        (Part::Name, Change::Set(Value::Text(name))) => data.name = name,
        (Part::Component(key), Change::Add(new)) => match data.component_mut(&key) {
            // Of two, that of the instance counts, as a whole.
            Some(old) => *old = new,
            None => data.components.push((key, new)),
        },
        (Part::Component(key), Change::Remove) if path.is_empty() => {
            let before = data.components.len();
            data.components.retain(|(other, _)| *other != key);
            return data.components.len() < before;
        }
        (Part::Component(key), change) => {
            // The kind of an entry: that of another one is not what was changed.
            let (path, case) = match path {
                [entry @ .., Step::Case(case)] => (entry, Some(case)),
                path => (path, None),
            };
            let Some((last, above)) = path.split_last() else {
                return false;
            };
            let Some(component) = data.component_mut(&key) else {
                return false;
            };
            if !names_each_case(component, path) {
                return false;
            }
            let new = match change {
                Change::Set(new) => Some(new),
                _ => None,
            };
            let has_place = match (component.at(path), last) {
                (Some(Value::Choice(now, _)), _) => case.is_none_or(|case| case == now),
                (Some(_), _) => case.is_none(),
                // An entry can be new.
                (None, Step::Key(_)) if new.is_some() => {
                    matches!(component.at(above), Some(Value::Map(_)))
                }
                (None, _) => false,
            };
            return has_place && component.put(path, new);
        }
        _ => return false,
    }
    true
}

/// Whether `path` says of each choice on its way what it is: a field of another one can have
/// the same name.
fn names_each_case(component: &Value, path: &[Step]) -> bool {
    (1..path.len()).all(|at| {
        let is_named = matches!(
            (&path[at - 1], &path[at]),
            (Step::Case(_), _) | (_, Step::Case(_))
        );
        is_named || !matches!(component.at(&path[..at]), Some(Value::Choice(..)))
    })
}
