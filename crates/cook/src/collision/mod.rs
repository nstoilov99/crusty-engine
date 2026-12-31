//! The rule that makes the collision of a scene. What it makes is kept in `.cache/cook`
//! beside the content folder, and the game reads it there with [`Cooked::use_it`].
//!
//! The collision of the servers' world is in Git as well, in the content folder: servers
//! are filled from it, and tests read it.

mod geometry;
mod mesh;

use game_shared::collision::cooked::CookedWorld;
use game_shared::collision::format::{collision_hash, CollisionManifest};
use game_shared::net::schema::WORLD_COLLISION;
use game_shared::props::{self, Prop, PropKind, PropList};
use game_shared::terrain::{sector_of, Terrain, SECTOR_CELLS};
use game_shared::world_manifest::WorldManifest;
use geometry::{Ground, Streamed};
use glam::IVec2;
use mesh::CollisionMeshGeometry;
use rules::{Cache, Error, Made, Rule, Work};
use rust_engine::engine::assets::asset_source::{self, clean, AssetFiles};
use rust_engine::engine::assets::import;
use rust_engine::engine::assets::mesh_import::load_mesh_binary_from_bytes;
use rust_engine::engine::assets::model_loader::Model;
use rust_engine::engine::collision::{collision_dir_rel, scene_name, world_manifest_rel};
use rust_engine::engine::ecs::{ComponentRegistry, World};
use rust_engine::engine::scene::{read_scene_with, scene_serializer::spawn_scene};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io;
use std::path::Path;
use std::sync::Arc;

/// Another version makes every scene's again. It goes up with each change of what comes
/// out: here, in how a scene is read and spawned, and in the built-in meshes.
const COLLISION: Rule = Rule {
    name: "collision",
    version: 7,
};

const MANIFEST: &str = "manifest.ron";
/// The output that is a [`Report`] and no part of the collision.
const REPORT: &str = "report";

#[derive(Default, Serialize, Deserialize)]
struct Report {
    warnings: Vec<String>,
    missing: Vec<String>,
}

/// The collision of a scene.
pub struct Cooked {
    /// Where the game looks for it, below the content folder.
    pub dir: String,
    pub manifest: CollisionManifest,
    files: Arc<BTreeMap<String, Vec<u8>>>,
    pub warnings: Vec<String>,
    /// What could not be read, a mesh or a streamed cell, and why: things fall through
    /// there. So it is for games that run from the project alone.
    pub missing: Vec<String>,
    /// Whether it had to be made.
    pub ran: bool,
    /// The files that are new or others than the last time.
    pub written: BTreeSet<String>,
    cache: Cache,
    made: Made,
}

/// The collision of this scene as its file is now, made if it is not in the cache.
/// `progress` is told how much is done, from 0 to 1.
pub fn cook(files: &AssetFiles, scene: &str, progress: &dyn Fn(f32)) -> Result<Cooked, String> {
    cook_in(files, &cache_of(files)?, scene, progress)
}

/// [`cook`] with its cache in this folder.
pub fn cook_with_cache(files: &AssetFiles, scene: &str, cache: &Path) -> Result<Cooked, String> {
    cook_in(files, &cache_in(files, cache), scene, &|_| {})
}

fn cook_in(
    files: &AssetFiles,
    cache: &Cache,
    scene: &str,
    progress: &dyn Fn(f32),
) -> Result<Cooked, String> {
    // What the cache has may be of before a save that was cut short.
    drop(files.finish_saves().map_err(|e| e.to_string())?);
    let scene = clean(scene);
    let dir = collision_dir_rel(&scene)
        .ok_or_else(|| format!("'{scene}' is no scene in `scenes`, or its name ends in a dot"))?;
    let make = |work: &mut Work| make(files, work, &scene, progress);
    let made = cache.run(COLLISION, &scene, |_| true, make);
    let cooked = made.and_then(|made| Cooked::of(dir, cache, made));
    cooked.map_err(|e| format!("the collision of '{scene}': {e}"))
}

/// What [`cook`] would give if it would find that nothing changed since the last time.
/// `None` too while somebody cooks this scene.
pub fn kept(files: &AssetFiles, scene: &str) -> Option<Cooked> {
    let cache = cache_of(files).ok()?;
    let made = cache.kept(COLLISION, &clean(scene), |_| true)?;
    Cooked::of(collision_dir_rel(scene)?, &cache, made).ok()
}

/// The hash of the collision that is in the content folder, if it is whole.
fn hash_in_content(files: &AssetFiles) -> Option<u64> {
    let world = CookedWorld::read(&files.folder()?.join(WORLD_COLLISION));
    world.ok().map(|world| world.hash)
}

impl Cooked {
    fn of(dir: String, cache: &Cache, mut made: Made) -> Result<Self, Error> {
        let mut take = |name: &str| made.files.remove(name).ok_or(format!("no {name}"));
        let report: Report = ron::de::from_bytes(&take(REPORT)?)?;
        let manifest = take(MANIFEST)?;
        let mut files = std::mem::take(&mut made.files);
        let read = content_format::read(&manifest)?;
        files.insert(MANIFEST.into(), manifest);
        Ok(Self {
            dir,
            manifest: read,
            files: Arc::new(files),
            warnings: report.warnings,
            missing: report.missing,
            ran: made.ran,
            written: std::mem::take(&mut made.written),
            cache: cache.clone(),
            made,
        })
    }

    /// The manifest and the cells, by their names in `dir`.
    pub fn files(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.files
    }

    /// The hash that a client and a server compare.
    pub fn hash(&self) -> u64 {
        collision_hash(&self.manifest.chunks)
    }

    /// Whether the scene and its meshes are still those that it was cooked from.
    pub fn is_current(&self) -> bool {
        self.cache.is_current(&self.made)
    }

    /// Whether [`cook`] would give this again, and it is whole. For the servers' world it
    /// has to be that in the content folder too. It does not ask the cache, which another
    /// program may be working in.
    pub fn is_good(&self, files: &AssetFiles) -> bool {
        self.missing.is_empty() && self.is_current() && !self.differs_in_content(files)
    }

    /// The files that it was cooked from, and those that it looked for in vain.
    pub fn inputs(&self) -> impl Iterator<Item = &str> {
        self.made.inputs()
    }

    /// From now on the game reads this collision for the scene.
    pub fn use_it(&self) {
        asset_source::use_made(&self.dir, self.files.clone());
    }

    /// Whether the content folder needs this collision and has another. It has only that
    /// of the servers' world.
    pub fn differs_in_content(&self, files: &AssetFiles) -> bool {
        self.dir == WORLD_COLLISION && hash_in_content(files) != Some(self.hash())
    }

    /// Puts it into the content folder if [`Self::differs_in_content`], but not with
    /// something missing: no server gets a world with holes in it. An error if it is out
    /// of date by now. Returns whether it did.
    pub fn write_to_content(&self, files: &AssetFiles) -> io::Result<bool> {
        let content = files
            .folder()
            .filter(|_| self.missing.is_empty() && self.differs_in_content(files));
        let Some(dir) = content.map(|content| content.join(&self.dir)) else {
            return Ok(false);
        };
        if !self.is_current() {
            return Err(io::Error::other("the scene changed while it was cooked"));
        }
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        std::fs::create_dir_all(&dir)?;
        // The manifest is after the cells, whose names start with a digit or a minus.
        for (name, bytes) in self.files.iter() {
            std::fs::write(dir.join(name), bytes)?;
        }
        Ok(true)
    }
}

fn cache_of(files: &AssetFiles) -> Result<Cache, String> {
    let content = files.folder().ok_or("the content is in a pak")?;
    let project = content.parent().unwrap_or(Path::new(""));
    Ok(cache_in(files, &project.join(".cache/cook")))
}

/// A model counts by the mesh that is imported from it, not by its file.
fn cache_in(files: &AssetFiles, folder: &Path) -> Cache {
    let files = files.clone();
    Cache::with_reader(folder, move |path| {
        if !import::is_source(path) {
            return match files.read_bytes(path) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e),
            };
        }
        let mesh = import::read(&files, path);
        mesh.map(Some).map_err(|e| io::Error::other(e.to_string()))
    })
}

/// Reads through `work` alone, or the cache would not know of it.
fn make(
    files: &AssetFiles,
    work: &mut Work,
    scene: &str,
    progress: &dyn Fn(f32),
) -> Result<(), Error> {
    // For the scene and its ground, and not for all of the cook: the editor waits for this
    // when it saves.
    let saves = files.finish_saves()?;
    let file = work.read(scene)?;
    let mut world = World::new();
    let registry = ComponentRegistry::engine();
    let read = read_scene_with(&registry, file, scene, &mut |path| work.read(path))?;
    let mut report = Report::default();
    report.missing.extend(read.missing.iter().cloned());
    spawn_scene(&registry, &mut world, read);
    let mut streamed = Streamed::default();
    let mut kinds = Vec::new();
    if let Some((path, manifest)) = read_manifest(work, scene, &mut report.missing) {
        streamed.ground = read_ground(work, &path, &manifest, &mut report.missing)?;
        streamed.props = read_props(work, &manifest, &mut report.missing);
        kinds = manifest.prop_kinds;
    }
    drop(saves);
    let mut read_model = |mesh: &str| {
        let bytes = work.read(&clean(mesh)).map_err(|e| e.to_string());
        let model = bytes.and_then(|bytes| {
            load_mesh_binary_from_bytes(&bytes, mesh).map_err(|e| format!("'{mesh}': {e}"))
        });
        let model = model.map_err(|e| {
            // Several entities can have it.
            if !report.missing.contains(&e) {
                report.missing.push(e);
            }
        });
        model.ok()
    };
    let mut of_props = Report::default();
    streamed.shapes = read_shapes(kinds, &streamed.props, &mut read_model, &mut of_props);
    let name = scene_name(scene).unwrap_or_default();
    let cooked = geometry::cook_scene(&world, &name, streamed, &mut read_model, progress)?;
    report.missing.extend(of_props.missing);
    report.warnings.extend(of_props.warnings);
    report.warnings.extend(cooked.warnings);

    // The same on Windows, where it would have other line ends.
    let pretty = ron::ser::PrettyConfig::default().new_line("\n".to_string());
    let manifest = ron::ser::to_string_pretty(&cooked.manifest, pretty)?;
    work.write(MANIFEST, manifest.into_bytes());
    for (at, bytes) in cooked.chunks {
        work.write(format!("{}_{}.ccol", at.x, at.y), bytes);
    }
    work.write(REPORT, ron::ser::to_string(&report)?.into_bytes());
    Ok(())
}

/// That of the world that a scene streams, and its path. What cannot be read goes to `missing`.
fn read_manifest(
    work: &mut Work,
    scene: &str,
    missing: &mut Vec<String>,
) -> Option<(String, WorldManifest)> {
    let path = world_manifest_rel(scene).unwrap_or_default();
    let manifest = match work.read(&path) {
        Ok(manifest) => manifest,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(e) => {
            missing.push(e.to_string());
            return None;
        }
    };
    let read = content_format::read::<WorldManifest>(&manifest);
    match read.and_then(|read| read.check(scene).map(|()| read)) {
        Ok(manifest) => Some((path, manifest)),
        Err(e) => {
            missing.push(format!("{path}: {e}"));
            None
        }
    }
}

/// The lists that have props with collision. What cannot be read goes to `missing`.
fn read_props(
    work: &mut Work,
    manifest: &WorldManifest,
    missing: &mut Vec<String>,
) -> Vec<(String, Vec<Prop>)> {
    let kinds = &manifest.prop_kinds;
    let collides = |list: &&PropList| {
        let mut counts = list.counts.iter().zip(kinds);
        counts.any(|(count, kind)| *count > 0 && kind.collision.is_some())
    };
    let of_sectors = manifest.sectors.iter().filter_map(|it| it.props.as_ref());
    let mut lists = Vec::new();
    for list in of_sectors.chain(&manifest.large_props).filter(collides) {
        let bytes = work.read(&list.path).map_err(|e| e.to_string());
        let read = bytes.and_then(|bytes| {
            props::read(&bytes, &list.counts).map_err(|e| format!("'{}': {e}", list.path))
        });
        match read {
            Ok(props) => lists.push((list.path.clone(), props)),
            Err(e) => missing.push(e),
        }
    }
    lists
}

/// What each kind of prop collides with: one entry for each, `None` if it stops nobody or no
/// list has it. `read_model` tells of a mesh that cannot be read.
fn read_shapes(
    kinds: Vec<PropKind>,
    lists: &[(String, Vec<Prop>)],
    read_model: &mut impl FnMut(&str) -> Option<Model>,
    report: &mut Report,
) -> Vec<Option<CollisionMeshGeometry>> {
    let there: HashSet<u32> = lists
        .iter()
        .flat_map(|it| &it.1)
        .map(|it| it.kind)
        .collect();
    let mut shape = |(i, kind): (u32, PropKind)| {
        let path = kind.collision.filter(|_| there.contains(&i))?;
        let (shape, skipped) = mesh::model_collision_geometry(&read_model(&path)?);
        if skipped > 0 {
            report.warnings.push(format!(
                "mesh '{path}' of a prop has {skipped} skinned submesh(es) — skipped"
            ));
        }
        let shape = mesh::joined(shape);
        if shape.indices.is_empty() {
            let nothing = format!("'{path}' has nothing to collide with");
            report.missing.push(nothing);
        }
        Some(shape)
    };
    (0..).zip(kinds).map(&mut shape).collect()
}

/// The heights of each cell. What cannot be read goes to `missing`.
/// Two sectors that disagree are an error, for nobody could say which of them is right.
fn read_ground(
    work: &mut Work,
    path: &str,
    manifest: &WorldManifest,
    missing: &mut Vec<String>,
) -> Result<Ground, Error> {
    let (terrain, unread) = Terrain::read(&manifest.sectors, |path| {
        work.read(path).map_err(|e| e.to_string())
    });
    missing.extend(unread);
    terrain.check_edges().map_err(|e| format!("{path}: {e}"))?;
    let listed = manifest.sectors.iter().map(|sector| sector.coord.into());
    let listed: HashSet<IVec2> = listed.collect();
    let mut ground = Ground::new();
    for cell in manifest.cells.iter().map(|cell| cell.coord.into()) {
        if let Some(heights) = terrain.cell(cell) {
            ground.insert(cell, heights);
        } else if !listed.contains(&sector_of(cell)) {
            missing.push(format!(
                "the heights of cell {cell}: {path} has no sector for it"
            ));
        }
    }
    // The client draws all of a sector, so one could see ground there and fall through it.
    let cells: HashSet<IVec2> = manifest.cells.iter().map(|it| it.coord.into()).collect();
    for sector in manifest.sectors.iter().map(|it| IVec2::from(it.coord)) {
        let of_it = (0..SECTOR_CELLS).flat_map(|y| (0..SECTOR_CELLS).map(move |x| (x, y)));
        let mut of_it = of_it.map(|(x, y)| sector * SECTOR_CELLS + IVec2::new(x, y));
        if let Some(cell) = of_it.find(|cell| !cells.contains(cell)) {
            missing.push(format!(
                "the collision of cell {cell}: {path} has its sector and not the cell"
            ));
        }
    }
    Ok(ground)
}
