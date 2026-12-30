//! Apply: what is different about an instance goes into its prefab, which is open in a tab of
//! its own (ADR 0008, decision 10).

use hecs::Entity;
use uuid::Uuid;

use super::commands::{put, Change, ChangeCommand, Edited, Part, GONE};
use super::document::SceneDocument;
use super::instance_look::{changes, file_name, line_of};
use super::instances::{RevertCommand, Target, NO_INSTANCE};
use crate::engine::ecs::components::name_of;
use crate::engine::ecs::hierarchy::id_of;
use crate::engine::scene::instance::{without_case, Base, Instance};
use crate::engine::scene::links::{self, order, Link, Override};
use crate::engine::scene::scene_format::parse_id;

/// An override whose value the prefab has now. It stays one until the prefab is saved.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    /// The id of the instance.
    pub root: Uuid,
    pub change: Override,
    in_prefab: Change,
}

impl Applied {
    /// Whether both are of the same place of the same instance.
    pub fn is_same_place(&self, other: &Self) -> bool {
        self.root == other.root && Target::of(&self.change) == Target::of(&other.change)
    }

    /// Whether the open `prefab` has it. An undo there takes it back.
    pub fn is_in(&self, prefab: &SceneDocument) -> bool {
        let Change {
            id,
            part,
            path,
            value,
            ..
        } = &self.in_prefab;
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

/// Those of `targets` that are overrides of the instance `root` of `scene`, as an edit of its
/// `prefab`.
pub fn give_back(
    scene: &SceneDocument,
    root: Uuid,
    targets: &[Target],
    prefab: &SceneDocument,
) -> Result<Plan, String> {
    let entity = scene.find(root).ok_or(GONE)?;
    let instance = scene.world.get::<&Instance>(entity);
    let instance = instance.map_err(|_| NO_INSTANCE)?;
    let base = instance.base.as_ref().ok_or(NO_INSTANCE)?;
    let mut list = instance.compare(scene.registry, scene.world, entity);
    list.retain(|it| targets.contains(&Target::of(it)));
    list.sort_by_cached_key(order);

    let mut giving = Giving {
        scene,
        base,
        prefab,
        edited: Vec::new(),
    };
    let (mut all, mut applied, mut refused) = (Vec::new(), Vec::new(), Vec::new());
    for change in list {
        match giving.change(&change) {
            Ok(edit) => {
                all.push(edit.clone());
                applied.push(Applied {
                    root,
                    change,
                    in_prefab: edit,
                });
            }
            Err(why) => {
                let line = line_of(scene.registry, &instance, &[], &change, true);
                refused.push(format!("{}: {why}", line.place()));
            }
        }
    }
    let what = format!(
        "Apply {} of {}",
        changes(all.len()),
        name_of(scene.world, entity)
    );
    Ok(Plan {
        command: ChangeCommand::new(all, what),
        applied,
        refused,
    })
}

struct Giving<'a> {
    scene: &'a SceneDocument<'a>,
    base: &'a Base,
    prefab: &'a SceneDocument<'a>,
    /// What the prefab has after the changes so far.
    edited: Vec<(Entity, Part, Edited)>,
}

impl Giving<'_> {
    /// The edit of the prefab that `it` is, or why it cannot be one.
    fn change(&mut self, it: &Override) -> Result<Change, String> {
        let part = match &it.part {
            links::Part::Entity => return Err("delete it in the prefab itself".into()),
            links::Part::Name => Part::Name,
            links::Part::Component(key) => Part::Component(key.clone()),
        };
        let entity = part_in(self.prefab, &it.at).ok_or("the prefab does not have it any more")?;
        let id = id_of(self.prefab.world, entity).ok_or(GONE)?;
        let value = match self.as_in_prefab(it)? {
            links::Change::Set(value) | links::Change::Add(value) => Some(value),
            links::Change::Remove => None,
        };
        let path = without_case(&it.path).to_vec();

        let known = (self.edited.iter()).position(|(of, its, _)| *of == entity && *its == part);
        let known = known.unwrap_or_else(|| {
            let now = Edited::read(self.prefab, entity, &part);
            self.edited.push((entity, part.clone(), now));
            self.edited.len() - 1
        });
        let mut next = self.edited[known].2.clone();
        next.put(&path, put(path.clone(), value.clone()).new)?;
        next.check(self.prefab)?;
        self.edited[known].2 = next;
        Ok(Change {
            id,
            part,
            path,
            value,
        })
    }

    /// What `it` changes, with the ids that the prefab has for what its value names.
    fn as_in_prefab(&self, it: &Override) -> Result<links::Change, String> {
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
        let change = link.overrides.pop().map(|it| it.change);
        change.ok_or(GONE.into())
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
        let own = prefab.find(*first)?;
        match inside {
            [] => Some(own),
            inside => below(own, inside),
        }
    })
}

/// What ends those of `applied` that are done now that the prefab is saved: it has the value,
/// and the instance still has it, too. A command for each instance.
pub fn ends(scene: &SceneDocument, applied: &[Applied]) -> Vec<RevertCommand> {
    let mut done: Vec<(Uuid, String, Vec<Target>)> = Vec::new();
    for Applied { root, change, .. } in applied {
        let entity = scene.find(*root);
        let instance = entity.and_then(|it| scene.world.get::<&Instance>(it).ok());
        let Some(instance) = instance else {
            continue;
        };
        let is_same = instance.link.overrides.contains(change);
        let base = instance.base.as_ref().filter(|_| is_same);
        if !base.is_some_and(|base| base.has(change)) {
            continue;
        }
        match done.iter_mut().find(|(known, ..)| known == root) {
            Some((.., targets)) => targets.push(Target::of(change)),
            None => {
                let prefab = instance.link.prefab.clone();
                done.push((*root, prefab, vec![Target::of(change)]));
            }
        }
    }
    let command =
        |(root, prefab, targets): (_, String, _)| RevertCommand::applied(root, targets, &prefab);
    done.into_iter().map(command).collect()
}
