//! Disk output and headless model resolution for cooked collision.
//!
//! Cooked chunks live under `content/collision/<scene_stem>/` as
//! `<x>_<y>.ccol` files plus a `manifest.ron`. The directory is owned by the
//! cooker and fully replaced on each cook.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use game_shared::collision::format::{CollisionManifest, FORMAT_VERSION};
use game_shared::hash::fnv1a_64;

use super::cook::{CookedScene, COOKER_VERSION_HASH};
use super::{collision_dir_rel, scene_stem};
use crate::engine::assets::asset_source::{self, AssetFiles};
use crate::engine::assets::model_loader::{self, Model};

/// [`collision_dir_rel`] under the active content root; `None` too when no
/// content root has been initialized.
pub fn collision_dir_for_scene(scene_relative: &str) -> Option<PathBuf> {
    let own = collision_dir_rel(scene_relative)?;
    asset_source::content_root_path().map(|root| root.join(own))
}

/// Headless model resolution for cooking, of the file that is drawn: content-relative `mesh_path` →
/// CPU-side model (no GPU upload, no cache). Load failures surface as cook
/// warnings, so errors are folded into `None` here.
pub fn load_model_from_content(mesh_path: &str) -> Option<Arc<Model>> {
    let model = model_loader::read_model(&AssetFiles::game(), mesh_path);
    model.ok().map(Arc::new)
}

/// Content-relative world-manifest path for a scene (M4 streaming):
/// `world/<stem>.world.ron`.
pub fn world_manifest_rel(scene_relative: &str) -> String {
    format!("world/{}.world.ron", scene_stem(scene_relative))
}

/// Extra cook sources from the scene's world manifest, if one exists:
/// (cell root GUID, mesh path), cooked at identity transform since cell
/// meshes bake world placement. Read/parse failures degrade to an empty list
/// (a manifest-less scene simply has no streamed cells).
pub fn manifest_cell_sources(scene_relative: &str) -> Vec<(uuid::Uuid, String)> {
    let Ok(text) = asset_source::read_string(&world_manifest_rel(scene_relative)) else {
        return Vec::new();
    };
    let Ok(m) = ron::from_str::<game_shared::world_manifest::WorldManifest>(&text) else {
        return Vec::new();
    };
    m.cells
        .iter()
        .filter_map(|c| {
            uuid::Uuid::parse_str(&c.root_entity_guid)
                .ok()
                .map(|guid| (guid, c.mesh.clone()))
        })
        .collect()
}

/// Staleness hash for the manifest's `scene_hash`: `fnv1a_64` of the scene
/// file bytes, folded with the world-manifest bytes (if any) and the bytes of
/// every mesh FILE that feeds the cook (`StaticCollision` entities plus
/// world-manifest cells). Scene-byte hashing alone is not enough — the
/// common generator iteration (tweak height function → meshes change, scene
/// byte-identical) must not silently skip re-cooking.
pub fn scene_content_hash(scene_relative: &str) -> Option<u64> {
    let fold_in = |hash: u64, path: &str, content_hash: u64| {
        let mut fold = Vec::with_capacity(8 + path.len() + 8);
        fold.extend_from_slice(&hash.to_le_bytes());
        fold.extend_from_slice(path.as_bytes());
        fold.extend_from_slice(&content_hash.to_le_bytes());
        fnv1a_64(&fold)
    };

    let scene_bytes = asset_source::read_bytes(scene_relative).ok()?;
    let mut hash = fnv1a_64(&scene_bytes);
    let mut paths = collision_mesh_paths(&scene_bytes);

    let manifest_rel = world_manifest_rel(scene_relative);
    if let Ok(bytes) = asset_source::read_bytes(&manifest_rel) {
        hash = fold_in(hash, &manifest_rel, fnv1a_64(&bytes));
        paths.extend(
            manifest_cell_sources(scene_relative)
                .into_iter()
                .map(|(_, mesh)| mesh),
        );
        paths.sort();
        paths.dedup();
    }

    for path in paths {
        let path = model_loader::model_file(&AssetFiles::game(), &path);
        let mesh_hash = asset_source::read_bytes(&path)
            .ok()
            .map(|b| fnv1a_64(&b))
            .unwrap_or(0); // missing file still folds the path → hash flips when it appears
        hash = fold_in(hash, &path, mesh_hash);
    }
    Some(hash)
}

/// Content-relative mesh files whose bytes affect cooked collision: the
/// non-primitive `mesh_path` of every entity carrying `StaticCollision`.
/// Sorted + deduped for a stable fold order. Parse failures degrade to an
/// empty list (the scene-byte hash still guards those).
fn collision_mesh_paths(scene_bytes: &[u8]) -> Vec<String> {
    use crate::engine::scene::{read_scene, ComponentData};
    let Ok(text) = std::str::from_utf8(scene_bytes) else {
        return Vec::new();
    };
    // The path is only for ids, which are not looked at.
    let Ok(scene) = read_scene(text, "") else {
        return Vec::new();
    };
    let mut paths: Vec<String> = scene
        .file
        .entities
        .iter()
        .filter(|e| {
            e.components
                .iter()
                .any(|c| matches!(c, ComponentData::StaticCollision))
        })
        .filter_map(|e| {
            e.components.iter().find_map(|c| match c {
                ComponentData::MeshRenderer { mesh_path, .. }
                    if !mesh_path.is_empty() && !mesh_path.starts_with("__primitive__/") =>
                {
                    Some(mesh_path.clone())
                }
                _ => None,
            })
        })
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

/// Cheap staleness check: `true` iff a manifest exists for the scene and was
/// produced by the current cooker/format from byte-identical scene contents.
/// Conservative — any read/parse failure means "not current".
pub fn cook_is_current(scene_relative: &str) -> bool {
    let Some(hash) = scene_content_hash(scene_relative) else {
        return false;
    };
    let Some(m) = manifest_on_disk(scene_relative) else {
        return false;
    };
    m.format_version == FORMAT_VERSION
        && m.cooker_hash == COOKER_VERSION_HASH
        && m.scene_hash == hash
}

/// Whether the chunks that the scene's manifest names are there, as it names them.
pub fn cook_is_whole(scene_relative: &str) -> bool {
    let (Some(dir), Some(manifest)) = (
        collision_dir_rel(scene_relative),
        manifest_on_disk(scene_relative),
    ) else {
        return false;
    };
    manifest.chunks.iter().all(|chunk| {
        let name = chunk_name(chunk.coord.into());
        let bytes = asset_source::read_bytes(&format!("{dir}/{name}"));
        bytes.is_ok_and(|bytes| fnv1a_64(&bytes) == chunk.content_hash)
    })
}

fn manifest_on_disk(scene_relative: &str) -> Option<CollisionManifest> {
    ron::from_str(&manifest_text_on_disk(scene_relative)?).ok()
}

fn manifest_text_on_disk(scene_relative: &str) -> Option<String> {
    let dir = collision_dir_rel(scene_relative)?;
    asset_source::read_string(&format!("{dir}/{MANIFEST}")).ok()
}

/// Full headless cook for one scene: load into a fresh world, cook, write.
/// Returns (chunk count, cook warnings). Used by build/export paths that must
/// guarantee current collision before packing.
pub fn cook_scene_headless(scene_relative: &str) -> Result<(usize, Vec<String>), String> {
    cook_scene_file(scene_relative, &|_| {})?.write()
}

/// A scene file's collision that is cooked and not on disk yet.
pub struct CookedFile {
    scene: String,
    dir: PathBuf,
    cooked: CookedScene,
    /// The meshes that could not be read, and why.
    missing: Vec<String>,
}

impl CookedFile {
    /// The manifest on disk, if it has the same collision. The scene can change in
    /// what has none, and a client and a server need the same manifest to the byte.
    fn manifest_of_the_same(&self) -> Option<String> {
        let text = manifest_text_on_disk(&self.scene)?;
        let mut manifest: CollisionManifest = ron::from_str(&text).ok()?;
        manifest.scene_hash = self.cooked.manifest.scene_hash;
        (manifest == self.cooked.manifest).then_some(text)
    }

    /// Whether the scene's file is still the one that was cooked.
    pub fn is_current(&self) -> bool {
        scene_content_hash(&self.scene) == Some(self.cooked.manifest.scene_hash)
    }

    /// The files of the cook, by content-relative path and the manifest first, and
    /// the warnings. The manifest is that on disk if only the scene's hash is
    /// another. An error if a mesh is missing: things would fall through the floor.
    #[allow(clippy::type_complexity)]
    pub fn into_files(self) -> Result<(Vec<(String, Vec<u8>)>, Vec<String>), String> {
        if !self.is_current() {
            return Err(format!("'{}' changed while it was cooked", self.scene));
        }
        if !self.missing.is_empty() {
            return Err(self.missing.join(", "));
        }
        let dir = collision_dir_rel(&self.scene).ok_or("a scene with no name")?;
        let manifest = match self.manifest_of_the_same() {
            Some(text) => text,
            None => manifest_text(&self.cooked).map_err(|e| e.to_string())?,
        };
        let mut files = vec![(format!("{dir}/{MANIFEST}"), manifest.into_bytes())];
        let chunks = self.cooked.chunks.into_iter();
        files.extend(chunks.map(|(at, bytes)| (format!("{dir}/{}", chunk_name(at)), bytes)));
        Ok((files, self.cooked.warnings))
    }

    /// Replace the scene's cook on disk. Returns (chunk count, cook warnings).
    pub fn write(self) -> Result<(usize, Vec<String>), String> {
        if !self.is_current() {
            return Err(format!("'{}' changed while it was cooked", self.scene));
        }
        let Self { dir, cooked, .. } = self;
        write_cooked_scene(&dir, &cooked).map_err(|e| format!("write '{}': {e}", dir.display()))?;
        Ok((cooked.chunks.len(), cooked.warnings))
    }
}

/// Cook a scene from its file. `progress` is told how much is done, from 0 to
/// 1: loading the meshes takes most of the time.
pub fn cook_scene_file(scene_relative: &str, progress: &dyn Fn(f32)) -> Result<CookedFile, String> {
    let hash =
        scene_content_hash(scene_relative).ok_or_else(|| format!("read '{scene_relative}'"))?;
    let mut world = crate::engine::ecs::World::new();
    crate::engine::scene::scene_serializer::load_scene(&mut world, scene_relative)
        .map_err(|e| format!("load '{scene_relative}': {e}"))?;
    let stem = scene_stem(scene_relative);
    let cells = manifest_cell_sources(scene_relative);
    let mut missing = Vec::new();
    let mut loader = |mesh: &str| {
        let model = model_loader::read_model(&AssetFiles::game(), mesh);
        let model = model.map_err(|e| missing.push(format!("{mesh}: {e}")));
        model.ok().map(Arc::new)
    };
    let mut cooked = super::cook::cook_scene(&world, &stem, &cells, &mut loader, progress);
    cooked.manifest.scene_hash = hash;
    let dir = collision_dir_for_scene(scene_relative)
        .ok_or_else(|| "no content root, or a scene with no name".to_string())?;
    let scene = scene_relative.to_string();
    Ok(CookedFile {
        scene,
        dir,
        cooked,
        missing,
    })
}

/// Write chunks + manifest to `dir`, replacing any previous cook output
/// (the directory is cooker-owned build output).
pub fn write_cooked_scene(dir: &Path, cooked: &CookedScene) -> io::Result<()> {
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    fs::create_dir_all(dir)?;
    for (at, bytes) in &cooked.chunks {
        fs::write(dir.join(chunk_name(*at)), bytes)?;
    }
    fs::write(dir.join(MANIFEST), manifest_text(cooked)?)
}

const MANIFEST: &str = "manifest.ron";

fn chunk_name(at: glam::IVec2) -> String {
    format!("{}_{}.ccol", at.x, at.y)
}

fn manifest_text(cooked: &CookedScene) -> io::Result<String> {
    ron::ser::to_string_pretty(&cooked.manifest, ron::ser::PrettyConfig::default())
        .map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::collision_mesh_paths;

    #[test]
    fn collision_mesh_paths_filters_and_dedups() {
        let scene = r#"(
            version: "1.0",
            name: "t",
            entities: [
                (name: "a", components: [
                    (type: "MeshRenderer", mesh_path: "models/b.mesh"),
                    (type: "StaticCollision"),
                ]),
                (name: "a2", components: [
                    (type: "MeshRenderer", mesh_path: "models/b.mesh"),
                    (type: "StaticCollision"),
                ]),
                (name: "prim", components: [
                    (type: "MeshRenderer", mesh_path: "__primitive__/Cube"),
                    (type: "StaticCollision"),
                ]),
                (name: "no_collision", components: [
                    (type: "MeshRenderer", mesh_path: "models/c.mesh"),
                ]),
            ],
        )"#;
        assert_eq!(
            collision_mesh_paths(scene.as_bytes()),
            vec!["models/b.mesh"]
        );
    }
}
