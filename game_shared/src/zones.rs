//! The zones of a world: each has a server database of its own (ADR 0006,
//! identity contract § 9). Read from the world manifest by whoever publishes them;
//! a server and its clients get them from the table `zone`.

use std::collections::{BTreeMap, BTreeSet};

use glam::{IVec2, Vec2, Vec3};

use crate::collision::store::ChunkStore;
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

/// How a world is divided: not at all, or into the zones of its manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Division {
    One,
    Many,
}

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
    let (mut ids, mut names) = (BTreeSet::new(), BTreeSet::new());
    let mut owner = BTreeMap::new();
    for zone in zones {
        let Zone { id, cells, .. } = zone;
        // `test_character_id` has room for these.
        if *id >= u16::MAX.into() {
            return Err(format!("{id} is too high for the number of a zone"));
        }
        if !ids.insert(*id) {
            return Err(format!("two zones have the number {id}"));
        }
        if zone.database.is_empty() || !names.insert(&zone.database) {
            let name = &zone.database;
            return Err(format!("zone {id} has no database of its own: '{name}'"));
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
    if !ids.contains(&START_ZONE) {
        return Err(format!(
            "there is no zone {START_ZONE}, where players start"
        ));
    }
    for zone in zones {
        check_spawn_point(zone, zones)?;
    }
    // Clients have it and walk on it, so some server has to have it too.
    let held: BTreeSet<_> = zones.iter().flat_map(|zone| area(&zone.cells)).collect();
    match places.iter().find(|place| !held.contains(place)) {
        Some(place) => Err(format!("the collision of cell {place:?} is near no zone")),
        None => Ok(()),
    }
}

fn check_spawn_point(zone: &Zone, zones: &[Zone]) -> Result<(), String> {
    let (id, at) = (zone.id, zone.spawn_point);
    if !at.is_finite() || !zone.cells.contains(&chunk_coord(at)) {
        return Err(format!("the spawn point of zone {id} is not in it"));
    }
    let others = zones.iter().filter(|other| other.id != id);
    let nearest = others
        .flat_map(|other| &other.cells)
        .map(|cell| straight(*cell, at.truncate()))
        .fold(f32::INFINITY, f32::min);
    match nearest < SPAWN_TO_BORDER_M {
        true => Err(format!(
            "the spawn point of zone {id} is {nearest} m from a border, not {SPAWN_TO_BORDER_M}"
        )),
        false => Ok(()),
    }
}

/// Whether the ground is at the zone's spawn point or a little below. `store` has the
/// collision of its cells.
pub fn check_ground(store: &ChunkStore, zone: &Zone) -> Result<(), String> {
    // From a little above, so that it finds ground at the very height.
    const ABOVE: f32 = 0.1;
    const BELOW: f32 = 1.5;
    let from = zone.spawn_point + Vec3::Z * ABOVE;
    match store.raycast(from, -Vec3::Z, ABOVE + BELOW) {
        Some(_) => Ok(()),
        None => Err(format!(
            "the spawn point of zone {} is not on ground",
            zone.id
        )),
    }
}

/// Whether a world of the zones `was` can go on as `now` (contract § 9.1). It may only
/// grow: whoever stands in a cell stays in the zone's, and a zone's database is its own
/// for good.
pub fn check_change(was: &[Zone], now: &[Zone]) -> Result<(), String> {
    let goes_on = |was: &&Zone| {
        now.iter().any(|now| {
            (now.id, &now.database) == (was.id, &was.database)
                && was.cells.iter().all(|cell| now.cells.contains(cell))
        })
    };
    match was.iter().find(|zone| !goes_on(zone)) {
        Some(Zone { id, .. }) => Err(format!(
            "zone {id} is gone, has another database or lost a cell"
        )),
        None => Ok(()),
    }
}

/// The zones of `world`, by number: those of the manifest, or a single one with
/// all cells.
pub fn from_manifest(
    manifest: &WorldManifest,
    world: &str,
    division: Division,
) -> Result<Vec<Zone>, String> {
    let mut spawns = manifest.spawn_points.iter();
    let spawn = spawns.find(|point| point.name == DEFAULT_SPAWN);
    let spawn = Vec3::from(
        spawn
            .ok_or(format!("no spawn point '{DEFAULT_SPAWN}'"))?
            .position,
    );
    let all: Vec<IVec2> = manifest.cells.iter().map(|c| c.coord.into()).collect();
    if division == Division::One {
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
    Ok(zones)
}

/// From a cell, seen from above.
fn straight(cell: IVec2, to: Vec2) -> f32 {
    let min = chunk_origin(cell);
    to.distance(to.clamp(min, min + CHUNK_SIZE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world_manifest::{
        CellEntry, ControllerRef, SpawnPoint, ZoneEntry, WORLD_MANIFEST_VERSION,
    };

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
            collision_chunk: String::new(),
        };
        WorldManifest {
            version: WORLD_MANIFEST_VERSION,
            scene: String::new(),
            sectors: Vec::new(),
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
            prop_kinds: Vec::new(),
            large_props: None,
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
        let many = from_manifest(&manifest, "w", Division::Many).expect("valid");
        let seen: Vec<_> = many.iter().map(|z| (z.id, z.database.as_str())).collect();
        assert_eq!(seen, [(0, "w"), (1, "w-1"), (5, "w-5")]);
        assert_eq!(many[0].spawn_point, Vec3::from(EAST));

        let one = from_manifest(&manifest, "w", Division::One).expect("valid");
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
            let error = from_manifest(&manifest, "w", Division::Many).expect_err(why);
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
        wrong(|m| m.zones[2].spawn_point[2] = f32::NAN, "is not in it");
        wrong(
            |m| m.zones[2].spawn_point = [20.0, 32.0, 2.0],
            "20 m from a border",
        );
    }
    #[test]
    fn mistakes_that_no_manifest_makes() {
        let good = from_manifest(&world(three()), "w", Division::Many).expect("valid");
        let cells: Vec<IVec2> = good.iter().flat_map(|zone| zone.cells.clone()).collect();
        assert_eq!(check(&good, &cells), Ok(()));
        let mut near = cells.clone();
        near.push(IVec2::new(3, 1));
        assert_eq!(check(&good, &near), Ok(()), "a part of the margin");
        near.push(IVec2::new(4, 1));
        let error = check(&good, &near).expect_err("too far away");
        assert!(error.contains("(4, 1) is near no zone"), "{error}");
        for name in ["", "w"] {
            let mut zones = good.clone();
            zones[1].database = name.into();
            let error = check(&zones, &cells).expect_err(name);
            assert!(error.contains("no database of its own"), "{error}");
        }
    }

    #[test]
    fn a_world_may_only_grow() {
        let was = from_manifest(&world(three()), "w", Division::Many).expect("valid");
        let after = |change: fn(&mut Vec<Zone>)| {
            let mut now = was.clone();
            change(&mut now);
            check_change(&was, &now)
        };
        assert_eq!(after(|_| ()), Ok(()));
        assert_eq!(after(|now| now.reverse()), Ok(()));
        assert_eq!(after(|now| now[0].spawn_point.x += 1.0), Ok(()));
        assert_eq!(after(|now| now[0].cells.push(IVec2::new(0, 1))), Ok(()));
        let fourth = |now: &mut Vec<Zone>| {
            now.push(Zone {
                id: 2,
                database: "w-2".into(),
                cells: vec![IVec2::new(9, 9)],
                spawn_point: Vec3::ZERO,
            });
        };
        assert_eq!(after(fourth), Ok(()));
        assert_eq!(check_change(&[], &was), Ok(()), "the first time");

        for (zone, change) in [
            (5, (|now| drop(now.pop())) as fn(&mut Vec<Zone>)),
            (1, |now| now[1].database = "other".into()),
            (0, |now| now[0].cells.truncate(1)),
            // To a neighbour.
            (0, |now| {
                let cell = now[0].cells.pop().expect("two");
                now[2].cells.push(cell);
            }),
        ] {
            let error = after(change).expect_err("lost something");
            assert!(
                error.starts_with(&format!("zone {zone} is gone")),
                "{error}"
            );
        }
    }
}
