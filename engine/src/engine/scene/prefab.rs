//! Prefabs: trees of entities in a file of their own.

use std::collections::HashSet;

use glam::Vec3;
use hecs::{Entity, World};
use uuid::Uuid;

use super::links::{resolve_links, Link};
use super::scene_format::EntityData;
pub use super::scene_format::Prefab;
use super::scene_serializer::spawn_subtree;
use crate::engine::assets::asset_source::AssetFiles;
use crate::engine::ecs::{ComponentRegistry, EntityGuid};
use crate::engine::utils::run_seed;

impl Prefab {
    /// Save prefab to file
    pub fn save(&self, registry: &ComponentRegistry, path: &str) -> std::io::Result<()> {
        let text = self.to_text(registry);
        crate::engine::utils::atomic_file::atomic_write(path.as_ref(), text)?;
        println!("💾 Saved prefab: {} to {}", self.name, path);
        Ok(())
    }
}

/// A new instance of the prefab at `path`, with the name of its root, and what it stands for,
/// the root first: as in its file, but there, and with ids that are not `taken`.
pub fn new_instance(
    registry: &ComponentRegistry,
    files: &AssetFiles,
    path: &str,
    taken: &HashSet<Uuid>,
    position: Vec3,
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
        let mut messages = Vec::new();
        let read = &mut |path: &str| files.read_bytes(path);
        let resolved = resolve_links(registry, vec![entity.clone()], read, &mut messages)?;
        if let Some(missing) = resolved.missing.into_iter().next() {
            return Err(missing);
        }
        let ids = resolved.entities.iter().filter_map(EntityData::id);
        if ids.chain(resolved.gone).any(|id| taken.contains(&id)) {
            continue;
        }
        for message in &messages {
            println!("{message}");
        }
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
    let mut taken = HashSet::new();
    if run_seed::is_set() {
        // The ids of a seed can be those that the scene got in the last run.
        let mut ids = world.query::<&EntityGuid>();
        taken.extend(ids.iter().map(|(_, id)| id.0));
    }
    let (_, entities) = new_instance(registry, files, path, &taken, position)?;
    spawn_subtree(registry, world, &entities).ok_or_else(|| format!("'{path}' is empty"))
}
