//! Apply: what is different about an instance goes into its prefab, which is open in a tab of
//! its own (ADR 0008, decision 10).

use hecs::Entity;
use uuid::Uuid;

use super::commands::{put, Change, ChangeCommand, Edited, Part, GONE};
use super::document::SceneDocument;
use super::instance_look::{changes, line_of};
use super::instances::{is_own_place, RevertCommand, Target, NO_INSTANCE};
use crate::engine::assets::asset_source::{clean, file_name};
use crate::engine::ecs::components::{name_of, Transform};
use crate::engine::ecs::hierarchy::id_of;
use crate::engine::scene::instance::{part_of, without_case, Base, Instance};
use crate::engine::scene::links::{self, change_part, order, Link, Override, TRANSFORM};
use crate::engine::scene::scene_format::parse_id;
use crate::engine::scene::EntityData;
use schema::Data;

/// An override whose value the prefab has now. It stays one until the prefab is saved.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    /// The id of the instance.
    pub root: Uuid,
    change: Override,
    /// The path of the prefab: the instance can be one of another by then.
    prefab: String,
    /// The place there, with what is in it after all that was applied along with this.
    there: Change,
}

impl Applied {
    /// Whether both are of the same place of the same instance.
    pub fn is_same_place(&self, other: &Self) -> bool {
        self.root == other.root && Target::of(&self.change) == Target::of(&other.change)
    }

    /// Whether it is this change of the instance with the id `root`.
    pub fn is_of(&self, root: Uuid, instance: &Instance, change: &Override) -> bool {
        self.root == root && self.change == *change && self.prefab == clean(&instance.link.prefab)
    }

    /// Whether the open `prefab` has it. An undo there takes it back.
    pub fn is_in(&self, prefab: &SceneDocument) -> bool {
        let Change {
            id,
            part,
            path,
            value,
        } = &self.there;
        prefab.find(*id).is_some_and(|entity| {
            let there = Edited::read(prefab, entity, part);
            there.value().and_then(|it| it.at(path)) == value.as_ref()
        })
    }
}

/// What Apply is to do.
pub struct Plan {
    /// For the prefab.
    pub command: ChangeCommand,
    pub applied: Vec<Applied>,
    /// What stays with the instance, and why.
    pub refused: Vec<String>,
}

/// Why no prefab can have `it`, whatever its value names. `file` is the name of the prefab.
pub fn why_not(it: &Override, is_unused: bool, file: &str) -> Option<String> {
    match it.part {
        links::Part::Entity => Some(format!("a part is removed, delete it in {file} itself")),
        _ => is_unused.then(|| no_place(file)),
    }
}

fn no_place(file: &str) -> String {
    format!("{file} has no place for it")
}

/// Those of `targets` that are overrides of the instance `root` of `scene`, as an edit of its
/// `prefab`.
pub fn plan_apply(
    scene: &SceneDocument,
    root: Uuid,
    targets: &[Target],
    prefab: &SceneDocument,
) -> Result<Plan, String> {
    let entity = scene.find(root).ok_or(GONE)?;
    let instance = scene.world.get::<&Instance>(entity);
    let instance = instance.map_err(|_| NO_INSTANCE)?;
    let base = instance.base.as_ref().ok_or(NO_INSTANCE)?;
    let all = instance.compare(scene.registry, scene.world, entity);
    let unused = base.unused(&all);

    // An entry of another kind than the prefab's is two: that goes, and this one comes.
    let place = |it: &Override| {
        (
            it.at.clone(),
            it.part.clone(),
            without_case(&it.path).to_vec(),
        )
    };
    let named = all.iter().filter(|it| targets.contains(&Target::of(it)));
    let named: Vec<_> = named.map(place).collect();
    let mut list: Vec<_> = all.iter().filter(|it| named.contains(&place(it))).collect();
    list.sort_by_cached_key(|it| order(it));

    let mut applying = Applying {
        scene,
        base,
        prefab,
        edited: Vec::new(),
        changes: Vec::new(),
    };
    let (mut places, mut refused) = (Vec::new(), Vec::new());
    for change in list {
        match applying.add(change, unused.contains(&change)) {
            Ok(place) => places.push((change, place)),
            Err(why) => {
                let line = line_of(scene.registry, &instance, &[], change, true);
                refused.push(format!("{}: {why}", line.place()));
            }
        }
    }
    let applied = places.into_iter().map(|(change, (edited, path))| {
        let (id, now) = &applying.edited[edited];
        Applied {
            root,
            change: change.clone(),
            prefab: clean(&instance.link.prefab),
            there: Change {
                id: *id,
                part: now.part().clone(),
                value: now.value().and_then(|it| it.at(&path)).cloned(),
                path,
            },
        }
    });
    let applied: Vec<_> = applied.collect();
    let what = format!(
        "Apply {} from {}",
        changes(applied.len()),
        name_of(scene.world, entity)
    );
    Ok(Plan {
        command: ChangeCommand::new(applying.changes, what),
        applied,
        refused,
    })
}

struct Applying<'a> {
    scene: &'a SceneDocument<'a>,
    base: &'a Base,
    prefab: &'a SceneDocument<'a>,
    /// What the prefab has after the changes so far.
    edited: Vec<(Uuid, Edited)>,
    changes: Vec<Change>,
}

impl Applying<'_> {
    /// Makes `it` one of the changes. Returns which of `edited` that is of and where in it, or
    /// why the prefab cannot have it.
    fn add(
        &mut self,
        it: &Override,
        is_unused: bool,
    ) -> Result<(usize, Vec<schema::Step>), String> {
        let file = file_name(self.prefab.path);
        if let Some(why) = why_not(it, is_unused, file) {
            return Err(why);
        }
        let part = match &it.part {
            links::Part::Entity => return Err(no_place(file)),
            links::Part::Name => Part::Name,
            links::Part::Component(key) => Part::Component(key.clone()),
        };
        let entity = part_in(self.prefab, &it.at).ok_or_else(|| no_place(file))?;
        let id = id_of(self.prefab.world, entity).ok_or(GONE)?;
        let it = self.as_in_prefab(it)?;
        let value = match &it.change {
            links::Change::Set(value) | links::Change::Add(value) => Some(value.clone()),
            links::Change::Remove => None,
        };
        let path = without_case(&it.path).to_vec();
        if let Some((root, at)) = part_of(self.prefab.world, entity) {
            is_own_place(self.prefab, (root, &at), &it.part, &path, value.is_none())?;
        }

        let known = self
            .edited
            .iter()
            .position(|(its, edited)| *its == id && *edited.part() == part);
        let known = known.unwrap_or_else(|| {
            let now = Edited::read(self.prefab, entity, &part);
            self.edited.push((id, now));
            self.edited.len() - 1
        });
        let mut next = self.edited[known].1.clone();
        let change = |path: &[schema::Step], value| Change {
            id,
            part: part.clone(),
            path: path.to_vec(),
            value,
        };
        let mut new = Vec::new();
        if it.at.is_empty()
            && it.part == links::Part::Component(TRANSFORM.into())
            && next.value().is_none()
        {
            // An instance has one also if its prefab has none.
            let place = Some(Transform::default().to_value());
            next.put(&[], put(Vec::new(), place.clone()).new)?;
            new.push(change(&[], place));
        }
        let mut there = EntityData::default();
        if let (Part::Component(key), Some(value)) = (&part, next.value()) {
            there.components.push((key.clone(), value.clone()));
        }
        // With the same rules as an instance has it.
        if !change_part(&mut there, it) {
            return Err(no_place(file));
        }
        next.put(&path, put(path.clone(), value.clone()).new)?;
        next.check(self.prefab)?;
        new.push(change(&path, value));
        self.edited[known].1 = next;
        self.changes.extend(new);
        Ok((known, path))
    }

    /// `it` with the ids that the prefab has for what its value names.
    fn as_in_prefab(&self, it: &Override) -> Result<Override, String> {
        let mut link = Link {
            overrides: vec![it.clone()],
            ..Link::default()
        };
        let mut stranger = None;
        link.entities(self.scene.registry, &mut |id| {
            let Some(own) = parse_id(id) else { return };
            let there = self.base.at_of(own).and_then(|at| part_in(self.prefab, at));
            match there.and_then(|it| id_of(self.prefab.world, it)) {
                Some(there) => *id = there.to_string(),
                None => stranger = Some(own),
            }
        });
        if let Some(stranger) = stranger {
            let name = match self.scene.find(stranger) {
                Some(entity) => format!("'{}'", name_of(self.scene.world, entity)),
                None => "an object that is gone".into(),
            };
            let prefab = file_name(self.prefab.path);
            return Err(format!("it names {name}, which is not in {prefab}"));
        }
        link.overrides.pop().ok_or(GONE.into())
    }
}

/// The entity of the open `prefab` that an instance of it has at `at`.
fn part_in(prefab: &SceneDocument, at: &[Uuid]) -> Option<Entity> {
    let root = prefab.prefab_root()?;
    let Some((first, inside)) = at.split_first() else {
        return Some(root);
    };
    // A step for each file, but none for that of the prefab that this is a variant of.
    let below = |entity: Entity, at: &[Uuid]| {
        let instance = prefab.world.get::<&Instance>(entity).ok()?;
        prefab.find(instance.base.as_ref()?.part(at)?.id()?)
    };
    below(root, at).or_else(|| {
        // One of its own: the root has no step, and a part of an instance inside has more.
        let own = prefab.find(*first).filter(|own| *own != root)?;
        if part_of(prefab.world, own).is_some_and(|(its, _)| its != own) {
            return None;
        }
        match inside {
            [] => Some(own),
            inside => below(own, inside),
        }
    })
}

/// What ends those of `applied` that are done now that their prefab is saved: the instance
/// still has them, and is the same without. A command for each instance.
pub fn ends(scene: &SceneDocument, applied: &[Applied]) -> Vec<RevertCommand> {
    let mut roots: Vec<Uuid> = Vec::new();
    for it in applied {
        if !roots.contains(&it.root) {
            roots.push(it.root);
        }
    }
    let command = |root: Uuid| {
        let entity = scene.find(root)?;
        let instance = scene.world.get::<&Instance>(entity).ok()?;
        let all = instance.compare(scene.registry, scene.world, entity);
        let is_applied = |it: &&Override| applied.iter().any(|own| own.is_of(root, &instance, it));
        let done = all.iter().filter(is_applied).collect();
        let done = instance.base.as_ref()?.needless(&all, done);
        let targets: Vec<_> = done.into_iter().map(Target::of).collect();
        let is_some = !targets.is_empty();
        is_some.then(|| RevertCommand::applied(root, targets, &instance.link.prefab))
    };
    roots.into_iter().filter_map(command).collect()
}
