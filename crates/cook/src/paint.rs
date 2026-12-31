//! The paint of the ground. A package has the files as they were saved, if they go together.

use crate::binary::{bytes_of, kind_of};
use game_shared::hash::fnv1a_64;
use game_shared::paint::{Far, Paint, PaintList};
use game_shared::world_manifest::WorldManifest;
use rust_engine::engine::assets::asset_source::{self, clean};
use rust_engine::engine::assets::pak::Source;
use rust_engine::engine::collision::{paint_list_rel, scene_name, world_manifest_rel};
use std::collections::{BTreeMap, HashMap};

/// The list that a package was made with. Every other file of the paint has its hash in there.
pub struct PaintAsPacked {
    pub list: String,
    hash: u64,
}

impl PaintAsPacked {
    /// Whether nobody saved another one since.
    pub fn is_current(&self) -> bool {
        asset_source::read_bytes(&self.list).is_ok_and(|bytes| fnv1a_64(&bytes) == self.hash)
    }
}

/// Takes the files of the paint as they are now: those of a later save do not go with them.
/// To be called while nobody can save.
pub fn read(files: &mut BTreeMap<String, Source>) -> Result<(), String> {
    for (path, source) in files {
        let known = path.to_lowercase();
        let mut kinds = [".paint.ron", ".weights", ".far"].iter();
        if kinds.any(|kind| known.ends_with(kind)) {
            *source = Source::Bytes(bytes_of(path, source)?);
        }
    }
    Ok(())
}

/// The lists of these scenes. An error if one has paint that the game would not draw, or with a
/// line in it.
pub fn check(files: &BTreeMap<String, Source>) -> Result<Vec<PaintAsPacked>, String> {
    // Whatever its case, as the pak finds it.
    let key = |path: &str| clean(path).to_lowercase();
    let known: HashMap<_, _> = files.iter().map(|it| (key(it.0), it.1)).collect();
    let bytes = |path: &str| {
        let source = known.get(&key(path));
        let source = source.ok_or_else(|| format!("content/{path} is not there"))?;
        bytes_of(path, source)
    };
    let mut lists = Vec::new();
    for scene in files.keys() {
        let Some(list) = paint_list_rel(scene).filter(|list| files.contains_key(list)) else {
            continue;
        };
        let hash = check_list(scene, &list, bytes).map_err(|e| format!("content/{list}: {e}"))?;
        lists.push(PaintAsPacked { list, hash });
    }
    Ok(lists)
}

/// Its hash.
fn check_list(
    scene: &str,
    path: &str,
    bytes: impl Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<u64, String> {
    let world = world_manifest_rel(scene).unwrap_or_default();
    let world: WorldManifest = content_format::read(&bytes(&world)?)?;
    world.check(scene)?;
    let file = bytes(path)?;
    let list: PaintList = content_format::read(&file)?;
    list.check(&scene_name(scene).unwrap_or_default())?;
    for material in list.materials.iter().map(|it| &it.material) {
        let kind = kind_of(material).unwrap_or_default();
        if !["material", "matinst"].contains(&&*kind) {
            return Err(format!("'{material}' is no material"));
        }
        bytes(material)?;
    }
    let mut paint = Paint::new(world.sectors.iter().map(|sector| sector.coord.into()));
    for sector in &list.sectors {
        let weights = list.weights(sector, &bytes(&sector.weights)?);
        let weights = weights.map_err(|e| format!("content/{}: {e}", sector.weights))?;
        if Far::of(&weights).to_bytes() != bytes(&sector.far)? {
            return Err(format!(
                "content/{} is not made from {}",
                sector.far, sector.weights
            ));
        }
        if !paint.insert(sector.coord.into(), weights) {
            return Err(format!("the world has no sector {:?}", sector.coord));
        }
    }
    paint.check_edges()?;
    Ok(fnv1a_64(&file))
}
