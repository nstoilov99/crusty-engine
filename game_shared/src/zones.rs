//! The zones of a world: each has a server database of its own (ADR 0006,
//! identity contract § 9). Read from the world manifest by whoever publishes them;
//! a server and its clients get them from the table `zone`.

use std::collections::{BTreeMap, BTreeSet};

use glam::{IVec2, Vec2, Vec3};

use crate::world_grid::{chunk_coord, chunk_origin, near_cells, CHUNK_SIZE};
use crate::world_manifest::WorldManifest;

/// New players start in this zone, and its database has the name of the world.
pub const START_ZONE: u32 = 0;

/// The spawn point in the manifest that a world of one zone has. With many, it
/// has to be in the start zone.
const DEFAULT_SPAWN: &str = "default_spawn";

/// How far a zone's spawn point has to be from every other zone: its NPCs stay
/// within 8.5 m of it, and those have to keep 12 m away from a border.
pub const SPAWN_TO_BORDER_M: f32 = 20.5;

#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    pub id: u32,
    /// The name of its database.
    pub database: String,
    pub cells: Vec<IVec2>,
    /// On the ground.
    pub spawn_point: Vec3,
}

/// The places whose collision a zone has, as far as the world has any there: its
/// own cells and the margin around them.
pub fn area(cells: &[IVec2]) -> BTreeSet<(i32, i32)> {
    let around = cells.iter().flat_map(|cell| near_cells(*cell));
    around.map(IVec2::into).collect()
}

/// Whether two zones are neighbours, by their cells. A corner is enough.
pub fn touch(a: &[IVec2], b: &[IVec2]) -> bool {
    a.iter().any(|a| {
        let near = |b: &IVec2| (*a - *b).abs().max_element() <= 1;
        b.iter().any(near)
    })
}

/// Whether these zones can be a world whose collision is in the cells of
/// `collision` (contract § 9.1).
pub fn check(zones: &[Zone], collision: &[IVec2]) -> Result<(), String> {
    let mut places = BTreeSet::new();
    for cell in collision {
        if !places.insert((cell.x, cell.y)) {
            return Err(format!("the collision of cell {cell} is there twice"));
        }
    }
    let mut ids = BTreeSet::new();
    let mut owner = BTreeMap::new();
    for Zone { id, cells, .. } in zones {
        // `test_character_id` has room for these.
        if *id >= u16::MAX.into() {
            return Err(format!("{id} is too high for the number of a zone"));
        }
        if !ids.insert(*id) {
            return Err(format!("two zones have the number {id}"));
        }
        for cell in cells {
            if let Some(other) = owner.insert((cell.x, cell.y), *id) {
                return Err(format!("cell {cell} is in zone {other} and in {id}"));
            }
            if !places.contains(&(cell.x, cell.y)) {
                return Err(format!("cell {cell} of zone {id} has no collision"));
            }
        }
    }
    let astray = |zone: &&Zone| !zone.cells.contains(&chunk_coord(zone.spawn_point));
    if let Some(Zone { id, .. }) = zones.iter().find(astray) {
        return Err(format!("the spawn point of zone {id} is not in it"));
    }
    match ids.contains(&START_ZONE) {
        true => Ok(()),
        false => Err(format!(
            "there is no zone {START_ZONE}, where players start"
        )),
    }
}

/// The zones of `world`, by number: those of the manifest, or a single one with
/// all cells.
pub fn zones(manifest: &WorldManifest, world: &str, many: bool) -> Result<Vec<Zone>, String> {
    let mut spawns = manifest.spawn_points.iter();
    let spawn = spawns.find(|point| point.name == DEFAULT_SPAWN);
    let spawn = Vec3::from(
        spawn
            .ok_or(format!("no spawn point '{DEFAULT_SPAWN}'"))?
            .position,
    );
    let all: Vec<IVec2> = manifest.cells.iter().map(|c| c.coord.into()).collect();
    if !many {
        let zones = vec![Zone {
            id: START_ZONE,
            database: world.to_string(),
            cells: all.clone(),
            spawn_point: spawn,
        }];
        return check(&zones, &all).map(|()| zones);
    }

    let mut zones: Vec<Zone> = Vec::new();
    for entry in &manifest.zones {
        zones.push(Zone {
            id: entry.id,
            database: match entry.id {
                START_ZONE => world.to_string(),
                id => format!("{world}-{id}"),
            },
            cells: entry.cells.iter().map(|cell| (*cell).into()).collect(),
            spawn_point: entry.spawn_point.into(),
        });
    }
    zones.sort_by_key(|zone| zone.id);
    check(&zones, &all)?;
    for cell in &manifest.cells {
        let place = cell.coord.into();
        let zone = zones.iter().find(|zone| zone.cells.contains(&place));
        if zone.map(|zone| zone.id) != Some(cell.zone_id) {
            return Err(format!("cell {place} is not in its zone {}", cell.zone_id));
        }
    }
    if !zones[0].cells.contains(&chunk_coord(spawn)) {
        return Err(format!("'{DEFAULT_SPAWN}' is not in zone {START_ZONE}"));
    }
    for zone in &zones {
        let (id, at) = (zone.id, zone.spawn_point);
        let others = zones.iter().filter(|other| other.id != id);
        let nearest = others
            .flat_map(|other| &other.cells)
            .map(|cell| distance(*cell, at.truncate()))
            .fold(f32::INFINITY, f32::min);
        if nearest < SPAWN_TO_BORDER_M {
            return Err(format!(
                "the spawn point of zone {id} is {nearest} m from a border, not {SPAWN_TO_BORDER_M}"
            ));
        }
    }
    Ok(zones)
}

/// From a cell, seen from above.
fn distance(cell: IVec2, to: Vec2) -> f32 {
    let min = chunk_origin(cell);
    to.distance(to.clamp(min, min + CHUNK_SIZE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world_manifest::{CellEntry, ControllerRef, SpawnPoint, ZoneEntry};

    fn world(zones: Vec<(u32, Vec<[i32; 2]>, [f32; 3])>) -> WorldManifest {
        let zones: Vec<ZoneEntry> = zones
            .into_iter()
            .map(|(id, cells, spawn_point)| ZoneEntry {
                id,
                cells,
                spawn_point,
            })
            .collect();
        let cell = |zone_id, coord| CellEntry {
            coord,
            zone_id,
            root_entity_guid: String::new(),
            mesh: String::new(),
            collision_chunk: String::new(),
        };
        WorldManifest {
            version: 1,
            scene: String::new(),
            cell_size: CHUNK_SIZE,
            controller_ref: ControllerRef {
                slope_limit_deg: 45.0,
                step_height: 0.4,
                jump_gap: 3.0,
            },
            cells: zones
                .iter()
                .flat_map(|z| z.cells.iter().map(|c| cell(z.id, *c)))
                .collect(),
            zones,
            spawn_points: vec![SpawnPoint {
                name: DEFAULT_SPAWN.into(),
                position: [0.0, 0.0, 8.0],
            }],
        }
    }

    const WEST: [f32; 3] = [-32.0, 32.0, 1.0];
    const EAST: [f32; 3] = [32.0, 32.0, 2.0];
    const FAR: [f32; 3] = [160.0, 32.0, 3.0];

    fn three() -> Vec<(u32, Vec<[i32; 2]>, [f32; 3])> {
        vec![
            (5, vec![[2, 0]], FAR),
            (1, vec![[-1, 0]], WEST),
            (0, vec![[0, 0], [1, 0]], EAST),
        ]
    }

    #[test]
    fn many_zones_and_one() {
        let manifest = world(three());
        let many = zones(&manifest, "w", true).expect("valid");
        let seen: Vec<_> = many.iter().map(|z| (z.id, z.database.as_str())).collect();
        assert_eq!(seen, [(0, "w"), (1, "w-1"), (5, "w-5")]);
        assert_eq!(many[0].spawn_point, Vec3::from(EAST));

        let one = zones(&manifest, "w", false).expect("valid");
        assert_eq!(one.len(), 1);
        assert_eq!((one[0].id, one[0].database.as_str()), (0, "w"));
        assert_eq!(one[0].cells.len(), 4);
        assert_eq!(one[0].spawn_point, Vec3::new(0.0, 0.0, 8.0));
    }

    #[test]
    fn a_corner_makes_a_neighbour_and_a_margin() {
        let cells = [IVec2::new(0, 0), IVec2::new(1, 0)];
        let area = area(&cells);
        assert_eq!(area.len(), 12);
        assert!(area.contains(&(-1, -1)) && area.contains(&(2, 1)));
        assert!(!area.contains(&(3, 0)));
        assert!(touch(&cells, &[IVec2::new(2, 1)]));
        assert!(!touch(&cells, &[IVec2::new(3, 0), IVec2::new(0, 2)]));
    }

    #[test]
    fn mistakes_in_the_manifest() {
        let wrong = |change: fn(&mut WorldManifest), why: &str| {
            let mut manifest = world(three());
            change(&mut manifest);
            let error = zones(&manifest, "w", true).expect_err(why);
            assert!(error.contains(why), "{error}");
        };
        wrong(|m| m.spawn_points.clear(), "no spawn point");
        wrong(|m| m.zones[0].cells = vec![[1, 0]], "is in zone 0 and in 5");
        wrong(|m| m.zones[0].id = 0, "two zones have the number 0");
        wrong(|m| m.zones[2].id = 65535, "too high");
        wrong(|m| m.zones[2].id = 7, "no zone 0");
        wrong(|m| m.zones[0].cells.push([9, 9]), "has no collision");
        wrong(|m| m.cells.push(m.cells[0].clone()), "is there twice");
        wrong(|m| m.cells[0].zone_id = 1, "not in its zone 1");
        wrong(|m| m.zones.clear(), "no zone 0");
        wrong(|m| drop(m.zones.remove(1)), "not in its zone 1");
        wrong(|m| m.spawn_points[0].position = WEST, "is not in zone 0");
        wrong(|m| m.zones[2].spawn_point = WEST, "is not in it");
        wrong(
            |m| m.zones[2].spawn_point = [20.0, 32.0, 2.0],
            "20 m from a border",
        );
    }
}
