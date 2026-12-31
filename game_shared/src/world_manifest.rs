//! World manifest (M3): cell/zone orchestration metadata for a partitioned
//! world, separate from the scene so M4's streaming loader can read it
//! without loading (or parsing) scene entities.
//!
//! Cell bounds are derived from `coord × cell_size` — never stored. The paths of
//! heights and chunks are explicit dependencies (content-relative), not derived from
//! naming conventions.

use crate::collision::heights::is_in_reach;
use crate::props::{PropKind, PropList};
use crate::terrain::SECTOR_CELLS;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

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
    /// What the props of all lists are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prop_kinds: Vec<PropKind>,
    /// Those that are always there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large_props: Option<PropList>,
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
        // Spelled in the one way that the client, the cook and a package all understand.
        let is_file = |path: &str, kind: &str| match path.ends_with(kind) && is_below_the_root(path)
        {
            true => Ok(()),
            false => Err(format!(
                "'{path}' is no path of a {kind} file below `content`"
            )),
        };
        for sector in &self.sectors {
            is_file(&sector.heights, ".heights")?;
        }
        for kind in &self.prop_kinds {
            is_file(&kind.material, ".material")?;
            let mut meshes = [&kind.mesh].into_iter().chain(&kind.collision);
            if let Some(mesh) = meshes.find(|mesh| !is_below_the_root(mesh)) {
                return Err(format!("'{mesh}' is no path below `content`"));
            }
        }
        let of_sectors = self.sectors.iter().filter_map(|it| it.props.as_ref());
        let mut paths = HashSet::new();
        for list in of_sectors.chain(&self.large_props) {
            is_file(&list.path, ".props")?;
            // All of it would be there twice.
            if !paths.insert(list.path.to_uppercase()) {
                return Err(format!("'{}' is there twice", list.path));
            }
            let (counts, kinds) = (list.counts.len(), self.prop_kinds.len());
            if counts != kinds {
                return Err(format!("'{}' counts {counts} kinds of {kinds}", list.path));
            }
        }
        let (mut places, mut files) = (HashSet::new(), HashSet::new());
        for SectorEntry { coord, heights, .. } in &self.sectors {
            // Windows does not tell capital letters apart.
            if !places.insert(coord) || !files.insert(heights.to_uppercase()) {
                return Err(format!("sector {coord:?} or '{heights}' is there twice"));
            }
        }
        let is_id = |cell: &CellEntry| uuid::Uuid::parse_str(&cell.root_entity_guid).is_ok();
        if let Some(cell) = self.cells.iter().find(|cell| !is_id(cell)) {
            let (at, id) = (cell.coord, &cell.root_entity_guid);
            return Err(format!("cell {at:?} has '{id}', which is no id"));
        }
        Ok(())
    }
}

/// Whatever the system: `C:x` and `a\b` are names on Linux and paths on Windows.
pub fn is_below_the_root(path: &str) -> bool {
    let is_name = |part: &str| !matches!(part, "" | "." | "..") && !part.contains(['\\', ':']);
    path.split('/').all(is_name)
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
    /// Those that are there as long as the sector shows its cells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub props: Option<PropList>,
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
    /// Where its players start and come back, if the world runs as many zones. World
    /// Z-up, on the ground.
    pub spawn_point: [f32; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpawnPoint {
    pub name: String,
    /// World Z-up position.
    pub position: [f32; 3],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mistake_in_a_manifest_is_found_before_it_is_used() {
        let manifest = |sector: [i32; 2], heights: &str, cell: [i32; 2], id: &str| WorldManifest {
            version: WORLD_MANIFEST_VERSION,
            scene: "scenes/a.scene".into(),
            cell_size: 64.0,
            controller_ref: ControllerRef {
                slope_limit_deg: 45.0,
                step_height: 0.3,
                jump_gap: 2.0,
            },
            sectors: vec![SectorEntry {
                coord: sector,
                heights: heights.into(),
                props: None,
            }],
            cells: vec![CellEntry {
                coord: cell,
                zone_id: 0,
                root_entity_guid: id.into(),
                collision_chunk: String::new(),
            }],
            zones: Vec::new(),
            spawn_points: Vec::new(),
            prop_kinds: Vec::new(),
            large_props: None,
        };
        const ID: &str = "67e55044-10b1-426f-9247-bb680e5fe0c8";
        let check = |sector, heights, cell, id| {
            let manifest = manifest(sector, heights, cell, id);
            manifest.check("scenes/a.scene").err()
        };
        let good = "terrain/a/0_0.heights";
        assert_eq!(check([-8192, 8191], good, [-32768, 32767], ID), None);
        assert!(check([i32::MAX, 0], good, [0, 0], ID).is_some());
        assert!(check([0, 0], good, [0, 32768], ID).is_some());
        assert!(check([0, 0], good, [0, 0], "").is_some());
        for path in [
            "",
            "terrain/west.bin",
            "/terrain/a.heights",
            "terrain//a.heights",
            "terrain/./a.heights",
            "terrain/../a.heights",
            "../content/terrain/a.heights",
            "terrain\\a.heights",
            "C:/terrain/a.heights",
        ] {
            assert!(check([0, 0], path, [0, 0], ID).is_some(), "{path}");
        }

        let list = |path: &str, counts: &[u32]| {
            Some(PropList {
                path: path.into(),
                counts: counts.into(),
            })
        };
        let check = |mesh: &str, material: &str, collision: Option<&str>, large, small| {
            let mut manifest = manifest([0, 0], good, [0, 0], ID);
            let (mesh, material) = (mesh.into(), material.into());
            manifest.prop_kinds = vec![PropKind {
                mesh,
                material,
                collision: collision.map(str::to_string),
            }];
            manifest.large_props = large;
            manifest.sectors[0].props = small;
            manifest.check("scenes/a.scene").is_ok()
        };
        let (mesh, material) = ("models/a.mesh", "materials/a.material");
        let props = || list("props/a.props", &[3]);
        let others = || list("props/b.props", &[3]);
        assert!(check(mesh, material, None, props(), others()));
        assert!(!check(mesh, material, None, props(), props()));
        assert!(check(mesh, material, None, None, None));
        assert!(!check("../a.mesh", material, None, props(), others()));
        assert!(!check(mesh, "", None, props(), others()));
        assert!(check(mesh, material, Some(mesh), None, None));
        assert!(!check(mesh, material, Some("../a.mesh"), None, None));
        for wrong in [list("props/a.bin", &[3]), list("props/a.props", &[3, 4])] {
            assert!(!check(mesh, material, None, wrong.clone(), None));
            assert!(!check(mesh, material, None, None, wrong));
        }

        // Two sectors, of which a save would write one file for both.
        let two = |coord, heights: &str| {
            let mut manifest = manifest([0, 0], good, [0, 0], ID);
            let heights = heights.to_string();
            manifest.sectors.push(SectorEntry {
                coord,
                heights,
                props: None,
            });
            manifest.check("scenes/a.scene").err()
        };
        assert_eq!(two([1, 0], "terrain/a/1_0.heights"), None);
        assert!(two([0, 0], "terrain/a/1_0.heights").is_some());
        assert!(two([1, 0], "terrain/A/0_0.heights").is_some());
        // There are two small ones of this letter.
        let [one, other] = ["\u{3c3}", "\u{3c2}"].map(|it| format!("props/a{it}.props"));
        assert!(!check(
            mesh,
            material,
            None,
            list(&one, &[3]),
            list(&other, &[3])
        ));
        let mut greek = manifest([0, 0], "terrain/a\u{3c3}/0.heights", [0, 0], ID);
        greek.sectors.push(SectorEntry {
            coord: [1, 0],
            heights: "terrain/a\u{3c2}/0.heights".into(),
            props: None,
        });
        assert!(greek.check("scenes/a.scene").is_err());
    }
}
