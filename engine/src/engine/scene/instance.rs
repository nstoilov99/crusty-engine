//! What a world in the editor knows of the instances of prefabs in it, and what is different
//! about them: ADR 0008, decisions 9 to 14.

use std::collections::{BTreeMap, HashMap, HashSet};

use glam::{Quat, Vec3};
use hecs::{Entity, World};
use schema::{Step, Value};
use uuid::Uuid;

use super::links::{
    apply, change_part, id_in, is_of_the_place, order, Change, Inner, Link, Override, Part, Placed,
    TRANSFORM,
};
use super::scene_format::{parse_id, EntityData};
use super::scene_serializer::spawn_entity;
use crate::engine::assets::asset_source::clean;
use crate::engine::ecs::components::Transform;
use crate::engine::ecs::hierarchy::{children_of, id_of, parent_of};
use crate::engine::ecs::ComponentRegistry;

/// On the root of an instance that is no part of another one. Not a component of a file:
/// there it is the [`Link`].
#[derive(Debug, Clone)]
pub struct Instance {
    /// Its overrides are what is known of the parts, also of those that are gone. What the
    /// world has otherwise is found by [`compare`](Self::compare).
    pub link: Link,
    /// Every file that it was made of or that was not there, with the
    /// [hash](super::links::content_hash) of its content; or of the content that could not be
    /// used since then.
    pub files: BTreeMap<String, Option<u64>>,
    /// `None` if the prefab is missing.
    pub base: Option<Base>,
}

/// Why an instance has nothing of a prefab, which is at this path.
#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    Missing(String),
    Unusable(String),
}

impl Trouble {
    pub fn path(&self) -> &str {
        match self {
            Self::Missing(path) | Self::Unusable(path) => path,
        }
    }
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(path) => write!(f, "{path} is missing"),
            Self::Unusable(path) => {
                write!(f, "{path} cannot be used. The console says why.")
            }
        }
    }
}

/// An instance as its prefab has it, without the overrides of the link. All ids are those of
/// the world.
#[derive(Debug, Clone)]
pub struct Base {
    /// Each after its parent, the root first.
    parts: Vec<Placed>,
    places: HashMap<Uuid, usize>,
    by_at: HashMap<Vec<Uuid>, usize>,
    gone: Vec<(Vec<Uuid>, Uuid)>,
    links: Vec<Inner>,
    /// The links of the instances inside, by where they are. A variant has several there.
    links_at: HashMap<Vec<Uuid>, Vec<usize>>,
}

impl Base {
    pub(super) fn new(
        registry: &ComponentRegistry,
        parts: &[Placed],
        gone: &[(Vec<Uuid>, Uuid)],
        links: &[Inner],
    ) -> Self {
        let mut parts = parts.to_vec();
        if parts[0].data.component(TRANSFORM).is_none() {
            // The place of the instance gives it one.
            let root = std::mem::take(&mut parts[0].data);
            parts[0].data = root.with(&Transform::default());
        }
        // As the world has it: a file can leave out what has a default.
        let mut scratch = World::new();
        for part in &mut parts {
            let entity = spawn_entity(registry, &mut scratch, &part.data);
            part.data.components = registry.read(&scratch, entity);
            let _ = scratch.despawn(entity);
        }
        let ids = parts.iter().enumerate();
        let ids = ids.map(|(place, part)| (part.data.id().unwrap_or_default(), place));
        let ats = parts.iter().enumerate();
        let ats = ats.map(|(place, part)| (part.at.clone(), place));
        let mut links_at: HashMap<_, Vec<usize>> = HashMap::new();
        for (place, link) in links.iter().enumerate() {
            links_at.entry(link.at.clone()).or_default().push(place);
        }
        Self {
            places: ids.collect(),
            by_at: ats.collect(),
            parts,
            gone: gone.to_vec(),
            links: links.to_vec(),
            links_at,
        }
    }

    /// Where the part with this id is in the prefab: `at` as in [`Override`].
    pub fn at_of(&self, id: Uuid) -> Option<&[Uuid]> {
        Some(&self.parts[*self.places.get(&id)?].at)
    }

    /// The part there, without the overrides of the link.
    pub fn part(&self, at: &[Uuid]) -> Option<&EntityData> {
        Some(&self.parts[*self.by_at.get(at)?].data)
    }

    /// Those of `goes` without which an instance with the overrides `all` is as it was: the
    /// prefab has by itself what they make.
    pub fn needless<'a>(&self, all: &[Override], mut goes: Vec<&'a Override>) -> Vec<&'a Override> {
        let find = |goes: &[&Override]| {
            // What is different about a part that is removed counts, too.
            let rest = all.iter().filter(|it| it.part != Part::Entity);
            let rest = rest.filter(|it| !goes.contains(it)).cloned();
            let parts = self.with(&rest.collect::<Vec<_>>()).into_iter();
            let parts = parts.filter_map(|part| Some((part.id()?, part)));
            parts.collect::<HashMap<_, _>>()
        };
        let before = find(&[]);
        loop {
            let after = find(&goes);
            let count = goes.len();
            goes.retain(|it| {
                let there = |parts: &HashMap<Uuid, EntityData>| {
                    let part = parts.get(&self.part(&it.at)?.id()?)?;
                    value_at(part, &it.part, without_case(&it.path))
                };
                let after = there(&after);
                after == there(&before) && (after.is_some() || it.change == Change::Remove)
            });
            // One of them can be what another one is in.
            if goes.len() == count {
                return goes;
            }
        }
    }

    /// Those of `all` whose target the prefab has not, or not any more.
    pub fn unused<'a>(&self, all: &'a [Override]) -> Vec<&'a Override> {
        let mut is_used = vec![false; all.len()];
        let mut of_parts: HashMap<usize, Vec<usize>> = HashMap::new();
        for (at, it) in all.iter().enumerate() {
            if let Some(place) = self.by_at.get(&it.at) {
                of_parts.entry(*place).or_default().push(at);
            }
        }
        for (place, own) in of_parts {
            let list: Vec<_> = own.iter().map(|it| all[*it].clone()).collect();
            let used = self.changed(place, &list).1;
            own.into_iter()
                .zip(used)
                .for_each(|(at, it)| is_used[at] = it);
        }
        let unused = all.iter().zip(is_used).filter(|(_, is_used)| !is_used);
        unused.map(|(it, _)| it).collect()
    }

    /// The names on the way to the part at `at`, from below the part `from` on.
    pub fn names_to(&self, from: &[Uuid], at: &[Uuid]) -> Option<Vec<&str>> {
        let top = *self.by_at.get(from)?;
        let (mut place, mut names) = (*self.by_at.get(at)?, Vec::new());
        while place != top {
            let part = &self.parts[place].data;
            names.push(&*part.name);
            let parent = parse_id(part.parent.as_ref()?.guid.as_deref()?)?;
            place = *self.places.get(&parent)?;
        }
        names.reverse();
        Some(names)
    }

    /// The instance with `overrides`, each part after its parent.
    pub fn with(&self, overrides: &[Override]) -> Vec<EntityData> {
        let (mut parts, mut gone) = (self.parts.clone(), self.gone.clone());
        apply(&mut parts, &mut gone, overrides.to_vec());
        parts.into_iter().map(|part| part.data).collect()
    }

    fn links_at(&self, at: &[Uuid]) -> impl Iterator<Item = &Inner> {
        let there = self.links_at.get(at).into_iter().flatten();
        there.map(|link| &self.links[*link])
    }

    /// The links that this part came from, the innermost first.
    fn chain(&self, part: &Placed) -> Vec<usize> {
        let mut chain = Vec::new();
        let mut next = part.of;
        while let Some(link) = next {
            chain.push(link);
            next = self.links[link].within;
        }
        chain
    }

    /// Whether what is there came from this link.
    fn is_in(&self, link: usize, at: &[Uuid]) -> bool {
        match self.by_at.get(at) {
            Some(place) => self.chain(&self.parts[*place]).contains(&link),
            // A target that is gone goes along with the link that can still have had it.
            None => at.starts_with(&self.links[link].at),
        }
    }
}

/// The root of the instance that `entity` is a part of, itself too, and which part it is.
/// `None` for what was added to one.
pub fn part_of(world: &World, entity: Entity) -> Option<(Entity, Vec<Uuid>)> {
    let mut root = entity;
    loop {
        if let Ok(instance) = world.get::<&Instance>(root) {
            if root == entity {
                return Some((root, Vec::new()));
            }
            let base = instance.base.as_ref()?;
            return Some((root, base.at_of(id_of(world, entity)?)?.to_vec()));
        }
        root = parent_of(world, root)?;
    }
}

/// Whether one path leads to the other or through it.
fn on_one_way(a: &[Step], b: &[Step]) -> bool {
    a.iter().zip(b).all(|(a, b)| a == b)
}

/// The path of the entry, for one that ends with what the entry is of.
pub fn without_case(path: &[Step]) -> &[Step] {
    match path {
        [entry @ .., Step::Case(_)] => entry,
        path => path,
    }
}

/// One of the list of overrides, while a part is compared.
struct Entry {
    it: Override,
    /// Whether it is of the part and has its place there.
    is_used: bool,
}

impl Instance {
    /// What is different about the instance with this root: its overrides, with what the
    /// world has. One that is there stays, also if the prefab has the same value by now.
    pub fn compare(
        &self,
        registry: &ComponentRegistry,
        world: &World,
        root: Entity,
    ) -> Vec<Override> {
        let mut list = self.link.overrides.clone();
        let Some(base) = &self.base else {
            return list;
        };
        let there = base.entities(world, root);
        for (place, part) in base.parts.iter().enumerate() {
            let is_removed = |it: &Override| it.has_target(&part.at, &Part::Entity, &[]);
            if let Some(entity) = there.get(&place) {
                list.retain(|it| !is_removed(it));
                base.compare_into(registry, world, *entity, place, &mut list);
                continue;
            }
            // Those below it went with it.
            let parent = part.data.parent.as_ref();
            let parent = parent.and_then(|it| parse_id(it.guid.as_deref()?));
            let parent = parent.and_then(|id| base.places.get(&id));
            let is_topmost = parent.is_some_and(|parent| there.contains_key(parent));
            if is_topmost && !list.iter().any(is_removed) {
                list.push(Override {
                    at: part.at.clone(),
                    part: Part::Entity,
                    path: Vec::new(),
                    change: Change::Remove,
                    unknown: Vec::new(),
                });
            }
        }
        list
    }

    /// As [`compare`](Self::compare), for the part that is `entity` alone.
    pub fn compare_part(
        &self,
        registry: &ComponentRegistry,
        world: &World,
        entity: Entity,
        at: &[Uuid],
    ) -> Vec<Override> {
        let mut list = self.link.overrides.clone();
        if let Some((base, place)) =
            (self.base.as_ref()).and_then(|base| Some((base, *base.by_at.get(at)?)))
        {
            base.compare_into(registry, world, entity, place, &mut list);
        }
        list
    }

    /// Ends the overrides at, above and below this place that have the value of the prefab:
    /// somebody has just set it.
    pub fn settle(&self, at: &[Uuid], part: &Part, path: &[Step], list: &mut Vec<Override>) {
        let Some(data) = self.base.as_ref().and_then(|base| base.part(at)) else {
            return;
        };
        list.retain(|it| {
            let is_named = it.at == at && it.part == *part && on_one_way(&it.path, path);
            let is_same = match (&it.change, &it.part) {
                (Change::Set(value), Part::Name) => value.as_text() == Some(&data.name),
                (Change::Set(value) | Change::Add(value), Part::Component(key)) => {
                    let there = data.component(key).and_then(|there| there.at(&it.path));
                    there == Some(value)
                }
                _ => false,
            };
            !(is_named && is_same)
        });
    }

    /// The overrides whose target the prefab has not, or not any more.
    pub fn unused(&self) -> Vec<&Override> {
        let base = self.base.iter();
        base.flat_map(|base| base.unused(&self.link.overrides))
            .collect()
    }

    /// The overrides of the part at `at` that the prefab has a place for.
    pub fn used_at(&self, at: &[Uuid]) -> Vec<Override> {
        let own = self.link.overrides.iter().filter(|it| it.at == at);
        let own: Vec<Override> = own.cloned().collect();
        let base = self.base.as_ref().filter(|_| !own.is_empty());
        let Some((base, place)) = base.and_then(|base| Some((base, *base.by_at.get(at)?))) else {
            return Vec::new();
        };
        let used = base.changed(place, &own).1;
        let used = own.into_iter().zip(used).filter(|(_, is_used)| *is_used);
        used.map(|(it, _)| it).collect()
    }

    /// The overrides that nothing has any more once it is [unlinked](unlinked).
    pub fn lost_when_unlinked(&self) -> Vec<&Override> {
        let mut unused = self.unused();
        if let Some(base) = &self.base {
            // Those that are there: one that was taken out is no instance afterwards.
            let left = base.with(&self.link.overrides);
            let left: HashSet<_> = left.into_iter().filter_map(|part| part.guid).collect();
            let is_there = |link: &Inner| {
                let part = base.part(&link.at).and_then(|part| part.guid.as_ref());
                part.is_some_and(|id| left.contains(id))
            };
            let links = base.links.iter().enumerate();
            let links = links.filter(|(_, link)| link.within.is_none() && is_there(link));
            let links: Vec<_> = links.map(|(link, _)| link).collect();
            unused.retain(|it| !links.iter().any(|link| base.is_in(*link, &it.at)));
        }
        unused
    }

    /// Whether its prefab, or one inside that, has nothing for it: what is missing then can
    /// come back.
    pub(super) fn is_incomplete(&self) -> bool {
        let base = self.base.as_ref();
        base.is_none_or(|base| base.links.iter().any(|it| !it.is_there))
    }

    /// The prefab that the part at `at` is an instance of, inside that of this one, and the
    /// one that says so.
    pub fn prefab_at(&self, at: &[Uuid]) -> Option<(&str, &str)> {
        let base = self.base.as_ref()?;
        let inner = base.links_at(at).next()?;
        let around = inner.within.map_or(&self.link, |it| &base.links[it].link);
        Some((&inner.link.prefab, &around.prefab))
    }

    /// Why the instance at `at`, which is this one or one inside it, has nothing of its
    /// prefab, or of the one that this is a variant of.
    pub fn trouble_at(&self, at: &[Uuid]) -> Option<Trouble> {
        let own = (at.is_empty() && self.base.is_none()).then_some(&self.link);
        let links = self.base.iter().flat_map(|base| base.links_at(at));
        let mut lost = links.filter(|it| !it.is_there);
        let path = &own.or_else(|| Some(&lost.next()?.link))?.prefab;
        Some(match self.files.get(&clean(path)) {
            Some(Some(_)) => Trouble::Unusable(path.clone()),
            _ => Trouble::Missing(path.clone()),
        })
    }
}

impl Base {
    /// Of the parts that are in the world, by their places in `parts`.
    pub fn entities(&self, world: &World, root: Entity) -> HashMap<usize, Entity> {
        let mut found = HashMap::from([(0, root)]);
        let mut open = children_of(world, root);
        while let Some(entity) = open.pop() {
            let place = id_of(world, entity).and_then(|id| self.places.get(&id));
            found.extend(place.map(|place| (*place, entity)));
            open.extend(children_of(world, entity));
        }
        found
    }

    /// The part with `overrides`, which are all of it, and which of them had a place.
    fn changed(&self, place: usize, overrides: &[Override]) -> (EntityData, Vec<bool>) {
        let mut data = self.parts[place].data.clone();
        let mut is_used = vec![false; overrides.len()];
        let mut turns: Vec<usize> = (0..overrides.len()).collect();
        turns.sort_by_cached_key(|turn| order(&overrides[*turn]));
        for turn in turns {
            let it = &overrides[turn];
            is_used[turn] = it.part == Part::Entity || change_part(&mut data, it.clone());
        }
        (data, is_used)
    }

    /// Takes out what had no place in the part before and has one now, such as a field of a
    /// component that somebody has just added: what is there counts.
    fn drop_revived(&self, place: usize, entries: &mut Vec<Entry>) {
        let at = &self.parts[place].at;
        if entries.iter().all(|it| it.is_used || it.it.at != *at) {
            return;
        }
        let own = entries.iter().filter(|it| it.it.at == *at);
        let own: Vec<Override> = own.map(|it| it.it.clone()).collect();
        let mut is_used = self.changed(place, &own).1.into_iter();
        entries.retain(|it| it.it.at != *at || is_used.next() != Some(true) || it.is_used);
    }

    fn compare_into(
        &self,
        registry: &ComponentRegistry,
        world: &World,
        entity: Entity,
        place: usize,
        list: &mut Vec<Override>,
    ) {
        let part = &self.parts[place];
        let own: Vec<Override> = list.iter().filter(|it| it.at == part.at).cloned().collect();
        let changed;
        let (expected, mut is_used) = match own.is_empty() {
            true => (&part.data, Vec::new()),
            false => {
                let (data, is_used) = self.changed(place, &own);
                changed = data;
                (&changed, is_used)
            }
        };
        let now = registry.read(world, entity);
        let mut now = EntityData {
            components: now,
            ..EntityData::default()
        };
        now.name = match world.get::<&crate::engine::ecs::Name>(entity) {
            Ok(name) => name.0.clone(),
            Err(_) => expected.name.clone(),
        };
        let is_root = part.at.is_empty();
        if is_root {
            // These are the instance's own.
            now.name.clone_from(&expected.name);
            let expected = expected.component(TRANSFORM);
            match (now.component_mut(TRANSFORM), expected) {
                (Some(now), Some(expected)) => {
                    for key in ["position", "rotation"] {
                        if let Some(value) = expected.field(key) {
                            now.set(key, value.clone());
                        }
                    }
                }
                (None, Some(expected)) => {
                    now.components.push((TRANSFORM.into(), expected.clone()));
                }
                _ => {}
            }
        }
        let is_same = expected.name == now.name
            && expected.components.len() == now.components.len()
            && (expected.components.iter()).all(|(key, value)| now.component(key) == Some(value));
        if is_same {
            return;
        }

        is_used.reverse();
        let mut entries: Vec<Entry> = std::mem::take(list)
            .into_iter()
            .map(|it| Entry {
                is_used: it.at == part.at && is_used.pop() == Some(true),
                it,
            })
            .collect();
        let compared = Compared {
            at: &part.at,
            base: &part.data,
            now: &now,
        };
        if expected.name != now.name {
            compared.note(&Part::Name, &[], &mut entries);
        }
        let gone = expected.components.iter();
        let gone = gone.filter(|(key, _)| now.component(key).is_none());
        for (key, _) in gone.chain(&now.components) {
            let whole = Part::Component(key.clone());
            match (expected.component(key), now.component(key)) {
                (Some(old), Some(new)) => {
                    for put in old.changes_to(new) {
                        if !matches!(put.new, schema::New::Moved { .. }) {
                            compared.note(&whole, &put.path, &mut entries);
                        }
                    }
                }
                _ => compared.note(&whole, &[], &mut entries),
            }
        }
        self.drop_revived(place, &mut entries);
        *list = entries.into_iter().map(|entry| entry.it).collect();
    }
}

/// A part whose overrides are looked for.
struct Compared<'a> {
    at: &'a [Uuid],
    base: &'a EntityData,
    now: &'a EntityData,
}

fn value_at(data: &EntityData, part: &Part, path: &[Step]) -> Option<Value> {
    match part {
        Part::Name => Some(Value::Text(data.name.clone())),
        Part::Component(key) => data.component(key)?.at(path).cloned(),
        Part::Entity => None,
    }
}

impl Compared<'_> {
    /// Something at `path` is not as the base and the overrides have it.
    fn note(&self, part: &Part, path: &[Step], entries: &mut Vec<Entry>) {
        let is_own =
            |entry: &Entry| entry.is_used && entry.it.at == self.at && entry.it.part == *part;
        // An entry of a map that can be of several kinds is one value.
        let entry_end = path
            .windows(2)
            .position(|steps| matches!(steps, [Step::Key(_), Step::Case(_)]));
        let place = entry_end.map_or(path, |at| &path[..=at]);

        // What was set as a whole stays that.
        let covers = |entry: &&mut Entry| {
            is_own(entry)
                && entry.it.change != Change::Remove
                && path.starts_with(&entry.it.path)
                && value_at(self.now, part, &entry.it.path).is_some()
        };
        let covering = entries.iter_mut().filter(covers);
        if let Some(entry) = covering.max_by_key(|entry| entry.it.path.len()) {
            if let Some(new) = value_at(self.now, part, &entry.it.path) {
                entry.it.change = match entry.it.change {
                    Change::Add(_) => Change::Add(new),
                    _ => Change::Set(new),
                };
            }
            let length = entry.it.path.len();
            entries.retain(|entry| {
                let is_inside = entry.it.path.len() > length && entry.it.path.starts_with(path);
                !(is_own(entry) && is_inside)
            });
            return;
        }

        entries.retain(|entry| !(is_own(entry) && entry.it.path.starts_with(place)));
        let mut found = Vec::new();
        if !self.differences(part, place, &mut found) {
            // A field that the prefab's component has no place for.
            entries.retain(|entry| !is_own(entry));
            found = Vec::new();
            if let Some(whole) = value_at(self.now, part, &[]) {
                found.push((Vec::new(), Change::Add(whole)));
            }
        }
        for (path, change) in found {
            if self.at.is_empty() && is_of_the_place(part, &path) {
                continue;
            }
            // One that had no place until now can have the same target.
            let same = |entry: &&mut Entry| entry.it.has_target(self.at, part, &path);
            match entries.iter_mut().find(same) {
                Some(entry) => (entry.it.change, entry.is_used) = (change, true),
                None => entries.push(Entry {
                    is_used: true,
                    it: Override {
                        at: self.at.to_vec(),
                        part: part.clone(),
                        path,
                        change,
                        unknown: Vec::new(),
                    },
                }),
            }
        }
    }

    /// The overrides that make what the base has at `path` to what is there now. `false` if
    /// none can.
    fn differences(
        &self,
        part: &Part,
        path: &[Step],
        found: &mut Vec<(Vec<Step>, Change)>,
    ) -> bool {
        let old = value_at(self.base, part, path);
        let new = value_at(self.now, part, path);
        if old == new {
            return true;
        }
        if *part == Part::Name {
            found.extend(new.map(|new| (Vec::new(), Change::Set(new))));
            return true;
        }
        let is_entry = matches!(path.last(), Some(Step::Key(_)));
        let is_raw = |value: &Option<Value>| matches!(value, Some(Value::Raw(_)));
        if is_entry && (is_raw(&old) || is_raw(&new)) {
            // A path has to name the kind of an entry, and nobody knows this one's.
            return false;
        }
        let of_entry = |value: &Value| {
            let mut path = path.to_vec();
            if let (true, Value::Choice(case, _)) = (is_entry, value) {
                path.push(Step::Case(case.clone()));
            }
            path
        };
        if let (Some(old), Some(new)) = (&old, &new) {
            let is_choice = matches!((old, new), (Value::Choice(..), Value::Choice(..)));
            if !(is_entry && is_choice) {
                for put in old.changes_to(new) {
                    if matches!(put.new, schema::New::Moved { .. }) {
                        continue;
                    }
                    if put.path.is_empty() {
                        let new = new.clone();
                        found.push(match path.is_empty() {
                            true => (Vec::new(), Change::Add(new)),
                            false => (path.to_vec(), Change::Set(new)),
                        });
                        continue;
                    }
                    let mut below = path.to_vec();
                    below.extend(put.path);
                    let entry = below
                        .windows(2)
                        .position(|steps| matches!(steps, [Step::Key(_), Step::Case(_)]));
                    if let Some(entry) = entry {
                        below.truncate(entry + 1);
                    }
                    if !found.iter().any(|(path, _)| path.starts_with(&below))
                        && !self.differences(part, &below, found)
                    {
                        return false;
                    }
                }
                return true;
            }
        }
        match (old, new) {
            (None, Some(new)) if path.is_empty() => found.push((Vec::new(), Change::Add(new))),
            (None, Some(_)) if !is_entry => return false,
            (old, new) => {
                let old_path = old.as_ref().map(of_entry);
                let new_path = new.as_ref().map(of_entry);
                if let Some(old) = old_path.filter(|old| Some(old) != new_path.as_ref()) {
                    found.push((old, Change::Remove));
                }
                if let (Some(path), Some(new)) = (new_path, new) {
                    found.push((path, Change::Set(new)));
                }
            }
        }
        true
    }
}

/// The instance with this root as plain entities, but for the instances inside its prefab,
/// which are links of their own now. All keep their ids.
pub fn unlinked(registry: &ComponentRegistry, world: &World, root: Entity) -> Vec<EntityData> {
    let mut walk = Walk {
        registry,
        world,
        found: Vec::new(),
    };
    walk.with_host(root, |walk, host| walk.visit(root, Some(host), None));
    walk.found
}

/// What a file has for the entities of a world: a link for each instance.
pub(super) struct Walk<'a> {
    pub registry: &'a ComponentRegistry,
    pub world: &'a World,
    pub found: Vec<EntityData>,
}

/// The instance that an entity is below.
struct Host<'a> {
    base: &'a Base,
    /// What is different about it by now.
    overrides: Vec<Override>,
    /// The links in the prefab that are not one entity here, but what they stand for.
    open: HashSet<usize>,
}

/// The link that has been found last, above an entity.
#[derive(Clone, Copy)]
struct Inside {
    id: Uuid,
    /// One in the prefab, or the instance itself.
    link: Option<usize>,
}

/// The [ids](Link::ids) for a link with this id: those of the parts that are known, and of
/// those that are changed. While a prefab is missing, only that says that there are some.
fn with_changed(
    mut ids: Vec<(Uuid, Vec<Uuid>)>,
    own: Uuid,
    overrides: &[Override],
) -> Vec<(Uuid, Vec<Uuid>)> {
    let changed = overrides.iter();
    ids.extend(changed.map(|it| (id_in(own, &it.at), it.at.clone())));
    ids.retain(|(_, at)| !at.is_empty());
    ids.sort();
    ids.dedup();
    ids
}

impl Walk<'_> {
    /// `entity` and all that is below it. A part of an instance is a plain entity here, and
    /// an instance inside the prefab is one of its own.
    pub fn subtree(&mut self, entity: Entity) {
        let world = self.world;
        let part = part_of(world, entity).filter(|(root, _)| *root != entity);
        let Some((root, at)) = part else {
            return self.visit(entity, None, None);
        };
        self.with_host(root, |walk, host| {
            let part = &host.base.parts[host.base.by_at[&at]];
            let chain = host.base.chain(part).into_iter();
            host.open = chain.filter(|it| host.base.links[*it].at != at).collect();
            walk.visit(entity, Some(host), None);
        });
    }

    fn with_host(&mut self, root: Entity, found: impl FnOnce(&mut Self, &mut Host)) {
        let world = self.world;
        let Ok(instance) = world.get::<&Instance>(root) else {
            return;
        };
        if let Some(base) = &instance.base {
            let mut host = Host {
                overrides: instance.compare(self.registry, world, root),
                base,
                open: HashSet::new(),
            };
            found(self, &mut host);
        }
    }

    fn visit(&mut self, entity: Entity, host: Option<&Host>, inside: Option<Inside>) {
        let world = self.world;
        // They are of the game, and in no file.
        if (world.get::<&game_shared::components::NetProxy>(entity)).is_ok() {
            return;
        }
        let id = id_of(world, entity).unwrap_or_default();
        let part = host.and_then(|host| {
            let place = *host.base.places.get(&id)?;
            Some((host, &host.base.parts[place]))
        });
        if let Some((host, part)) = part {
            let chain = host.base.chain(part);
            let is_said = |it: Inside| it.link.is_none_or(|link| chain.contains(&link));
            if inside.is_some_and(is_said) {
                return self.below(entity, Some(host), inside);
            }
            let closed = chain.iter().rev().find(|it| !host.open.contains(it));
            let link = closed.map(|link| self.inner(host, *link, entity));
            let closed = closed.map(|link| Inside {
                id,
                link: Some(*link),
            });
            self.found(entity, link, inside);
            return self.below(entity, Some(host), closed);
        }
        let Ok(instance) = world.get::<&Instance>(entity) else {
            self.found(entity, None, inside);
            return self.below(entity, None, None);
        };
        let overrides = instance.compare(self.registry, world, entity);
        let mut link = Link {
            prefab: instance.link.prefab.clone(),
            overrides,
            ..Link::default()
        };
        (link.position, link.rotation) = self.place(entity);
        let own = &instance.link;
        let mut ids = own.ids.clone();
        if let Some(base) = &instance.base {
            let parts = base.places.iter();
            let parts = parts.map(|(id, place)| (*id, base.parts[*place].at.clone()));
            let gone = base.gone.iter().map(|(at, id)| (*id, at.clone()));
            ids.extend(parts.chain(gone));
        }
        link.ids = with_changed(ids, id, &link.overrides);
        if instance.base.is_none() {
            // Nobody knows what the prefab has there. One that was moved says it.
            link.position = link
                .position
                .filter(|it| own.position.is_some() || *it != Vec3::ZERO);
            link.rotation = link
                .rotation
                .filter(|it| own.rotation.is_some() || *it != Quat::IDENTITY);
        }
        self.found(entity, Some(link), inside);
        let host = instance.base.as_ref().map(|base| Host {
            base,
            overrides: Vec::new(),
            open: HashSet::new(),
        });
        self.below(entity, host.as_ref(), Some(Inside { id, link: None }));
    }

    fn below(&mut self, entity: Entity, host: Option<&Host>, inside: Option<Inside>) {
        for child in children_of(self.world, entity) {
            self.visit(child, host, inside);
        }
    }

    fn found(&mut self, entity: Entity, link: Option<Link>, inside: Option<Inside>) {
        let is_link = link.is_some();
        let mut data = EntityData::of(self.registry, self.world, entity, !is_link);
        data.link = link;
        if let (Some(inside), Some(parent)) = (inside, &mut data.parent) {
            // The parent is a part, which its prefab can lose.
            let instance = Some(inside.id.to_string());
            if parent.instance.is_none() && parent.guid != instance {
                parent.instance = instance;
            }
        }
        self.found.push(data);
    }

    fn place(&self, entity: Entity) -> (Option<Vec3>, Option<Quat>) {
        let transform = self.world.get::<&Transform>(entity).ok();
        transform.map_or((None, None), |it| (Some(it.position), Some(it.rotation)))
    }

    /// The link that `entity` is the root of, with all that the links around it change.
    fn inner(&self, host: &Host, link: usize, entity: Entity) -> Link {
        let base = host.base;
        let inner = &base.links[link];
        let mut overrides = inner.link.overrides.clone();
        let mut around = inner.within;
        loop {
            let (above, list) = match around {
                Some(link) => (&base.links[link].at[..], &base.links[link].link.overrides),
                None => (&[][..], &host.overrides),
            };
            for it in list {
                let at = [above, &it.at].concat();
                if !base.is_in(link, &at) {
                    continue;
                }
                let new = Override {
                    at: at[inner.at.len()..].to_vec(),
                    ..it.clone()
                };
                // The world has its place.
                if new.is_of_the_place() {
                    continue;
                }
                overrides.retain(|old| {
                    let is_same = old.at == new.at && old.part == new.part;
                    !(is_same && old.path.starts_with(&new.path))
                });
                overrides.push(new);
            }
            match around {
                Some(link) => around = base.links[link].within,
                None => break,
            }
        }
        let parts = base
            .parts
            .iter()
            .filter(|part| base.chain(part).contains(&link));
        let parts = parts.map(|part| (part.data.id().unwrap_or_default(), &part.at));
        let gone = base.gone.iter().map(|(at, id)| (*id, at));
        let gone = gone.filter(|(_, at)| at.starts_with(&inner.at));
        let ids = parts.chain(gone);
        let ids = ids.map(|(id, at)| (id, at[inner.at.len()..].to_vec()));
        let own = id_of(self.world, entity).unwrap_or_default();
        let ids = with_changed(ids.collect(), own, &overrides);
        let (position, rotation) = self.place(entity);
        Link {
            prefab: inner.link.prefab.clone(),
            position,
            rotation,
            overrides,
            ids,
        }
    }
}
