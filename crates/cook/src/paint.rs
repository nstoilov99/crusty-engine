//! The paint of the ground. A package has the files as they were saved, if they go together.

use crate::binary::{bytes_of, kind_of};
use game_shared::hash::fnv1a_64;
use game_shared::paint::{Far, Paint, PaintList};
use game_shared::world_manifest::WorldManifest;
use rust_engine::engine::assets::asset_source::{self, clean};
use rust_engine::engine::assets::pak::Source;
use rust_engine::engine::collision::{paint_list_rel, scene_name, world_manifest_rel};
use rust_engine::engine::rendering::rendering_3d::MaterialInstanceDef;
use std::collections::{BTreeMap, HashMap};

/// What the paint of a scene was checked with. Its other files have their hashes in the list.
pub struct PaintAsPacked {
    pub list: String,
    /// Of the list and of the manifest of its world, by their paths.
    hashes: [(String, u64); 2],
}

impl PaintAsPacked {
    /// Whether nobody saved others since.
    pub fn is_current(&self) -> bool {
        self.hashes.iter().all(|(path, hash)| {
            asset_source::read_bytes(path).is_ok_and(|bytes| fnv1a_64(&bytes) == *hash)
        })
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
        let hashes = check_list(scene, &list, bytes);
        let hashes = hashes.map_err(|e| format!("content/{list}: {e}"))?;
        lists.push(PaintAsPacked { list, hashes });
    }
    Ok(lists)
}

fn check_list(
    scene: &str,
    path: &str,
    bytes: impl Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<[(String, u64); 2], String> {
    let manifest = world_manifest_rel(scene).unwrap_or_default();
    let world_file = bytes(&manifest)?;
    let world: WorldManifest = content_format::read(&world_file)?;
    world.check(scene)?;
    let file = bytes(path)?;
    let list: PaintList = content_format::read(&file)?;
    list.check(&scene_name(scene).unwrap_or_default())?;
    for material in list.materials.iter().map(|it| &it.material) {
        let file = bytes(material)?;
        match kind_of(material).unwrap_or_default().as_str() {
            "material" => {}
            "matinst" => {
                let instance: MaterialInstanceDef = content_format::read(&file)?;
                bytes(&instance.base_material).map_err(|e| format!("{material}: {e}"))?;
            }
            _ => return Err(format!("'{material}' is no material")),
        }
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
    let files = [(path.to_string(), file), (manifest, world_file)];
    Ok(files.map(|(path, file)| (path, fnv1a_64(&file))))
}
