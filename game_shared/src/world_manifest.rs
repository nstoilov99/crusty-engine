//! World manifest (M3): cell/zone orchestration metadata for a partitioned
//! world, separate from the scene so M4's streaming loader can read it
//! without loading (or parsing) scene entities.
//!
//! Cell bounds are derived from `coord × cell_size` — never stored. The paths of
//! heights and chunks are explicit dependencies (content-relative), not derived from
//! naming conventions.

use crate::collision::heights::is_in_reach;
use crate::terrain::SECTOR_CELLS;
use serde::{Deserialize, Serialize};

/// The version that is supported.
pub const WORLD_MANIFEST_VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldManifest {
    pub version: u32,
    /// Content-relative scene path (e.g. `scenes/greybox.scene`).
    pub scene: String,
    /// Cell edge length in meters (matches `world_grid::CHUNK_SIZE`).
    pub cell_size: f32,
    /// Provisional character-controller limits the traversal gym is built
    /// around. M6 reads these instead of re-inventing them.
    pub controller_ref: ControllerRef,
    /// Where the ground of the cells is, one for each 4 × 4 of them.
    pub sectors: Vec<SectorEntry>,
    pub cells: Vec<CellEntry>,
    pub zones: Vec<ZoneEntry>,
    pub spawn_points: Vec<SpawnPoint>,
}

impl content_format::Content for WorldManifest {
    const KIND: &'static str = "world manifest";
}

impl WorldManifest {
    /// Why this scene cannot stream with it, if so.
    pub fn check(&self, scene: &str) -> Result<(), String> {
        if self.version != WORLD_MANIFEST_VERSION {
            let version = self.version;
            return Err(format!(
                "world manifest v{version} != supported v{WORLD_MANIFEST_VERSION}"
            ));
        }
        if self.scene != scene {
            return Err(format!("it is for '{}', not '{scene}'", self.scene));
        }
        let cell_of = |sector: &SectorEntry| sector.coord.map(|at| at.saturating_mul(SECTOR_CELLS));
        let sectors = self.sectors.iter().map(cell_of);
        let mut cells = self.cells.iter().map(|cell| cell.coord).chain(sectors);
        if let Some([x, y]) = cells.find(|&cell| !is_in_reach(cell.into())) {
            return Err(format!("cell {x}, {y} is too far away"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ControllerRef {
    pub slope_limit_deg: f32,
    pub step_height: f32,
    pub jump_gap: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SectorEntry {
    /// `terrain::sector_of` its cells.
    pub coord: [i32; 2],
    /// Content-relative path of a `terrain::Sector`.
    pub heights: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CellEntry {
    /// Cell coordinate on the world grid (floor semantics, may be negative).
    pub coord: [i32; 2],
    pub zone_id: u32,
    /// GUID of the cell's root entity in the scene.
    pub root_entity_guid: String,
    /// Content-relative cooked collision chunk path.
    pub collision_chunk: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoneEntry {
    pub id: u32,
    pub cells: Vec<[i32; 2]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpawnPoint {
    pub name: String,
    /// World Z-up position.
    pub position: [f32; 3],
}
