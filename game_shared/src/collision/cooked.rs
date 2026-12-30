//! Reads the cooked collision of a whole scene, for programs that give it to a
//! server or play in it without the engine.

use std::path::Path;

use super::format::{collision_hash, CollisionManifest, ManifestChunk};
use super::ChunkStore;
use crate::hash::fnv1a_64;

/// A cooked scene as a server stores it.
#[derive(Clone)]
pub struct CookedWorld {
    /// The [`collision_hash`]: what a client compares with the server's.
    pub hash: u64,
    pub cells: Vec<CookedCell>,
}

#[derive(Clone)]
pub struct CookedCell {
    pub chunk: ManifestChunk,
    /// Of its `.ccol` file.
    pub bytes: Vec<u8>,
}

impl CookedWorld {
    /// The cooked scene in the folder `dir`.
    pub fn read(dir: &Path) -> Result<Self, String> {
        Self::read_with(&dir.display().to_string(), |name| {
            std::fs::read(dir.join(name)).map_err(|e| e.to_string())
        })
    }

    /// What the manifest lists, so that a file that is gone is an error and not a
    /// hole in the world. `read` gives a file by its name; `folder` is for errors.
    /// Whether it can be built, only [`Self::store`] knows.
    pub fn read_with(
        folder: &str,
        read: impl Fn(&str) -> Result<Vec<u8>, String>,
    ) -> Result<Self, String> {
        let at = |name: &str, e: String| format!("{folder}/{name}: {e}");
        let read = |name: &str| read(name).map_err(|e| at(name, e));
        let manifest: CollisionManifest = ron::de::from_bytes(&read("manifest.ron")?)
            .map_err(|e| at("manifest.ron", e.to_string()))?;
        let mut cells = Vec::with_capacity(manifest.chunks.len());
        for chunk in &manifest.chunks {
            let name = format!("{}_{}.ccol", chunk.coord[0], chunk.coord[1]);
            let bytes = read(&name)?;
            if fnv1a_64(&bytes) != chunk.content_hash {
                let e = "it is not what the manifest lists, cook the scene again";
                return Err(at(&name, e.into()));
            }
            let chunk = chunk.clone();
            cells.push(CookedCell { chunk, bytes });
        }
        Ok(Self {
            hash: collision_hash(&manifest.chunks),
            cells,
        })
    }

    /// Builds all cells, as the server does.
    pub fn store(&self) -> Result<ChunkStore, String> {
        let cells = self.cells.iter();
        ChunkStore::from_cells(cells.map(|cell| Ok((cell.chunk.coord.into(), &cell.bytes))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_is_that_of_the_cells_however_the_manifest_is_written() {
        let cells = [("0_0.ccol", b"a"), ("-1_3.ccol", b"b")];
        let chunks = [([0, 0], b"a"), ([-1, 3], b"b")].map(|(coord, cell)| ManifestChunk {
            coord,
            content_hash: fnv1a_64(cell),
        });
        let mut manifest = CollisionManifest {
            scene: "test".into(),
            format_version: 1,
            cooker_hash: 0,
            scene_hash: 0,
            chunk_size: 64.0,
            chunks: chunks.to_vec(),
        };
        let read = |text: &str| {
            CookedWorld::read_with("here", |name| {
                let cell = cells.iter().find(|(cell, _)| *cell == name);
                match name {
                    "manifest.ron" => Ok(text.as_bytes().to_vec()),
                    _ => cell.map(|(_, b)| b.to_vec()).ok_or("gone".into()),
                }
            })
        };
        let pretty = ron::ser::to_string_pretty(&manifest, Default::default()).expect("RON");
        let world = read(&pretty).expect("cooked");
        (manifest.scene_hash, manifest.chunks) = (5, vec![chunks[1].clone(), chunks[0].clone()]);
        let short = ron::to_string(&manifest).expect("RON");
        assert_ne!(pretty, short);
        assert_eq!(read(&short).expect("cooked").hash, world.hash);
        assert_eq!(world.hash, collision_hash(&chunks));

        manifest.chunks[0].content_hash += 1;
        let changed = ron::to_string(&manifest).expect("RON");
        assert!(read(&changed).is_err_and(|e| e.starts_with("here/-1_3.ccol: ")));
        manifest.chunks[0].coord = [9, 9];
        let gone = ron::to_string(&manifest).expect("RON");
        assert!(read(&gone).is_err_and(|e| e == "here/9_9.ccol: gone"));
        assert!(read("?").is_err_and(|e| e.starts_with("here/manifest.ron: ")));
    }
}
