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
use game_shared::world_manifest::WorldManifest;
use rules::{Cache, Error, Made, Rule, Work};
use rust_engine::engine::assets::asset_source::{self, clean, AssetFiles};
use rust_engine::engine::assets::import;
use rust_engine::engine::assets::mesh_import::load_mesh_binary_from_bytes;
use rust_engine::engine::collision::{collision_dir_rel, scene_name, world_manifest_rel};
use rust_engine::engine::ecs::{ComponentRegistry, World};
use rust_engine::engine::scene::{read_scene, scene_serializer::spawn_scene};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

/// Another version makes every scene's again. It goes up with each change of what comes
/// out: here, in how a scene is read and spawned, and in the built-in meshes.
const COLLISION: Rule = Rule {
    name: "collision",
    version: 1,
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
    files: BTreeMap<String, Vec<u8>>,
    pub warnings: Vec<String>,
    /// What could not be read, a mesh or a streamed cell, and why: things fall through
    /// there. So it is for the editor alone.
    pub missing: Vec<String>,
    /// Whether it had to be made.
    pub ran: bool,
    cache: Cache,
    made: Made,
}

/// The collision of this scene as its file is now, made if it is not in the cache.
/// `progress` is told how much is done, from 0 to 1.
pub fn cook(files: &AssetFiles, scene: &str, progress: &dyn Fn(f32)) -> Result<Cooked, String> {
    cook_in(&cache_of(files)?, scene, progress)
}

/// [`cook`] with its cache in this folder.
pub fn cook_with_cache(files: &AssetFiles, scene: &str, cache: &Path) -> Result<Cooked, String> {
    cook_in(&cache_in(files, cache), scene, &|_| {})
}

fn cook_in(cache: &Cache, scene: &str, progress: &dyn Fn(f32)) -> Result<Cooked, String> {
    let scene = clean(scene);
    let dir = collision_dir_rel(&scene)
        .ok_or_else(|| format!("'{scene}' is no scene in `scenes`, or its name ends in a dot"))?;
    let make = |work: &mut Work| make(work, &scene, progress);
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

/// Whether the game reads the collision that [`cook`] would give, and it is whole. For
/// the servers' world it has to be that in the content folder too.
pub fn is_in_use(files: &AssetFiles, scene: &str) -> bool {
    let Some(kept) = kept(files, scene) else {
        return false;
    };
    let used = files.read_bytes(&format!("{}/{MANIFEST}", kept.dir));
    used.is_ok_and(|used| kept.files.get(MANIFEST) == Some(&used))
        && kept.missing.is_empty()
        && !kept.differs_in_content(files)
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
        let read = ron::de::from_bytes(&manifest)?;
        files.insert(MANIFEST.into(), manifest);
        Ok(Self {
            dir,
            manifest: read,
            files,
            warnings: report.warnings,
            missing: report.missing,
            ran: made.ran,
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

    /// The files that it was cooked from, and those that it looked for in vain.
    pub fn inputs(&self) -> &[String] {
        &self.made.inputs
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
        for (name, bytes) in &self.files {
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
fn make(work: &mut Work, scene: &str, progress: &dyn Fn(f32)) -> Result<(), Error> {
    let text = String::from_utf8(work.read(scene)?)?;
    let mut world = World::new();
    let registry = ComponentRegistry::engine();
    let read = read_scene(&registry, &text, scene)?;
    spawn_scene(&registry, &mut world, read);
    let mut report = Report::default();
    let manifest = world_manifest_rel(scene).unwrap_or_default();
    let cells = match work.read(&manifest) {
        Ok(text) => {
            let (cells, errors) = streamed_cells(&text, scene);
            let errors = errors.iter().map(|e| format!("{manifest}: {e}"));
            report.missing.extend(errors);
            cells
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => {
            report.missing.push(e.to_string());
            Vec::new()
        }
    };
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
    let name = scene_name(scene).unwrap_or_default();
    let cooked = geometry::cook_scene(&world, &name, &cells, &mut read_model, progress);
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

/// The id and the mesh of each cell that a scene streams. They are cooked where they
/// are, for their meshes hold their place in the world. Then what is wrong with others.
fn streamed_cells(manifest: &[u8], scene: &str) -> (Vec<(uuid::Uuid, String)>, Vec<String>) {
    let read = ron::de::from_bytes::<WorldManifest>(manifest).map_err(|e| e.to_string());
    let manifest = match read.and_then(|read| read.check(scene).map(|()| read)) {
        Ok(manifest) => manifest,
        Err(e) => return (Vec::new(), vec![e]),
    };
    let (mut cells, mut errors) = (Vec::new(), Vec::new());
    for cell in manifest.cells {
        match uuid::Uuid::parse_str(&cell.root_entity_guid) {
            Ok(id) => cells.push((id, cell.mesh)),
            Err(e) => errors.push(format!("cell {:?}: {e}", cell.coord)),
        }
    }
    (cells, errors)
}
