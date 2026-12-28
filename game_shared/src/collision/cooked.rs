//! Reads the cooked collision of a whole scene, for programs that give it to a
//! server or play in it without the engine.

use std::path::Path;

use super::format::{manifest_hash, CollisionManifest};
use super::ChunkStore;
use crate::hash::fnv1a_64;

/// A cooked scene as a server stores it.
#[derive(Clone)]
pub struct CookedWorld {
    /// Of the manifest: what a client compares with the server's.
    pub hash: u64,
    /// The bytes of each `.ccol` file.
    pub cells: Vec<Vec<u8>>,
}

impl CookedWorld {
    /// What the manifest in `dir` lists, so that a file that is gone is an
    /// error and not a hole in the world. Whether it can be built, only
    /// [`Self::store`] knows.
    pub fn read(dir: &Path) -> Result<Self, String> {
        let read = |name: &str| {
            let path = dir.join(name);
            std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
        };
        let bytes = read("manifest.ron")?;
        let manifest: CollisionManifest = ron::de::from_bytes(&bytes)
            .map_err(|e| format!("{}: manifest.ron: {e}", dir.display()))?;
        let mut cells = Vec::with_capacity(manifest.chunks.len());
        for chunk in &manifest.chunks {
            let name = format!("{}_{}.ccol", chunk.coord[0], chunk.coord[1]);
            let cell = read(&name)?;
            if fnv1a_64(&cell) != chunk.content_hash {
                return Err(format!(
                    "{}: {name} is not what the manifest lists: cook the scene again",
                    dir.display()
                ));
            }
            cells.push(cell);
        }
        Ok(Self {
            hash: manifest_hash(&bytes),
            cells,
        })
    }

    pub fn cell_hashes(&self) -> Vec<u64> {
        self.cells.iter().map(|cell| fnv1a_64(cell)).collect()
    }

    /// Builds all cells, as the server does.
    pub fn store(&self) -> Result<ChunkStore, String> {
        let mut store = ChunkStore::new();
        for cell in &self.cells {
            store.insert_chunk(cell).map_err(|e| e.to_string())?;
        }
        if store.is_empty() || store.len() != self.cells.len() {
            return Err("no cells, or two for one place".into());
        }
        Ok(store)
    }
}
