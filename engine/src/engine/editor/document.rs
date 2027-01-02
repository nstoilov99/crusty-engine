//! The scene as the editor edits it: its world, and the order of what is at the
//! top of it, and its folders.

use hecs::{Component, Entity, World};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use super::commands::CommandHistory;
use super::ground_edits::{GroundEdits, LINE, OBJECTS_ARE_SAVED};
use super::paint_edits::{self, PaintEdits};
use crate::engine::assets::asset_source::AssetFiles;
use crate::engine::ecs::components::{EditorHidden, EditorLocked, EntityGuid, Name};
use crate::engine::ecs::guid::{ids_in, object_by_id, objects_by_id};
use crate::engine::ecs::hierarchy::{
    can_set_parent, children_of, despawn_recursive, has_all_roots, id_of, remove_parent,
    roots_in_order, set_parent, Children, MissingParent, NotInScene, Parent,
};
use crate::engine::ecs::ComponentRegistry;
use crate::engine::scene::editor_data::{EditorData, Flag, OutlinerEdit};
use crate::engine::scene::instance::{part_of, Instance};
use crate::engine::scene::links::{resolve_links_in, Resolved};
use crate::engine::scene::scene_serializer::spawn_subtrees;
use crate::engine::scene::{is_prefab, EntityData};

/// The entities without a parent, in the order that the hierarchy shows and a
/// save writes, what is for the editor only, and the ground of its world.
#[derive(Debug, Default)]
pub struct Roots {
    order: Vec<Entity>,
    /// How many ids there were when [`SceneDocument::sync`] last looked for two
    /// objects with one. A swap in one frame that leaves the number as it was is
    /// not noticed before it changes.
    ids: u32,
    editor: EditorData,
    /// Whether the entities have the marks of `editor` as it is now.
    is_marked: bool,
    /// Those that have one.
    marked: Vec<Entity>,
    ground: GroundEdits,
    paint: PaintEdits,
}

impl Roots {
    pub fn new(order: Vec<Entity>) -> Self {
        Self::with(order, EditorData::default())
    }

    /// Of a scene that was read.
    pub fn with(order: Vec<Entity>, editor: EditorData) -> Self {
        Self {
            order,
            editor,
            ..Self::default()
        }
    }

    /// After Play. The ground did not go away, so it is not in the text that was kept.
    pub(super) fn put_back(&mut self, order: Vec<Entity>, editor: EditorData) {
        let ground = std::mem::take(&mut self.ground);
        let paint = std::mem::take(&mut self.paint);
        *self = Self {
            ground,
            paint,
            ..Self::with(order, editor)
        };
    }

    /// Whether the files of its world do not have all of its heights and paint.
    pub fn has_unsaved_ground(&self) -> bool {
        self.ground.is_unsaved() || self.paint.is_unsaved()
    }

    /// That, to be put after the text of the scene in its copy, and whether its file has all of
    /// its objects. The history knows of steps after which all is as it was, too.
    pub fn ground_text(&self, history: &CommandHistory) -> String {
        let ground = self.ground.to_text() + &self.paint.to_text();
        let is_unsaved = history.is_dirty() || !ground.is_empty();
        match is_unsaved && history.has_saved_objects() {
            true => format!("\n{OBJECTS_ARE_SAVED}{ground}"),
            false => ground,
        }
    }

    /// Whether the text of a copy says so. Somebody else may have changed them since.
    pub fn are_objects_saved(text: &str) -> bool {
        let is_ground = |line: &&str| line.starts_with(LINE) || line.starts_with(paint_edits::LINE);
        text.lines().rev().find(|line| !is_ground(line)) == Some(OBJECTS_ARE_SAVED)
    }

    pub fn ground(&self) -> &GroundEdits {
        &self.ground
    }

    pub fn ground_mut(&mut self) -> &mut GroundEdits {
        &mut self.ground
    }

    pub fn paint(&self) -> &PaintEdits {
        &self.paint
    }

    pub fn paint_mut(&mut self) -> &mut PaintEdits {
        &mut self.paint
    }

    pub fn editor(&self) -> &EditorData {
        &self.editor
    }

    /// Makes one change of what is for the editor only. Returns what undoes it.
    pub(super) fn edit(&mut self, change: OutlinerEdit) -> OutlinerEdit {
        self.is_marked = false;
        self.editor.set(change)
    }

    pub(super) fn show_all(&mut self) {
        self.is_marked = false;
        self.editor.show_all();
    }

    pub(super) fn change_ids(&mut self, new: impl Fn(Uuid) -> Option<Uuid>) {
        self.is_marked = false;
        self.editor.change_ids(new);
    }

    pub fn order(&self) -> &[Entity] {
        &self.order
    }

    /// Drops what is a root no more, and adds the new ones at the end.
    pub fn sync(&mut self, world: &World) {
        if !has_all_roots(world, &self.order) {
            self.order = roots_in_order(world, &self.order);
            // Folders are for roots only.
            self.is_marked = false;
        }
    }
}

/// Where an entity is in the tree.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Place {
    pub parent: Option<Uuid>,
    /// Among its siblings, itself and the prefab's own not counted: those come first. More
    /// than there are is the end.
    pub index: usize,
    /// The folder that it is in, without a parent.
    pub folder: Option<Uuid>,
    /// The parent that its file names, if that is not there.
    pub missing: Option<MissingParent>,
    /// For a parent that is a part of an instance: what the file is to name when the prefab
    /// has lost it by then. The entity goes below the root of the instance.
    pub if_lost: Option<MissingParent>,
}

/// Where a row of the hierarchy is dropped, seen from the row under it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DropMode {
    /// Before it, with the same parent.
    InsertAbove,
    /// Its last child.
    MakeChild,
    /// After it, with the same parent.
    InsertBelow,
}

/// Where rows of the hierarchy are dropped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DropTarget {
    Row(Entity, DropMode),
    /// The end of a folder, or of what is in none.
    Folder(Option<Uuid>),
}

/// Whether something that is dropped there would not stay there, as what a prefab has below
/// one of its objects comes first.
pub fn is_between_parts(world: &World, target: Entity, mode: DropMode) -> bool {
    let after = || {
        let parent = world.get::<&Parent>(target).ok()?.0;
        let mut children = children_of(world, parent).into_iter();
        children.find(|it| *it == target)?;
        children.next()
    };
    let next = match mode {
        DropMode::MakeChild => None,
        DropMode::InsertAbove => Some(target),
        DropMode::InsertBelow => after(),
    };
    let part = next.and_then(|it| Some((it, part_of(world, it)?.0)));
    part.is_some_and(|(it, root)| it != root)
}

pub struct SceneDocument<'a> {
    pub world: &'a mut World,
    pub roots: &'a mut Roots,
    pub registry: &'a ComponentRegistry,
    /// Where the prefabs are.
    pub files: &'a AssetFiles,
    /// Its own file among those. Empty for one that has none yet.
    pub path: &'a str,
}

/// Those that something new in the scene cannot have. Folders are marked by their ids, too.
pub(crate) fn taken_ids(world: &World, editor: &EditorData) -> HashSet<Uuid> {
    let folders = editor.folders().keys().copied();
    ids_in(world).into_iter().chain(folders).collect()
}

impl SceneDocument<'_> {
    /// Takes in what else has changed the world. Every entity of the scene has
    /// an id of its own from here on: an edit holds ids, and so does the file.
    pub fn sync(&mut self) {
        let mut query = (self.world.query::<()>())
            .without::<&EntityGuid>()
            .without::<&NotInScene>();
        let without: Vec<Entity> = query.iter().map(|(entity, ())| entity).collect();
        drop(query);
        if !without.is_empty() {
            let mut taken = self.taken_ids();
            for entity in without {
                let _ = (self.world).insert_one(entity, EntityGuid::fresh(&mut taken));
            }
        }
        // A plugin may spawn a copy with the id of the original. Looking for that
        // is dear in a large scene, so only when there are more or fewer.
        let ids = self.world.query::<&EntityGuid>().iter().len() as u32;
        if ids != self.roots.ids {
            self.roots.ids = ids;
            self.roots.is_marked = false;
            self.part_twins();
        }
        self.roots.sync(self.world);
        // Another entity can have come in the place of one, with its id.
        let mut marked = self.roots.marked.iter();
        if marked.any(|it| !self.world.contains(*it)) {
            self.roots.is_marked = false;
        }
        self.apply_flags();
    }

    /// Gives [the marks](EditorHidden) to what is hidden or locked, and to no other.
    pub fn apply_flags(&mut self) {
        if std::mem::replace(&mut self.roots.is_marked, true) {
            return;
        }
        let mut marked = self.apply_flag(Flag::Hidden, EditorHidden);
        marked.extend(self.apply_flag(Flag::Locked, EditorLocked));
        self.roots.marked = marked;
    }

    fn apply_flag<Mark: Component + Copy>(&mut self, flag: Flag, mark: Mark) -> Vec<Entity> {
        let editor = &self.roots.editor;
        let mut wanted: HashSet<Entity> = HashSet::new();
        if !editor.flagged(flag).is_empty() {
            let marked = objects_by_id(self.world, |id| editor.has(flag, id.0));
            wanted.extend(marked.into_values());
            let is_in = |it: &&Entity| editor.folder_has(flag, self.folder_of(**it));
            wanted.extend(self.roots.order.iter().filter(is_in));
        }
        let now: HashSet<Entity> = {
            let mut now = self.world.query::<()>().with::<&Mark>();
            now.iter().map(|(entity, ())| entity).collect()
        };
        for entity in now.difference(&wanted) {
            let _ = self.world.remove_one::<Mark>(*entity);
        }
        for entity in wanted.difference(&now) {
            let _ = self.world.insert_one(*entity, mark);
        }
        wanted.into_iter().collect()
    }

    /// The folder of a root.
    pub fn folder_of(&self, root: Entity) -> Option<Uuid> {
        self.roots.editor.folder_of(id_of(self.world, root)?)
    }

    /// Of the objects with one id, the one that was there first keeps it. A folder gets another
    /// one: nothing but this list knows it by that, while a prefab knows its parts.
    fn part_twins(&mut self) {
        let mut all: Vec<(Entity, Uuid)> = Vec::new();
        for (entity, guid) in self.world.query::<&EntityGuid>().iter() {
            all.push((entity, guid.0));
        }
        all.sort_by_key(|(entity, _)| entity.id());
        let (entities, mut taken) = (self.ids(), self.taken_ids());
        let folders = self.roots.editor.folders().keys();
        let twins: Vec<Uuid> = folders
            .filter(|folder| entities.contains(*folder))
            .copied()
            .collect();
        for folder in twins {
            let new = EntityGuid::fresh(&mut taken).0;
            self.roots.editor.change_folder_id(folder, new);
        }
        let mut taken: HashSet<Uuid> = self.roots.editor.folders().keys().copied().collect();
        all.retain(|(_, id)| !taken.insert(*id));
        for (entity, _) in all {
            let _ = (self.world).insert_one(entity, EntityGuid::fresh(&mut taken));
        }
    }

    pub fn find(&self, id: Uuid) -> Option<Entity> {
        object_by_id(self.world, &EntityGuid(id))
    }

    /// Of several, with one look at the scene.
    pub fn find_all(&self, ids: &HashSet<Uuid>) -> HashMap<Uuid, Entity> {
        let found = objects_by_id(self.world, |id| ids.contains(&id.0));
        found.into_iter().map(|(id, it)| (id.0, it)).collect()
    }

    pub fn ids(&self) -> HashSet<Uuid> {
        ids_in(self.world)
    }

    /// Those that something new cannot have.
    pub fn taken_ids(&self) -> HashSet<Uuid> {
        taken_ids(self.world, &self.roots.editor)
    }

    fn siblings(&self, parent: Option<Entity>) -> Vec<Entity> {
        match parent {
            None => self.roots.order.clone(),
            Some(parent) => children_of(self.world, parent),
        }
    }

    pub fn place_of(&self, entity: Entity) -> Option<Place> {
        let parent = self.world.get::<&Parent>(entity).ok().map(|p| p.0);
        let index = self.siblings(parent).iter().position(|&e| e == entity)?;
        let missing = self.world.get::<&MissingParent>(entity);
        Some(Place {
            missing: missing.ok().map(|m| (*m).clone()),
            folder: self.folder_of(entity).filter(|_| parent.is_none()),
            ..self.below(parent, index)
        })
    }

    /// The place after `entity`, for a copy of it.
    pub fn after(&self, entity: Entity) -> Place {
        let parent = self.world.get::<&Parent>(entity).ok().map(|p| p.0);
        let at = self.siblings(parent).iter().position(|&e| e == entity);
        Place {
            folder: self.folder_of(entity).filter(|_| parent.is_none()),
            ..self.below(parent, at.map_or(0, |at| at + 1))
        }
    }

    /// The one root of a prefab that is open in a tab of its own. None in a scene.
    pub fn prefab_root(&self) -> Option<Entity> {
        let root = self.roots.order.first().copied();
        root.filter(|_| is_prefab(self.path))
    }

    /// The end of what is under `parent`, or of the roots. In a prefab that is what is under
    /// its root.
    pub fn end_of(&self, parent: Option<Entity>) -> Place {
        let parent = parent.or_else(|| self.prefab_root());
        self.below(parent, self.siblings(parent).len())
    }

    fn below(&self, parent: Option<Entity>, index: usize) -> Place {
        let id = parent.and_then(|p| id_of(self.world, p));
        let part = parent.and_then(|p| part_of(self.world, p));
        let instance = part.filter(|(root, _)| Some(*root) != parent);
        let own = parent.map_or(0, |p| self.own_children(p, &children_of(self.world, p)));
        Place {
            parent: id,
            index: index.saturating_sub(own),
            folder: None,
            missing: None,
            if_lost: instance.map(|(root, _)| {
                let name = parent.and_then(|p| self.world.get::<&Name>(p).ok());
                MissingParent {
                    name: name.map(|name| name.0.clone()).unwrap_or_default(),
                    guid: id.map(|id| id.to_string()),
                    instance: id_of(self.world, root).map(|id| id.to_string()),
                }
            }),
        }
    }

    /// Where `source` would go, if that is another place than it has.
    pub fn drop_place(&self, source: Entity, target: Entity, mode: DropMode) -> Option<Place> {
        let moves = self.drop_places(&[source], DropTarget::Row(target, mode));
        moves.into_iter().next().map(|(_, place)| place)
    }

    /// Where `sources` would go, next to each other and in this order, for
    /// [a command](super::MoveCommand::all). None if they are there already.
    pub fn drop_places(&self, sources: &[Entity], target: DropTarget) -> Vec<(Uuid, Place)> {
        let Some((parent, folder, index)) = self.place_by(sources, target) else {
            return Vec::new();
        };
        let id = parent.and_then(|it| id_of(self.world, it));
        let mut now = self.siblings(parent);
        // The one that the next goes after.
        let mut before = index.checked_sub(1).and_then(|at| {
            let others = now.iter().filter(|it| !sources.contains(it));
            others.copied().nth(at)
        });
        let mut moves = Vec::new();
        let mut is_new = false;
        for &source in sources {
            let Some((own, old)) = id_of(self.world, source).zip(self.place_of(source)) else {
                continue;
            };
            let was = now.iter().position(|it| *it == source);
            now.retain(|it| *it != source);
            let index = before.and_then(|before| now.iter().position(|it| *it == before));
            let index = index.map_or(0, |at| at + 1);
            now.insert(index, source);
            before = Some(source);
            // A part stays, which the command says.
            let is_part = part_of(self.world, source).is_some_and(|(root, _)| root != source);
            is_new |= is_part || was != Some(index) || old.folder != folder;
            let place = Place {
                folder,
                // Another place below the same one, or among the roots, says nothing about it.
                missing: old.missing.filter(|_| id == old.parent),
                ..self.below(parent, index)
            };
            moves.push((own, place));
        }
        if is_new {
            moves
        } else {
            Vec::new()
        }
    }

    /// The place for something new that is dropped there.
    pub fn new_place(&self, target: DropTarget) -> Option<Place> {
        let (parent, folder, index) = self.place_by(&[], target)?;
        Some(Place {
            folder,
            ..self.below(parent, index)
        })
    }

    /// The parent, the folder, and the place below it, without `sources`.
    fn place_by(
        &self,
        sources: &[Entity],
        target: DropTarget,
    ) -> Option<(Option<Entity>, Option<Uuid>, usize)> {
        let (target, mode) = match target {
            DropTarget::Row(target, mode) => (target, mode),
            DropTarget::Folder(folder) => {
                let parent = self.prefab_root();
                let others = self.siblings(parent).into_iter();
                let count = others.filter(|it| !sources.contains(it)).count();
                return Some((parent, folder, count));
            }
        };
        let parent = match mode {
            DropMode::MakeChild => Some(target),
            _ => self.world.get::<&Parent>(target).ok().map(|p| p.0),
        };
        let siblings = self.siblings(parent);
        let at = match mode {
            DropMode::MakeChild => siblings.len(),
            DropMode::InsertAbove => siblings.iter().position(|&e| e == target)?,
            DropMode::InsertBelow => siblings.iter().position(|&e| e == target)? + 1,
        };
        let before = siblings[..at].iter().filter(|it| !sources.contains(it));
        let folder = self.folder_of(target).filter(|_| parent.is_none());
        Some((parent, folder, before.count()))
    }

    /// Why `entity` cannot go to `place`.
    pub fn check_place(&self, entity: Option<Entity>, place: &Place) -> Result<(), String> {
        if place.parent.is_none() {
            return match self.prefab_root() {
                Some(root) if entity != Some(root) => {
                    Err("everything in a prefab stays below its root entity".into())
                }
                _ => Ok(()),
            };
        }
        let (parent, _) = self
            .parent_at(place)
            .ok_or("the parent is not in the scene any more")?;
        match entity {
            Some(entity) if !can_set_parent(self.world, entity, parent) => {
                Err("an entity cannot be its own parent".into())
            }
            _ => Ok(()),
        }
    }

    /// The parent at this place, and which one it stands for if that is lost.
    fn parent_at(&self, place: &Place) -> Option<(Entity, Option<MissingParent>)> {
        let by_name = |id: &Option<String>| self.find(Uuid::parse_str(id.as_deref()?).ok()?);
        if let Some(missing) = &place.missing {
            // The prefab can have it again.
            let is_back = missing
                .instance
                .as_ref()
                .and_then(|_| by_name(&missing.guid));
            if let Some(parent) = is_back {
                return Some((parent, None));
            }
        }
        if let Some(parent) = self.find(place.parent?) {
            return Some((parent, place.missing.clone()));
        }
        let lost = place.if_lost.as_ref()?;
        Some((by_name(&lost.instance)?, Some(lost.clone())))
    }

    /// How many of the children of `parent` are the prefab's own. They come first.
    fn own_children(&self, parent: Entity, children: &[Entity]) -> usize {
        let own = || {
            let (root, _) = part_of(self.world, parent)?;
            let instance = self.world.get::<&Instance>(root).ok()?;
            let base = instance.base.as_ref()?;
            let is_part = |&&it: &&Entity| {
                let id = id_of(self.world, it);
                id.is_some_and(|id| base.at_of(id).is_some())
            };
            Some(children.iter().filter(is_part).count())
        };
        own().unwrap_or_default()
    }

    /// What `entities` stand for, with the prefabs as they are now. An error if one of them
    /// contains this scene. `messages` gets what the user should know.
    pub fn resolve(
        &self,
        entities: Vec<EntityData>,
        messages: &mut Vec<String>,
    ) -> Result<Resolved, String> {
        let read = &mut |path: &str| self.files.read_bytes(path);
        resolve_links_in(self.registry, self.path, entities, read, messages)
    }

    /// Brings them into the world, and returns them by their ids. Where those go that have
    /// no parent among them is up to the caller.
    pub fn spawn(&mut self, resolved: Resolved) -> HashMap<Uuid, Entity> {
        self.roots.is_marked = false;
        let (_, spawned) = spawn_subtrees(self.registry, self.world, &resolved.entities);
        for (id, instance) in resolved.instances {
            if let Some(root) = spawned.get(&id) {
                let _ = self.world.insert_one(*root, instance);
            }
        }
        spawned
    }

    /// Puts `entity` at a place that [`check_place`](Self::check_place) allows.
    pub fn put(&mut self, entity: Entity, place: &Place) {
        self.roots.order.retain(|&e| e != entity);
        let Some((parent, missing)) = self.parent_at(place) else {
            remove_parent(self.world, entity);
            let index = place.index.min(self.roots.order.len());
            self.roots.order.insert(index, entity);
            if let Some(id) = id_of(self.world, entity) {
                self.roots.edit(OutlinerEdit::Inside(id, place.folder));
            }
            if let Some(missing) = &place.missing {
                let _ = self.world.insert_one(entity, missing.clone());
            }
            return;
        };
        if let Some(id) = id_of(self.world, entity) {
            self.roots.edit(OutlinerEdit::Inside(id, None));
        }
        let has = |world: &World| world.get::<&Parent>(entity).map(|p| p.0) == Ok(parent);
        if has(self.world) || set_parent(self.world, entity, parent) {
            let _ = self.world.remove_one::<MissingParent>(entity);
            let mut siblings = children_of(self.world, parent);
            siblings.retain(|&e| e != entity);
            let own = self.own_children(parent, &siblings);
            let index = place.index.saturating_add(own);
            if let Ok(mut children) = self.world.get::<&mut Children>(parent) {
                children.move_to_index(entity, index);
            }
            if let Some(missing) = missing {
                let _ = self.world.insert_one(entity, missing);
            }
        }
    }

    /// Takes `entity` and all under it out of the scene.
    pub fn remove(&mut self, entity: Entity) {
        self.roots.order.retain(|&e| e != entity);
        despawn_recursive(self.world, entity);
    }

    /// The ones `wanted` that are not under another one of them, in the order
    /// of the tree.
    pub fn topmost(&self, wanted: impl Fn(Entity) -> bool) -> Vec<Entity> {
        let mut found = Vec::new();
        let mut open: Vec<Entity> = self.roots.order.iter().rev().copied().collect();
        while let Some(entity) = open.pop() {
            if wanted(entity) {
                found.push(entity);
            } else {
                open.extend(children_of(self.world, entity).into_iter().rev());
            }
        }
        found
    }

    pub fn label(&self, verb: &str, entities: &[Entity]) -> String {
        let name = |entity: &Entity| self.world.get::<&Name>(*entity).ok().map(|n| n.0.clone());
        label(verb, entities.len(), entities.first().and_then(name))
    }
}

/// "Delete Duck", "Paste 3 Entities".
pub(super) fn label(verb: &str, count: usize, first: Option<String>) -> String {
    match count {
        1 => format!("{verb} {}", first.as_deref().unwrap_or("Entity")),
        _ => format!("{verb} {count} Entities"),
    }
}
