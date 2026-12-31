//! Prefabs: trees of entities in a file of their own.

use std::collections::HashSet;
#[cfg(feature = "asset-disk")]
use std::io::ErrorKind;

use glam::Vec3;
use hecs::{Entity, World};
use uuid::Uuid;

use super::links::{resolve_links, Link};
use super::scene_format::EntityData;
pub use super::scene_format::Prefab;
use super::scene_serializer::spawn_subtree;
#[cfg(feature = "asset-disk")]
use super::{links::check_prefab, read::check_tree};
#[cfg(feature = "asset-disk")]
use super::{scene_serializer::scene_file_of, SceneFile};
#[cfg(feature = "asset-disk")]
use crate::engine::assets::asset_source::below_folder;
use crate::engine::assets::asset_source::{clean, AssetFiles};
use crate::engine::assets::AssetType;
use crate::engine::ecs::guid::ids_in;
use crate::engine::ecs::{ComponentRegistry, EntityGuid};
use crate::engine::utils::run_seed;

/// Whether a link to `prefab` leads to the one at `path`, or to one in the folder `path`.
pub fn is_at(prefab: &str, path: &str) -> bool {
    let rest = clean(prefab);
    let rest = rest.strip_prefix(path);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Those of `all`, which are scenes and prefabs, that have the prefab at `path` in them, or
/// one that is in the folder `path`. What is in that folder itself does not count.
pub fn users_of(files: &AssetFiles, mut all: Vec<String>, path: &str) -> Vec<String> {
    // As a link is written, by a program or by hand.
    let link_at = |rest: &str| {
        let value = rest.trim_start().strip_prefix(':')?.trim_start();
        let link = value.strip_prefix('"')?.split('"').next()?;
        is_at(link, path).then_some(())
    };
    all.retain(|it| {
        !is_at(it, path) && {
            let text = files.read_bytes(it).unwrap_or_default();
            let text = String::from_utf8_lossy(&text);
            let mut keys = text.match_indices("prefab");
            keys.any(|(at, key)| link_at(&text[at + key.len()..]).is_some())
        }
    });
    all
}

/// Whether the file at `path` is one, and not a scene.
pub fn is_prefab(path: &str) -> bool {
    AssetType::from_path(path.as_ref()) == AssetType::Prefab
}

impl Prefab {
    /// Writes it to `path` in the folder of `files`. An error for one that could not be read
    /// again: two entities with the same id, no one tree, or a prefab in it that contains it.
    #[cfg(feature = "asset-disk")]
    pub fn save(
        &self,
        registry: &ComponentRegistry,
        files: &AssetFiles,
        path: &str,
    ) -> Result<(), String> {
        let text = self.to_text(registry);
        let mut messages = Vec::new();
        let same = Self::parse(registry, &text, &mut messages)?;
        let folder = files.folder().ok_or("a package cannot be written to")?;
        let place = below_folder(folder.as_ref(), path);
        let own = place.canonicalize().ok();
        let read = &mut |path: &str| {
            // One that is this file by another name will say the same as this one.
            let other = below_folder(folder.as_ref(), path).canonicalize().ok();
            match other.is_some() && other == own {
                true => Ok(text.clone().into_bytes()),
                false => files.read_bytes(path),
            }
        };
        check_prefab(registry, path, same.entities, read)?;
        if let Some(folder) = place.parent() {
            std::fs::create_dir_all(folder).map_err(|e| format!("'{path}': {e}"))?;
        }
        crate::engine::utils::atomic_file::atomic_write(&place, &text)
            .map_err(|e| format!("'{path}': {e}"))
    }
}

/// Writes the world of a prefab that is open in the editor to its file at `path`. What the file
/// says of itself stays. An error if the file is no longer one that this program reads: a newer
/// one has more in it than `world` knows.
#[cfg(feature = "asset-disk")]
pub fn save_prefab(
    registry: &ComponentRegistry,
    world: &World,
    files: &AssetFiles,
    path: &str,
    roots: &[Entity],
    editor: &super::editor_data::EditorData,
) -> Result<(), String> {
    edited_prefab(registry, world, files, path, roots, editor)?.save(registry, files, path)
}

/// What [`save_prefab`] would write now.
#[cfg(feature = "asset-disk")]
pub fn edited_prefab(
    registry: &ComponentRegistry,
    world: &World,
    files: &AssetFiles,
    path: &str,
    roots: &[Entity],
    editor: &super::editor_data::EditorData,
) -> Result<Prefab, String> {
    let SceneFile { name, entities, .. } = scene_file_of(registry, world, "", roots);
    let (name, description) = match files.read_bytes(path) {
        Ok(file) => {
            let old = Prefab::parse(registry, file, &mut Vec::new());
            let old = old.and_then(|old| check_tree(&old.entities).map(|()| old));
            let old = old.map_err(|error| {
                format!("the file was changed, and cannot be read any more: {error}")
            })?;
            (old.name, old.description)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let root = entities.first();
            (root.map_or(name, |root| root.name.clone()), String::new())
        }
        Err(error) => return Err(error.to_string()),
    };
    Ok(Prefab {
        name,
        description,
        entities,
        editor: editor.of_file(world),
    })
}

/// A new instance of the prefab at `path`, with the name of its root, and what it stands for,
/// the root first: as in its file, but there, and with ids that are not `taken`. `messages` gets
/// what the user should know.
pub fn new_instance(
    registry: &ComponentRegistry,
    files: &AssetFiles,
    path: &str,
    taken: &HashSet<Uuid>,
    position: Vec3,
    messages: &mut Vec<String>,
) -> Result<(EntityData, Vec<EntityData>), String> {
    loop {
        // The only one that is drawn: those of the parts are computed from it.
        let id = EntityGuid::new().0;
        let mut entity = EntityData::new("").with_id(id);
        entity.link = Some(Link {
            prefab: path.into(),
            position: Some(position),
            ..Link::default()
        });
        let mut heard = Vec::new();
        let read = &mut |path: &str| files.read_bytes(path);
        let resolved = resolve_links(registry, vec![entity.clone()], read, &mut heard)?;
        if let Some(missing) = resolved.missing.into_iter().next() {
            return Err(missing);
        }
        let ids = resolved.entities.iter().filter_map(EntityData::id);
        if ids.chain(resolved.gone).any(|id| taken.contains(&id)) {
            continue;
        }
        messages.extend(heard);
        entity.name.clone_from(&resolved.entities[0].name);
        return Ok((entity, resolved.entities));
    }
}

/// Puts a new instance of the prefab at `path` into a world that runs. Returns its root.
pub fn spawn_prefab(
    registry: &ComponentRegistry,
    files: &AssetFiles,
    world: &mut World,
    path: &str,
    position: Vec3,
) -> Result<Entity, String> {
    // The ids of a seed can be those that the scene got in the last run.
    let taken = if run_seed::is_set() {
        ids_in(world)
    } else {
        HashSet::new()
    };
    let mut messages = Vec::new();
    let (_, entities) = new_instance(registry, files, path, &taken, position, &mut messages)?;
    for message in messages {
        println!("{message}");
    }
    spawn_subtree(registry, world, &entities).ok_or_else(|| format!("'{path}' is empty"))
}
