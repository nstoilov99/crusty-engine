//! WorldStreamer core: manifest loading/validation, and which collision is to be there
//! (Chebyshev rings with hysteresis, ordered load/unload ops). What ground is drawn is
//! decided in `sectors.rs`.
//!
//! Scenes without a world manifest (`world/<scene name>.world.ron`) keep the
//! monolithic load path — the streamer stays inert. Failure policy mirrors
//! M2 collision loading: warn + degrade, never crash.

use super::ground::{Ground, Piece};
use super::paint::{read_list, GroundPaint};
use super::props;
use crate::engine::assets::asset_source;
use crate::engine::assets::Model;
use crate::engine::collision::{collision_dir_rel, paint_list_rel, scene_name, world_manifest_rel};
use crate::engine::ecs::events::Event;
use game_shared::collision::format::CollisionManifest;
use game_shared::props::Prop;
use game_shared::terrain::{sector_of, Terrain};
use game_shared::world_manifest::{CellEntry, WorldManifest};
use glam::{IVec2, Vec2};
use std::collections::HashMap;
use std::sync::Arc;

/// How the mesh names of all streamed ground begin.
const GROUND: &str = "__terrain__/";

/// Emitted when the streaming center crosses into a different zone.
/// `None` = outside all manifest cells. M4 only logs it; M5 subscription
/// scoping consumes it.
pub struct ZoneChanged {
    pub previous: Option<u32>,
    pub current: Option<u32>,
}

impl Event for ZoneChanged {}

/// Radii of the collision, and budgets. `r_load < r_unload` gives hysteresis:
/// it loads at Chebyshev distance ≤ `r_load` and unload only beyond
/// `r_unload`, so a center oscillating on a boundary never thrashes.
#[derive(Debug, Clone, Copy)]
pub struct StreamingConfig {
    pub r_load: i32,
    pub r_unload: i32,
    /// Main-thread streaming budget per frame, in milliseconds.
    pub budget_ms: f32,
    /// How many jobs the streamer's workers have at most.
    pub max_in_flight: usize,
}

impl Default for StreamingConfig {
    fn default() -> Self {
        Self {
            r_load: 2,
            r_unload: 3,
            budget_ms: 1.0,
            max_in_flight: 32,
        }
    }
}

/// Validated world manifest plus derived lookup maps.
pub struct LoadedWorld {
    /// `"greybox"` for `scenes/greybox.scene`.
    pub name: String,
    /// Where its cooked chunks are, below the content folder.
    collision_dir: String,
    pub manifest: WorldManifest,
    /// coord → index into `manifest.cells`
    pub cell_by_coord: HashMap<IVec2, usize>,
    /// coord → `.ccol` content hash for all cooked collision chunks
    /// (superset of cell coords — includes border slivers not listed in
    /// the world manifest).
    pub cooked_chunks: HashMap<IVec2, u64>,
    /// The ground of the whole world, which its cells are made of when they load.
    pub ground: Arc<Ground>,
    /// Those that are drawn wherever the camera is. `None` if there are none, or no file.
    pub large_props: Option<Vec<Prop>>,
    /// `None` if nobody has painted on it: each sector has the material of its heights.
    pub paint: Option<GroundPaint>,
}

impl LoadedWorld {
    pub fn zone_of_cell(&self, coord: IVec2) -> Option<u32> {
        self.cell_by_coord
            .get(&coord)
            .map(|&i| self.manifest.cells[i].zone_id)
    }

    pub fn cell(&self, coord: IVec2) -> Option<&CellEntry> {
        self.cell_by_coord
            .get(&coord)
            .map(|&i| &self.manifest.cells[i])
    }

    /// The name of the mesh of a piece of the ground. There is no file of it.
    pub fn ground_path(&self, piece: Piece) -> String {
        format!("{GROUND}{}/{piece}", self.name)
    }

    /// Makes the mesh again that has this name. `None` for any other mesh.
    pub fn ground_model(&self, path: &str) -> Option<Model> {
        let piece = path.strip_prefix(GROUND)?.strip_prefix(&self.name)?;
        self.ground.model(piece.strip_prefix('/')?.parse().ok()?)
    }

    /// Whether there is cooked collision for a cell.
    pub fn has_chunk(&self, coord: IVec2) -> bool {
        #[cfg(test)]
        tests::VISITED.set(tests::VISITED.get() + 1);
        self.cooked_chunks.contains_key(&coord)
    }

    /// Cooked chunk path for a coord (`collision/<scene name>/<x>_<y>.ccol`).
    pub fn chunk_path(&self, coord: IVec2) -> String {
        format!("{}/{}_{}.ccol", self.collision_dir, coord.x, coord.y)
    }
}

pub struct WorldLoadReport {
    pub warnings: Vec<String>,
    /// Present when the manifest was missing or invalid (streamer inert).
    pub disabled: Option<String>,
}

/// Whether a scene has a world to stream, also if that cannot be loaded.
pub fn has_world(scene_relative: &str) -> bool {
    world_manifest_rel(scene_relative).is_some_and(|it| asset_source::exists(&it))
}

/// What the world of a scene is made of.
pub fn read_manifest(scene_relative: &str) -> Result<WorldManifest, String> {
    let path = world_manifest_rel(scene_relative)
        .ok_or_else(|| format!("'{scene_relative}' is not in `scenes`"))?;
    let manifest: WorldManifest =
        asset_source::read_content(&path).map_err(|e| format!("unreadable {path}: {e}"))?;
    // Callers may pass OS-native separators; the manifest is authored with
    // forward slashes.
    let checked = manifest.check(&scene_relative.replace('\\', "/"));
    checked.map_err(|e| format!("{path}: {e}"))?;
    Ok(manifest)
}

/// Loads and validates the world manifest for a scene. Returns `None` in the
/// report-disabled case; the caller logs and keeps the monolithic path.
pub fn load_world(scene_relative: &str) -> (Option<LoadedWorld>, WorldLoadReport) {
    let disabled = |reason: String| {
        (
            None,
            WorldLoadReport {
                warnings: Vec::new(),
                disabled: Some(reason),
            },
        )
    };

    let (Some(name), Some(manifest_rel), Some(collision_dir)) = (
        scene_name(scene_relative),
        world_manifest_rel(scene_relative),
        collision_dir_rel(scene_relative),
    ) else {
        return disabled(format!("'{scene_relative}' is not in `scenes`"));
    };
    // Until all is read, or some heights would be of before a save and others of after it.
    let saves = match asset_source::finish_saves() {
        Ok(saves) => saves,
        Err(e) => return disabled(e.to_string()),
    };
    if !asset_source::exists(&manifest_rel) {
        return disabled(format!("no world manifest ({manifest_rel})"));
    }

    let manifest = match read_manifest(scene_relative) {
        Ok(manifest) => manifest,
        Err(e) => return disabled(e),
    };

    let mut warnings = Vec::new();

    // Cooked collision manifest: source of the streamable chunk set
    // (includes border slivers the world manifest doesn't list).
    let collision_rel = format!("{collision_dir}/manifest.ron");
    let mut has_collision = true;
    let cooked_chunks: HashMap<IVec2, u64> =
        match asset_source::read_content::<CollisionManifest>(&collision_rel) {
            Ok(m) => m
                .chunks
                .iter()
                .map(|c| (IVec2::new(c.coord[0], c.coord[1]), c.content_hash))
                .collect(),
            Err(e) => {
                warnings.push(format!(
                    "{collision_rel}: {e} — streaming without collision chunks"
                ));
                has_collision = false;
                HashMap::new()
            }
        };

    let mut cell_by_coord = HashMap::new();
    let mut without_collision = Vec::new();
    for (i, cell) in manifest.cells.iter().enumerate() {
        let coord = IVec2::new(cell.coord[0], cell.coord[1]);
        if cell_by_coord.insert(coord, i).is_some() {
            warnings.push(format!("duplicate cell {coord} in {manifest_rel}"));
        }
        if has_collision && !cooked_chunks.contains_key(&coord) {
            without_collision.push(coord);
        }
    }
    if let Some(first) = without_collision.first() {
        let count = without_collision.len();
        warnings.push(format!(
            "{count} cells are not in {collision_rel} and have no collision; the first is {first}"
        ));
    }

    let (terrain, missing) = Terrain::read(&manifest.sectors, |path| {
        asset_source::read_bytes(path).map_err(|e| e.to_string())
    });
    let list = paint_list_rel(scene_relative).filter(|path| asset_source::exists(path));
    let paint = list.and_then(|path| {
        let paint = read_list(&path, &name, &manifest);
        let paint = paint.map_err(|e| warnings.push(format!("{path}: {e} — no paint")));
        paint.ok()
    });
    drop(saves);
    warnings.extend(missing.iter().map(|e| format!("{e} — no ground there")));

    let large_props = manifest.large_props.as_ref().map(props::read).transpose();
    let large_props = large_props.unwrap_or_else(|e| {
        warnings.push(format!("{e} — none of its props there"));
        None
    });

    (
        Some(LoadedWorld {
            name,
            collision_dir,
            manifest,
            cell_by_coord,
            cooked_chunks,
            ground: Arc::new(Ground::new(terrain)),
            large_props,
            paint,
        }),
        WorldLoadReport {
            warnings,
            disabled: None,
        },
    )
}

/// Ordered streaming operations for one update: loads nearest-first,
/// unloads farthest-first.
#[derive(Debug, Default, PartialEq)]
pub struct StreamOps {
    pub loads: Vec<IVec2>,
    pub unloads: Vec<IVec2>,
}

fn chebyshev(a: IVec2, b: IVec2) -> i32 {
    (a.x - b.x).abs().max((a.y - b.y).abs())
}

/// Pure desired-set diff with hysteresis. `resident` is what is there now, `is_resident` says
/// so of a place, and `exists` whether the world has something for it. Asks for the places
/// around `center` alone, however large the world is.
pub fn diff_ops(
    center: IVec2,
    resident: impl Iterator<Item = IVec2>,
    is_resident: impl Fn(IVec2) -> bool,
    exists: impl Fn(IVec2) -> bool,
    config: &StreamingConfig,
) -> StreamOps {
    let mut loads: Vec<IVec2> = Vec::new();
    for dy in -config.r_load..=config.r_load {
        for dx in -config.r_load..=config.r_load {
            let coord = center + IVec2::new(dx, dy);
            if !is_resident(coord) && exists(coord) {
                loads.push(coord);
            }
        }
    }
    // Deterministic: nearest-first, then row-major
    loads.sort_by_key(|c| (chebyshev(*c, center), c.y, c.x));

    let mut unloads: Vec<IVec2> = resident
        .filter(|c| chebyshev(*c, center) > config.r_unload)
        .collect();
    unloads.sort_by_key(|c| (-chebyshev(*c, center), c.y, c.x));

    StreamOps { loads, unloads }
}

/// What a cell is made of, of which a [`Fault`] holds back one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Ground,
    Textures,
    Collision,
    /// The small ones of the sector that the cell is in.
    Props,
}

/// Makes a part of a cell late, to see that a flight over the world tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    pub part: Part,
    pub cell: IVec2,
    /// For how many frames, from the first that asks for it. `None` if it never comes.
    pub frames: Option<u32>,
}

impl Fault {
    /// Whether this part cannot be had yet, of a cell, or of a sector if it is the props. To be
    /// asked once in each frame that wants it.
    pub fn holds_back(&mut self, part: Part, at: IVec2) -> bool {
        let place = match self.part {
            Part::Props => sector_of(self.cell),
            _ => self.cell,
        };
        if (self.part, place) != (part, at) {
            return false;
        }
        match &mut self.frames {
            None => true,
            Some(0) => false,
            Some(frames) => {
                *frames -= 1;
                true
            }
        }
    }
}

/// World streamer resource. This package carries the manifest + zone
/// tracking + pure desired-set core; lifecycle execution (IO worker, budget,
/// spawn/despawn) lands in package 3.
#[derive(Default)]
pub struct WorldStreamer {
    pub config: StreamingConfig,
    /// Headless: every load the frame asks for finishes inside that frame,
    /// with no time budget, so two runs stream identically.
    pub synchronous: bool,
    /// Headless, `--offset`: how far the cells stand from where they were baked. The
    /// cooked collision stays there. Not to be changed while a world is streamed.
    pub offset: Vec2,
    /// Headless, `--late`: keeps a part of one cell from being there in time.
    pub fault: Option<Fault>,
    /// Headless, `--whole-ground`: every cell shows all of its heights, however far away. That
    /// is what the picture is held to.
    pub whole_ground: bool,
    /// Headless, `--no-props`: the ground alone, so that a picture tells of nothing else.
    pub no_props: bool,
    /// Headless, `--slow`: holds back whatever has been loaded for this many frames.
    pub slow: u32,
    pub(super) world: Option<LoadedWorld>,
    current_zone: Option<u32>,
    /// Lifecycle execution state (workers, residency, in-flight tokens).
    pub(super) runtime: super::lifecycle::Runtime,
}

impl WorldStreamer {
    /// Loads the world manifest for a scene, replacing any previous world.
    /// Caller must `flush` first if a previous world was streaming.
    /// Returns the report for the caller to log.
    pub fn load_for_scene(&mut self, scene_relative: &str) -> WorldLoadReport {
        debug_assert!(
            self.runtime.is_empty(),
            "load_for_scene without flush: streamed content leaks"
        );
        let (world, report) = load_world(scene_relative);
        self.world = world;
        self.runtime.change = Default::default();
        self.current_zone = None;
        report
    }

    /// Drops manifest and zone state (scene unload / tab park).
    /// Caller must `flush` first if streaming was active.
    pub fn clear(&mut self) {
        debug_assert!(
            self.runtime.is_empty(),
            "clear without flush: streamed content leaks"
        );
        self.world = None;
        self.current_zone = None;
    }

    pub fn world(&self) -> Option<&LoadedWorld> {
        self.world.as_ref()
    }

    /// True when a valid world manifest is loaded (streaming possible).
    pub fn is_active(&self) -> bool {
        self.world.is_some()
    }

    pub fn current_zone(&self) -> Option<u32> {
        self.current_zone
    }

    /// Updates zone tracking for the center cell; returns an event on
    /// transition (caller sends it to the ECS event queue).
    pub fn update_zone(&mut self, center_cell: IVec2) -> Option<ZoneChanged> {
        let world = self.world.as_ref()?;
        let zone = world.zone_of_cell(center_cell);
        if zone != self.current_zone {
            let event = ZoneChanged {
                previous: self.current_zone,
                current: zone,
            };
            self.current_zone = zone;
            Some(event)
        } else {
            None
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use game_shared::terrain::{sector_of, Sector};
    use game_shared::world_manifest::{ControllerRef, SectorEntry, WORLD_MANIFEST_VERSION};
    use std::collections::HashSet;

    fn grid(min: i32, max: i32) -> HashSet<IVec2> {
        let mut s = HashSet::new();
        for y in min..=max {
            for x in min..=max {
                s.insert(IVec2::new(x, y));
            }
        }
        s
    }

    fn config() -> StreamingConfig {
        StreamingConfig::default() // r_load = 2, r_unload = 3
    }

    fn ops(
        center: IVec2,
        resident: &HashSet<IVec2>,
        available: &HashSet<IVec2>,
        config: &StreamingConfig,
    ) -> StreamOps {
        let is_resident = |at: IVec2| resident.contains(&at);
        let exists = |at: IVec2| available.contains(&at);
        diff_ops(
            center,
            resident.iter().copied(),
            is_resident,
            exists,
            config,
        )
    }

    #[test]
    fn loads_ring_nearest_first_clamped_to_available() {
        let available = grid(-4, 3);
        let ops = ops(IVec2::new(-4, -4), &HashSet::new(), &available, &config());

        // Corner center: only the in-world quadrant of the 5×5 ring exists
        assert_eq!(ops.loads.len(), 9);
        assert_eq!(ops.loads[0], IVec2::new(-4, -4)); // center first
        assert!(ops.unloads.is_empty());

        // Nearest-first ordering
        let dists: Vec<i32> = ops
            .loads
            .iter()
            .map(|c| (c.x + 4).abs().max((c.y + 4).abs()))
            .collect();
        let mut sorted = dists.clone();
        sorted.sort();
        assert_eq!(dists, sorted);
    }

    #[test]
    fn hysteresis_keeps_lingering_ring_resident() {
        let available = grid(-4, 3);
        let center = IVec2::new(0, 0);
        let resident: HashSet<IVec2> = ops(center, &HashSet::new(), &available, &config())
            .loads
            .into_iter()
            .collect();

        // Step one cell right: old -2 column is now at distance 3 = r_unload
        // → must NOT unload (hysteresis), but new +3 column loads.
        let ops = ops(IVec2::new(1, 0), &resident, &available, &config());
        assert!(ops.unloads.is_empty());
        assert!(ops.loads.iter().all(|c| c.x == 3));
    }

    #[test]
    fn oscillation_on_boundary_never_thrashes() {
        let available = grid(-4, 3);
        let cfg = config();
        let mut resident: HashSet<IVec2> = HashSet::new();

        for i in 0..10 {
            let center = IVec2::new(i % 2, 0); // hop between two cells
            let ops = ops(center, &resident, &available, &cfg);
            assert!(ops.unloads.is_empty(), "oscillation caused unloads");
            resident.extend(ops.loads);
        }
    }

    #[test]
    fn far_jump_unloads_farthest_first() {
        let available = grid(-4, 3);
        let cfg = config();
        let resident: HashSet<IVec2> = ops(IVec2::new(-4, -4), &HashSet::new(), &available, &cfg)
            .loads
            .into_iter()
            .collect();

        let center = IVec2::new(3, 3);
        let ops = ops(center, &resident, &available, &cfg);
        // Whole old corner is beyond r_unload from (3,3)
        assert_eq!(ops.unloads.len(), resident.len());

        let dists: Vec<i32> = ops
            .unloads
            .iter()
            .map(|c| (c.x - 3).abs().max((c.y - 3).abs()))
            .collect();
        let mut sorted = dists.clone();
        sorted.sort_by(|a, b| b.cmp(a));
        assert_eq!(dists, sorted, "unloads must be farthest-first");
    }

    #[test]
    fn resident_cells_outside_available_still_unload() {
        // Cells can leave `available` (e.g. hot reload shrank the manifest)
        let mut resident = HashSet::new();
        resident.insert(IVec2::new(9, 9));
        let ops = ops(IVec2::new(0, 0), &resident, &grid(-4, 3), &config());
        assert_eq!(ops.unloads, vec![IVec2::new(9, 9)]);
    }

    thread_local! {
        /// The places of a world that were looked at.
        pub(super) static VISITED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// With flat ground and collision, `size` cells each way. Those east of the origin are in
    /// zone 1.
    pub(in super::super) fn world(size: i32) -> LoadedWorld {
        let places = -size / 2..size / 2;
        let cells = places
            .clone()
            .flat_map(|y| places.clone().map(move |x| [x, y]));
        let cells: Vec<CellEntry> = cells
            .map(|coord| CellEntry {
                coord,
                zone_id: u32::from(coord[0] > 0),
                root_entity_guid: String::new(),
                collision_chunk: String::new(),
            })
            .collect();
        let coords = cells.iter().map(|cell| IVec2::from(cell.coord));
        let mut terrain = Terrain::default();
        let mut sectors = Vec::new();
        for sector in coords.clone().map(sector_of).collect::<HashSet<_>>() {
            terrain.insert(sector, Sector::new("", |_, _| 0.0));
            sectors.push(SectorEntry {
                coord: sector.into(),
                heights: String::new(),
                props: None,
            });
        }
        LoadedWorld {
            name: "test".into(),
            collision_dir: "collision/test".into(),
            cell_by_coord: coords.clone().zip(0..).collect(),
            cooked_chunks: coords.map(|at| (at, 0)).collect(),
            ground: Arc::new(Ground::new(terrain)),
            large_props: None,
            paint: None,
            manifest: WorldManifest {
                version: WORLD_MANIFEST_VERSION,
                scene: "scenes/test.scene".into(),
                cell_size: 64.0,
                controller_ref: ControllerRef {
                    slope_limit_deg: 45.0,
                    step_height: 0.4,
                    jump_gap: 3.0,
                },
                sectors,
                cells,
                zones: Vec::new(),
                spawn_points: Vec::new(),
                prop_kinds: Vec::new(),
                large_props: None,
            },
        }
    }

    #[test]
    fn the_ground_is_found_again_by_the_name_of_its_mesh() {
        let world = world(8);
        let names = [
            (Piece::Cell(IVec2::new(-4, 3)), "cell_-4_3"),
            (Piece::Sector(IVec2::new(-1, 0)), "sector_-1_0"),
        ];
        for (piece, name) in names {
            let model = world.ground_model(&world.ground_path(piece));
            assert_eq!(model.expect("ground").name, name);
        }
        let beyond = world.ground_path(Piece::Cell(IVec2::splat(4)));
        assert!(world.ground_model(&beyond).is_none());
        for other in [
            "models/cube.mesh",
            "__terrain__/other/cell_0_0",
            "__terrain__/test",
        ] {
            assert!(world.ground_model(other).is_none(), "{other}");
        }
    }

    #[test]
    fn a_fault_holds_back_its_own_part_of_its_own_cell() {
        let cell = IVec2::new(3, -4);
        let fault = |frames| Fault {
            part: Part::Ground,
            cell,
            frames,
        };
        let mut late = fault(Some(2));
        assert!(!late.holds_back(Part::Collision, cell));
        assert!(!late.holds_back(Part::Ground, cell + 1));
        let frames = [(); 4].map(|()| late.holds_back(Part::Ground, cell));
        assert_eq!(frames, [true, true, false, false]);
        let mut never = fault(None);
        assert!((0..100).all(|_| never.holds_back(Part::Ground, cell)));
    }

    #[test]
    fn a_frame_looks_at_as_many_chunks_in_a_large_world_as_in_a_small_one() {
        let visited = |size: i32| {
            let mut streamer = WorldStreamer {
                world: Some(world(size)),
                ..Default::default()
            };
            VISITED.set(0);
            streamer.update_zone(IVec2::ZERO);
            let chunks = streamer.wanted_chunks(IVec2::ZERO).expect("a world");
            assert_eq!(chunks.loads.len(), 25);
            VISITED.get()
        };
        assert_eq!(visited(32), 25);
        assert_eq!(visited(128), 25);
    }

    #[test]
    fn zone_transition_emits_event_once() {
        let mut streamer = WorldStreamer {
            world: Some(world(4)),
            ..Default::default()
        };

        // Entering zone 0 from nowhere
        let e = streamer.update_zone(IVec2::new(0, 0)).unwrap();
        assert_eq!((e.previous, e.current), (None, Some(0)));
        // Same zone: no event
        assert!(streamer.update_zone(IVec2::new(0, 0)).is_none());
        // Crossing into zone 1
        let e = streamer.update_zone(IVec2::new(1, 0)).unwrap();
        assert_eq!((e.previous, e.current), (Some(0), Some(1)));
        // Leaving the world
        let e = streamer.update_zone(IVec2::new(9, 9)).unwrap();
        assert_eq!((e.previous, e.current), (Some(1), None));
    }
}
