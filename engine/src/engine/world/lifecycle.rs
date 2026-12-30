//! Cell lifecycle execution: worker threads of the streamer (a cell's mesh made from the
//! heights and readied for the GPU, its collision read), generation-token stale-result
//! rejection, budgeted main-thread effects (a place on the GPU, chunk insert, spawn/despawn).
//!
//! Cells and collision chunks stream independently: the desired *chunk* set
//! comes from the cooked collision manifest (picks up border slivers the
//! world manifest doesn't list); the desired *cell* set from the world
//! manifest. Same rings and hysteresis for both.
//!
//! Failure policy mirrors M2: a failed cell/chunk logs a warning and stays
//! non-resident; it retries only after leaving and re-entering the load
//! ring. Never panics, never blocks the frame.

use crate::engine::assets::asset_source;
use crate::engine::collision::world::CollisionWorld;
use crate::engine::ecs::components::{EntityGuid, MeshRenderer, Name, Transform, TransformDirty};
use crate::engine::ecs::hierarchy::NotInScene;
use crate::engine::rendering::rendering_3d::{GeometryStore, MeshManager, StagedGpuMesh};
use game_shared::collision::LoadedChunk;
use game_shared::hash::fnv1a_64;
use game_shared::terrain::{sector_of, Terrain};
use game_shared::world_grid;
use glam::{IVec2, Vec3};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use super::ground::cell_model;
use super::streamer::{
    diff_ops, full_ops, Fault, LoadedWorld, Part, StreamOps, WorldStreamer, ZoneChanged,
};

/// Marker on streamed cell root entities, which are [`NotInScene`], too. Despawned
/// wholesale on cell unload.
pub struct StreamedCell {
    pub coord: IVec2,
}

// ---------------------------------------------------------------- workers

/// What a worker makes of one cell. The main thread is left with giving it its place.
enum Work {
    /// The mesh of the ground.
    CellMesh {
        terrain: Arc<Terrain>,
        geometry: Arc<GeometryStore>,
    },
    /// The cooked collision, with the trees that its queries need.
    Chunk { path: String, hash: Option<u64> },
}

struct Job {
    id: u64,
    coord: IVec2,
    work: Work,
}

enum Made {
    CellMesh(Result<Vec<StagedGpuMesh>, String>),
    Chunk(Result<Box<LoadedChunk>, String>),
}

struct Done {
    id: u64,
    coord: IVec2,
    made: Made,
}

impl Job {
    fn run(self) -> Done {
        let Self { id, coord, work } = self;
        let made = match work {
            Work::CellMesh { terrain, geometry } => Made::CellMesh(guarded(|| {
                let model = cell_model(&terrain, coord).ok_or("no heights")?;
                StagedGpuMesh::of_model(&model, &geometry).map_err(|e| e.to_string())
            })),
            Work::Chunk { path, hash } => {
                Made::Chunk(guarded(|| read_chunk(&path, hash).map(Box::new)))
            }
        };
        Done { id, coord, made }
    }
}

fn read_chunk(path: &str, hash: Option<u64>) -> Result<LoadedChunk, String> {
    let bytes = asset_source::read_bytes(path).map_err(|e| format!("read failed: {e}"))?;
    if hash.is_some_and(|expected| fnv1a_64(&bytes) != expected) {
        return Err("content hash mismatch (stale cook?)".into());
    }
    LoadedChunk::read(&bytes).map_err(|e| e.to_string())
}

/// Whoever waits for a job gets an answer in any case.
fn guarded<T>(make: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(make));
    made.unwrap_or_else(|_| Err("a worker panicked over it".into()))
}

/// Some threads that share one queue. They end once this is dropped and they are done with
/// what they are at.
struct Workers {
    jobs: crossbeam_channel::Sender<Job>,
    done: crossbeam_channel::Receiver<Done>,
    /// How many jobs they have, those too that nobody wants any more.
    under_way: usize,
}

impl Workers {
    fn spawn() -> Self {
        let (jobs, queue) = crossbeam_channel::unbounded::<Job>();
        let (sender, done) = crossbeam_channel::unbounded::<Done>();
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        for i in 0..(cores / 2).clamp(1, 4) {
            let (queue, sender) = (queue.clone(), sender.clone());
            std::thread::Builder::new()
                .name(format!("world-streamer-{i}"))
                .spawn(move || {
                    while let Ok(job) = queue.recv() {
                        if sender.send(job.run()).is_err() {
                            break; // streamer dropped
                        }
                    }
                })
                .expect("spawn world-streamer thread");
        }
        Self {
            jobs,
            done,
            under_way: 0,
        }
    }

    fn start(&mut self, job: Job) {
        self.under_way += 1;
        let _ = self.jobs.send(job);
    }

    /// What is done by now, or everything if `wait`: then in the order of the requests,
    /// whichever thread was first.
    fn finished(&mut self, wait: bool) -> Vec<Done> {
        let mut done: Vec<Done> = if wait {
            self.done.iter().take(self.under_way).collect()
        } else {
            self.done.try_iter().collect()
        };
        self.under_way -= done.len();
        done.sort_by_key(|done| done.id);
        done
    }
}

// ---------------------------------------------------------------- runtime

/// Mutable main-thread resources the streamer applies effects to.
pub struct StreamingCtx<'a> {
    pub world: &'a mut hecs::World,
    pub meshes: &'a mut MeshManager,
    pub geometry: &'a Arc<GeometryStore>,
    pub collision: &'a mut CollisionWorld,
}

/// Per-frame streaming outcome for the caller (zone event to forward,
/// overlay stats read separately).
#[derive(Default)]
pub struct StreamingFrameOutput {
    pub zone_changed: Option<ZoneChanged>,
}

const WARNING_CAP: usize = 50;
const FRAME_HISTORY: usize = 300;

/// Every frame walks the tables of what is there, with all the room that the whole world had
/// in them. This is what one of them is to shrink to then.
fn too_roomy(capacity: usize, len: usize) -> Option<usize> {
    (capacity > 4 * len.max(64)).then_some(2 * len)
}

#[derive(Default)]
pub struct Runtime {
    workers: Option<Workers>,
    next_request_id: u64,

    // Cells
    resident_cells: HashMap<IVec2, hecs::Entity>,
    guid_map: HashMap<uuid::Uuid, hecs::Entity>,
    cells_in_flight: HashMap<IVec2, u64>,
    failed_cells: HashSet<IVec2>,

    // Collision chunks
    resident_chunks: HashSet<IVec2>,
    chunks_in_flight: HashMap<IVec2, u64>,
    failed_chunks: HashSet<IVec2>,

    /// Verified results waiting for budget.
    ready: VecDeque<Done>,
    /// Whether the last update wanted something that was not there.
    loading: bool,

    // Diagnostics (debug overlay)
    warnings: VecDeque<String>,
    frame_ms: VecDeque<f32>,
}

impl Runtime {
    pub(super) fn is_empty(&self) -> bool {
        self.resident_cells.is_empty() && self.resident_chunks.is_empty()
    }

    fn warn(&mut self, msg: String) {
        eprintln!("⚠ streamer: {msg}");
        if self.warnings.len() >= WARNING_CAP {
            self.warnings.pop_front();
        }
        self.warnings.push_back(msg);
    }

    fn record_frame(&mut self, ms: f32) {
        if self.frame_ms.len() >= FRAME_HISTORY {
            self.frame_ms.pop_front();
        }
        self.frame_ms.push_back(ms);
    }

    fn workers(&mut self) -> &mut Workers {
        self.workers.get_or_insert_with(Workers::spawn)
    }

    /// The number that its result comes with.
    fn start(&mut self, coord: IVec2, work: Work) -> u64 {
        let id = self.next_request_id;
        self.next_request_id += 1;
        self.workers().start(Job { id, coord, work });
        id
    }
}

fn is_held_back(fault: &mut Option<Fault>, part: Part, cell: IVec2) -> bool {
    fault
        .as_mut()
        .is_some_and(|fault| fault.holds_back(part, cell))
}

impl WorldStreamer {
    // ------------------------------------------------------------ overlay

    pub fn resident_cells(&self) -> HashSet<IVec2> {
        self.runtime.resident_cells.keys().copied().collect()
    }

    pub fn resident_cell_count(&self) -> usize {
        self.runtime.resident_cells.len()
    }

    pub fn resident_chunk_count(&self) -> usize {
        self.runtime.resident_chunks.len()
    }

    /// What the workers have, also of places that the camera has left.
    pub fn in_flight_count(&self) -> usize {
        let workers = self.runtime.workers.as_ref();
        workers.map_or(0, |workers| workers.under_way)
    }

    pub fn ready_queue_depth(&self) -> usize {
        self.runtime.ready.len()
    }

    /// Whether something near the camera is not in the world yet, asked for or
    /// not. What failed to load does not count.
    pub fn is_loading(&self) -> bool {
        self.runtime.loading
    }

    /// Worst main-thread streaming time over the last 300 frames, in ms.
    pub fn worst_frame_ms(&self) -> f32 {
        self.runtime.frame_ms.iter().copied().fold(0.0, f32::max)
    }

    pub fn recent_warnings(&self) -> impl Iterator<Item = &str> {
        self.runtime.warnings.iter().map(|s| s.as_str())
    }

    /// Streamed-cell entity for a manifest root GUID (M4 scope: streamed
    /// cells only; the engine-wide registry is M5).
    pub fn entity_for_guid(&self, guid: uuid::Uuid) -> Option<hecs::Entity> {
        self.runtime.guid_map.get(&guid).copied()
    }

    // ------------------------------------------------------------ update

    /// Per-frame streaming around a Z-up world-space center. Dispatches IO,
    /// applies budgeted main-thread effects, returns the zone event (if any)
    /// for the caller to forward to the ECS event queue.
    pub fn update_streaming(
        &mut self,
        center: Vec3,
        ctx: &mut StreamingCtx<'_>,
    ) -> StreamingFrameOutput {
        crate::profile_function!();
        if self.world.is_none() {
            return StreamingFrameOutput::default();
        }
        let start = Instant::now();
        let center_cell = world_grid::chunk_coord(center - self.offset.extend(0.0));

        let zone_changed = self.update_zone(center_cell);

        let Some((cell_ops, chunk_ops)) = self.wanted(center_cell) else {
            return StreamingFrameOutput::default();
        };

        self.cancel_undesired(&cell_ops.loads, &chunk_ops.loads);
        self.retry_outside_ring(&cell_ops.loads, &chunk_ops.loads);
        let rt = &mut self.runtime;
        rt.loading = cell_ops.loads.iter().any(|c| !rt.failed_cells.contains(c))
            || chunk_ops
                .loads
                .iter()
                .any(|c| !rt.failed_chunks.contains(c));
        self.dispatch(&cell_ops.loads, &chunk_ops.loads, ctx.geometry);
        self.collect_results();
        self.apply_effects(start, &cell_ops.unloads, &chunk_ops.unloads, ctx);

        self.runtime
            .record_frame(start.elapsed().as_secs_f32() * 1000.0);
        StreamingFrameOutput { zone_changed }
    }

    /// What to load and unload, for the cells and for their collision. Runs in every frame,
    /// so it looks at the places around the camera and at what is resident, however large
    /// the world is. Only `full_world` walks all of it.
    pub(super) fn wanted(&self, center: IVec2) -> Option<(StreamOps, StreamOps)> {
        let world = self.world.as_ref()?;
        let (cells, chunks) = (&self.runtime.resident_cells, &self.runtime.resident_chunks);
        if self.full_world {
            let resident_cells = cells.keys().copied().collect();
            return Some((
                full_ops(center, &resident_cells, &world.cell_coords()),
                full_ops(center, chunks, &world.chunk_coords()),
            ));
        }
        Some((
            diff_ops(
                center,
                cells.keys().copied(),
                |at| cells.contains_key(&at),
                |at| world.has_cell(at),
                &self.config,
            ),
            diff_ops(
                center,
                chunks.iter().copied(),
                |at| chunks.contains(&at),
                |at| world.has_chunk(at),
                &self.config,
            ),
        ))
    }

    /// Drops in-flight requests whose coord is no longer in the wanted load
    /// list (their results get rejected by the token check on arrival).
    fn cancel_undesired(&mut self, cell_loads: &[IVec2], chunk_loads: &[IVec2]) {
        let wanted_cells: HashSet<IVec2> = cell_loads.iter().copied().collect();
        let wanted_chunks: HashSet<IVec2> = chunk_loads.iter().copied().collect();
        let rt = &mut self.runtime;
        rt.cells_in_flight
            .retain(|coord, _| wanted_cells.contains(coord));
        rt.chunks_in_flight
            .retain(|coord, _| wanted_chunks.contains(coord));
        // Those that have come and wait for a frame with time left, too.
        rt.ready.retain(|result| match result.made {
            Made::CellMesh(_) => wanted_cells.contains(&result.coord),
            Made::Chunk(_) => wanted_chunks.contains(&result.coord),
        });
    }

    /// Goes on with `new`, which is the same world cooked again: its cells stay, and only
    /// chunks that are others are read again, or that failed. False if more of it changed;
    /// then it has to be loaded anew.
    pub fn replace_chunks(&mut self, new: LoadedWorld, ctx: &mut StreamingCtx<'_>) -> bool {
        let is_same = |old: &&LoadedWorld| {
            old.name == new.name && old.manifest == new.manifest && old.terrain == new.terrain
        };
        let Some(old) = self.world.as_ref().filter(is_same) else {
            return false;
        };
        let is_other = |at: &IVec2| old.cooked_chunks.get(at) != new.cooked_chunks.get(at);
        let mut others = self.runtime.resident_chunks.clone();
        others.retain(is_other);
        for coord in others {
            self.unload_chunk(coord, ctx);
        }
        self.world = Some(new);
        let rt = &mut self.runtime;
        rt.failed_chunks.clear();
        // What is on its way may be of the files from before.
        rt.chunks_in_flight.clear();
        rt.ready
            .retain(|result| !matches!(result.made, Made::Chunk(_)));
        true
    }

    /// A failed coord retries only after leaving the load ring: clear the
    /// failed mark once the coord is no longer wanted.
    fn retry_outside_ring(&mut self, cell_loads: &[IVec2], chunk_loads: &[IVec2]) {
        let wanted_cells: HashSet<IVec2> = cell_loads.iter().copied().collect();
        let wanted_chunks: HashSet<IVec2> = chunk_loads.iter().copied().collect();
        self.runtime
            .failed_cells
            .retain(|c| wanted_cells.contains(c));
        self.runtime
            .failed_chunks
            .retain(|c| wanted_chunks.contains(c));
    }

    /// Gives the workers up to `max_in_flight` jobs, those that they have included. Nearest
    /// first, and the collision before what is only seen: it is small, and one stands on it.
    fn dispatch(
        &mut self,
        cell_loads: &[IVec2],
        chunk_loads: &[IVec2],
        geometry: &Arc<GeometryStore>,
    ) {
        let world = self.world.as_ref().expect("active");
        let rt = &mut self.runtime;
        let mut room = if self.synchronous {
            usize::MAX
        } else {
            let max = self.config.max_in_flight;
            max.saturating_sub(rt.workers().under_way)
        };
        for &coord in chunk_loads {
            if room == 0 {
                return;
            }
            if rt.chunks_in_flight.contains_key(&coord)
                || rt.failed_chunks.contains(&coord)
                || is_held_back(&mut self.fault, Part::Collision, coord)
            {
                continue;
            }
            let work = Work::Chunk {
                path: world.chunk_path(coord),
                hash: world.cooked_chunks.get(&coord).copied(),
            };
            let id = rt.start(coord, work);
            rt.chunks_in_flight.insert(coord, id);
            room -= 1;
        }
        for &coord in cell_loads {
            if room == 0 {
                return;
            }
            if rt.cells_in_flight.contains_key(&coord)
                || rt.failed_cells.contains(&coord)
                || is_held_back(&mut self.fault, Part::Ground, coord)
            {
                continue;
            }
            let work = Work::CellMesh {
                terrain: world.terrain.clone(),
                geometry: geometry.clone(),
            };
            let id = rt.start(coord, work);
            rt.cells_in_flight.insert(coord, id);
            room -= 1;
        }
    }

    /// Takes what the workers are done with, without what was cancelled meanwhile.
    fn collect_results(&mut self) {
        let synchronous = self.synchronous;
        let rt = &mut self.runtime;
        for done in rt.workers().finished(synchronous) {
            let current = match done.made {
                Made::CellMesh(_) => rt.cells_in_flight.get(&done.coord),
                Made::Chunk(_) => rt.chunks_in_flight.get(&done.coord),
            };
            if current == Some(&done.id) {
                rt.ready.push_back(done);
            }
        }
    }

    /// Budgeted main-thread stage: ready loads first (nearest were dispatched
    /// first, so arrival order approximates priority), then unloads. At least
    /// one op per frame guarantees progress under budget pressure.
    fn apply_effects(
        &mut self,
        start: Instant,
        cell_unloads: &[IVec2],
        chunk_unloads: &[IVec2],
        ctx: &mut StreamingCtx<'_>,
    ) {
        let budget = std::time::Duration::from_secs_f32(self.config.budget_ms / 1000.0);
        let mut unload_queue: VecDeque<(bool, IVec2)> = cell_unloads
            .iter()
            .map(|&c| (true, c))
            .chain(chunk_unloads.iter().map(|&c| (false, c)))
            .collect();

        let mut ops_done = 0usize;
        loop {
            if ops_done > 0 && !self.synchronous && start.elapsed() >= budget {
                break;
            }
            if let Some(result) = self.runtime.ready.pop_front() {
                self.apply_load(result, ctx);
            } else if let Some((is_cell, coord)) = unload_queue.pop_front() {
                if is_cell {
                    self.unload_cell(coord, ctx);
                } else {
                    self.unload_chunk(coord, ctx);
                }
            } else {
                break;
            }
            ops_done += 1;
        }
    }

    fn apply_load(&mut self, done: Done, ctx: &mut StreamingCtx<'_>) {
        let coord = done.coord;
        let rt = &mut self.runtime;
        match done.made {
            Made::CellMesh(mesh) => {
                rt.cells_in_flight.remove(&coord);
                if let Err(e) = mesh.and_then(|mesh| self.spawn_cell(coord, mesh, ctx)) {
                    self.runtime.failed_cells.insert(coord);
                    self.runtime.warn(format!("cell {coord}: {e}"));
                }
            }
            Made::Chunk(chunk) => {
                rt.chunks_in_flight.remove(&coord);
                match chunk {
                    Ok(chunk) => {
                        ctx.collision.insert_chunk(*chunk);
                        rt.resident_chunks.insert(coord);
                    }
                    Err(e) => {
                        rt.failed_chunks.insert(coord);
                        rt.warn(format!("chunk {coord}: {e}"));
                    }
                }
            }
        }
    }

    fn spawn_cell(
        &mut self,
        coord: IVec2,
        mesh: Vec<StagedGpuMesh>,
        ctx: &mut StreamingCtx<'_>,
    ) -> Result<(), String> {
        let world = self.world.as_ref().expect("active");
        let cell = world.cell(coord).ok_or("the world has none")?;
        let mesh_path = world.ground_path(coord);
        let sector = world.terrain.sector(sector_of(coord));
        let material_paths = sector.map(|it| it.material().to_string()).into_iter();
        let place = self.offset + world_grid::chunk_origin(coord);
        // `WorldManifest::check` has seen that it is one.
        let guid = EntityGuid::from_string(&cell.root_entity_guid).unwrap_or_default();

        ctx.meshes
            .acquire_streamed(&mesh_path, mesh, ctx.geometry)
            .map_err(|e| format!("GPU upload failed: {e}"))?;

        let guid_uuid = guid.0;
        let entity = ctx.world.spawn((
            Name::new(format!("cell_{}_{}", coord.x, coord.y)),
            guid,
            Transform::new(place.extend(0.0)),
            MeshRenderer {
                mesh_path,
                material_paths: material_paths.collect(),
                ..Default::default()
            },
            StreamedCell { coord },
            NotInScene,
            // As many can leave in the same frame, and then nothing else tells the
            // transform cache of it.
            TransformDirty,
        ));

        self.runtime.resident_cells.insert(coord, entity);
        self.runtime.guid_map.insert(guid_uuid, entity);
        Ok(())
    }

    fn unload_cell(&mut self, coord: IVec2, ctx: &mut StreamingCtx<'_>) {
        let cells = &mut self.runtime.resident_cells;
        let Some(entity) = cells.remove(&coord) else {
            return;
        };
        if let Some(room) = too_roomy(cells.capacity(), cells.len()) {
            cells.shrink_to(room);
        }
        if let Ok(guid) = ctx.world.get::<&EntityGuid>(entity).map(|g| g.0) {
            self.runtime.guid_map.remove(&guid);
        }
        let mesh_path = ctx
            .world
            .get::<&MeshRenderer>(entity)
            .map(|mr| mr.mesh_path.clone())
            .ok();
        let _ = ctx.world.despawn(entity);
        if let Some(path) = mesh_path {
            // GPU safety: frames in flight hold their own Arc<Subbuffer>
            // clones inside FramePacket; vulkano frees after the last user.
            ctx.meshes.release_streamed(&path);
        }
    }

    fn unload_chunk(&mut self, coord: IVec2, ctx: &mut StreamingCtx<'_>) {
        let chunks = &mut self.runtime.resident_chunks;
        if chunks.remove(&coord) {
            ctx.collision.remove_chunk(coord);
            if let Some(room) = too_roomy(chunks.capacity(), chunks.len()) {
                chunks.shrink_to(room);
            }
        }
    }

    // ------------------------------------------------------------ flush

    /// Synchronously tears down all streamed content: despawns cells,
    /// releases meshes, removes chunks, cancels in-flight IO. Must run
    /// before scene swaps, tab parking, and asset hot-reload rebuilds.
    pub fn flush(&mut self, ctx: &mut StreamingCtx<'_>) {
        // Sorted: hash order would vary entity and mesh-slot reuse per run.
        let mut cells: Vec<IVec2> = self.runtime.resident_cells.keys().copied().collect();
        cells.sort_by_key(|c| (c.y, c.x));
        for coord in cells {
            self.unload_cell(coord, ctx);
        }
        let mut chunks: Vec<IVec2> = self.runtime.resident_chunks.iter().copied().collect();
        chunks.sort_by_key(|c| (c.y, c.x));
        for coord in chunks {
            self.unload_chunk(coord, ctx);
        }
        // Cancel pending IO: tokens won't match on arrival.
        self.runtime.cells_in_flight.clear();
        self.runtime.chunks_in_flight.clear();
        self.runtime.ready.clear();
        self.runtime.loading = false;
        self.runtime.failed_cells.clear();
        self.runtime.failed_chunks.clear();
    }
}
