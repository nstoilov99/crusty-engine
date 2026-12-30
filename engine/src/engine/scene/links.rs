//! Links to prefabs, and the plain entities that they stand for: ADR 0008, decisions 8 to
//! 14. From data to data, without a world.

use std::collections::{HashMap, HashSet};
use std::io;
use std::rc::Rc;

use glam::{Quat, Vec3};
use schema::{Data, Name, Step, Value};
use uuid::Uuid;

use super::read::{find_parents, give_ids, refuse_circles, ParentInFile};
use super::scene_format::{parse_id, EntityData, ParentData, Prefab};
use crate::engine::assets::asset_source::clean;
use crate::engine::ecs::components::Transform;
use crate::engine::ecs::ComponentRegistry;

/// An entity that stands for a prefab: an instance of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Link {
    /// Its path in the content folder.
    pub prefab: String,
    /// The instance's own, and no override. `None`: as the prefab's root has it.
    pub position: Option<Vec3>,
    pub rotation: Option<Quat>,
    /// No two for one target.
    pub overrides: Vec<Override>,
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
    pub(super) fn is_of_the_place(&self) -> bool {
        let is_place = |path: &[Step]| match path.first() {
            Some(Step::Field(key)) => ["position", "rotation"].contains(&&**key),
            _ => path.is_empty(),
        };
        self.at.is_empty()
            && match &self.part {
                Part::Name | Part::Entity => true,
                Part::Component(key) => key == TRANSFORM && is_place(&self.path),
            }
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
}

/// Puts what they stand for in the place of the links in `entities`, which all have an id.
/// An error if prefabs contain each other.
pub fn resolve_links(
    registry: &ComponentRegistry,
    entities: Vec<EntityData>,
    read: &mut ReadFile,
    messages: &mut Vec<String>,
) -> Result<Resolved, String> {
    let mut resolver = Resolver::new(registry, read, messages);
    let Tree { parts, gone, .. } = resolver.entities(entities)?;
    let entities: Vec<_> = parts.into_iter().map(|part| part.data).collect();
    let gone: Vec<_> = gone.into_iter().map(|(_, id)| id).collect();
    let missing = resolver.missing;
    let mut seen = HashSet::new();
    if let Some(twice) = entities.iter().find(|entity| !seen.insert(entity.id())) {
        return Err(format!(
            "'{}' has an id that a part of a prefab gets",
            twice.name
        ));
    }
    if gone.iter().any(|id| seen.contains(&Some(*id))) {
        messages.push("an entity has the id of what was taken out of a prefab".into());
    }
    Ok(Resolved {
        entities,
        gone,
        missing,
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

/// The id of a part in the instance `id`. `at` as in [`Override`].
fn id_in(id: Uuid, at: &[Uuid]) -> Uuid {
    at.iter()
        .fold(id, |id, step| Uuid::new_v5(&id, step.as_bytes()))
}

/// An entity as its file sees it, and where an instance of that file has it.
#[derive(Clone)]
struct Placed {
    at: Vec<Uuid>,
    data: EntityData,
}

/// What a file has when its links are resolved.
#[derive(Clone, Default)]
struct Tree {
    parts: Vec<Placed>,
    /// Where those were that an instance has taken out, and their ids: what refers to one
    /// must not find that of another instance.
    gone: Vec<(Vec<Uuid>, Uuid)>,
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
    /// The prefabs that are being read, each inside the one before.
    open: Vec<String>,
    /// Those that were read. `None` for one that is missing.
    prefabs: HashMap<String, Option<Rc<Tree>>>,
    /// Of the entities that were made of all of them, `gone` ones too.
    count: usize,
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
            open: Vec::new(),
            prefabs: HashMap::new(),
            count: 0,
        }
    }

    fn entities(&mut self, entities: Vec<EntityData>) -> Result<Tree, String> {
        let mut all = Tree::default();
        for mut data in entities {
            let id = data.id().unwrap_or_default();
            let Some(link) = data.link.take() else {
                all.parts.push(Placed { at: vec![id], data });
                continue;
            };
            let mut instance = self.instance(id, data, link)?;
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
                }],
                ..Tree::default()
            }
        });
        let Tree { parts, gone, .. } = &mut tree;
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
                self.missing.push(error);
                None
            }
        };
        self.prefabs.insert(path, parts.clone());
        Ok(parts)
    }

    /// The entities of its file. An error names the file.
    fn read_prefab(&mut self, path: &str) -> Result<Vec<EntityData>, String> {
        let file = (self.read)(path).map_err(|error| error.to_string())?;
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
            depth,
        } = all;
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
        for at in ats.iter_mut().chain(gone_ats).filter(|at| at[0] == step) {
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
            });
            next.extend(below[place].iter().rev());
        }
        Ok(Tree {
            parts,
            gone,
            depth: depth + 1,
        })
    }
}

const TRANSFORM: &str = "Transform";

/// Changes the parts of an instance, and moves those that it takes out to `gone`. Returns
/// how many of the overrides had no target.
fn apply(
    parts: &mut Vec<Placed>,
    gone: &mut Vec<(Vec<Uuid>, Uuid)>,
    overrides: Vec<Override>,
) -> usize {
    let (removed, mut changed): (Vec<_>, Vec<_>) = overrides
        .into_iter()
        .partition(|change| change.part == Part::Entity);
    // The whole before what is in it, and an entry of another kind goes last: the order in the
    // file does not matter.
    changed.sort_by_cached_key(|change| {
        let case = match change.path.last() {
            Some(Step::Case(case)) => case.to_string(),
            _ => String::new(),
        };
        (
            change.path.len(),
            change.change == Change::Remove && !case.is_empty(),
            case,
        )
    });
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

/// Whether it had what the override is of.
fn change_part(data: &mut EntityData, change: Override) -> bool {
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
