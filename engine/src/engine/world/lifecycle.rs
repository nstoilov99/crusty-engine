//! Streaming of a world: worker threads (a cell's mesh made from the heights and readied for the
//! GPU, its collision read), stale-result rejection by the number of a job, budgeted main-thread
//! effects (a place on the GPU, chunk insert, what shows).
//!
//! Collision comes in rings around the player, from the cooked collision manifest. The ground
//! is always there, and near the camera with all its detail: `sectors.rs`.
//!
//! Failure policy mirrors M2: a failed cell/chunk logs a warning and stays
//! non-resident; it retries only after the camera was away. Never panics, never blocks the
//! frame.

use crate::engine::assets::asset_source;
use crate::engine::collision::world::CollisionWorld;
use crate::engine::rendering::rendering_3d::gpu_cull::CullView;
use crate::engine::rendering::rendering_3d::{
    GeometryStore, MeshManager, StagedGpuMesh, StagedProps,
};
use game_shared::collision::LoadedChunk;
use game_shared::hash::fnv1a_64;
use game_shared::terrain::{sector_of, Terrain};
use game_shared::world_grid;
use glam::{IVec2, Vec3};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use super::changes::{Change, Changed, StagedPiece};
use super::ground::{Ground, Piece};
use super::paint::{repaint, PaintJob, PaintPages, Painted, Repaint, StagedSector};
use super::props::{PropJob, Props};
use super::sectors::{Sectors, Wanted};
use super::streamer::{diff_ops, Fault, LoadedWorld, Part, StreamOps, WorldStreamer, ZoneChanged};

// ---------------------------------------------------------------- workers

/// What a worker makes, of one cell, or of one sector if it is the props. The main thread is
/// left with giving it its place.
pub(super) enum Work {
    /// The mesh of the ground.
    CellMesh {
        ground: Arc<Ground>,
        /// Without coarse levels.
        whole: bool,
        geometry: Arc<GeometryStore>,
    },
    /// The cooked collision, with the trees that its queries need.
    Chunk { path: String, hash: Option<u64> },
    /// The small ones of a sector.
    Props(PropJob),
    /// What a sector is painted with.
    Paint(PaintJob),
    /// Sectors that somebody painted on.
    Repaint(Repaint),
    /// The ground with other heights.
    Change {
        ground: Arc<Ground>,
        heights: Terrain,
        pieces: Vec<Piece>,
        whole: bool,
        geometry: Arc<GeometryStore>,
    },
}

struct Job {
    id: u64,
    /// The cell, if it is for one.
    coord: IVec2,
    work: Work,
}

pub(super) enum Made {
    CellMesh(Result<StagedGpuMesh, String>),
    Chunk(Result<Box<LoadedChunk>, String>),
    Props(Result<StagedProps, String>),
    Paint(Result<StagedSector, String>),
    Repaint(Result<Painted, String>),
    Change(Result<Changed, String>),
}

pub(super) struct Done {
    pub(super) id: u64,
    /// The first update that may use it.
    pub(super) due: u64,
    pub(super) coord: IVec2,
    pub(super) made: Made,
}

impl Job {
    fn run(self) -> Done {
        let Self { id, coord, work } = self;
        let made = match work {
            Work::CellMesh {
                ground,
                whole,
                geometry,
            } => Made::CellMesh(guarded(|| {
                let staged = StagedPiece::new(&ground, Piece::Cell(coord), whole, &geometry);
                staged.map(|staged| staged.mesh)
            })),
            Work::Change {
                ground,
                heights,
                pieces,
                whole,
                geometry,
            } => Made::Change(guarded(|| {
                Changed::new(&ground, heights, pieces, whole, &geometry)
            })),
            Work::Chunk { path, hash } => {
                Made::Chunk(guarded(|| read_chunk(&path, hash).map(Box::new)))
            }
            Work::Props(job) => Made::Props(guarded(|| job.run())),
            Work::Paint(job) => Made::Paint(guarded(|| job.run())),
            Work::Repaint(sectors) => Made::Repaint(guarded(|| Ok(repaint(sectors)))),
        };
        Done {
            id,
            due: 0,
            coord,
            made,
        }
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
    /// Of the jobs that no thread took, for the system gave none.
    made_here: Vec<Done>,
}

impl Workers {
    fn spawn() -> Self {
        let (jobs, queue) = crossbeam_channel::unbounded::<Job>();
        let (sender, done) = crossbeam_channel::unbounded::<Done>();
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        for i in 0..(cores / 2).clamp(1, 4) {
            let (queue, sender) = (queue.clone(), sender.clone());
            let started = std::thread::Builder::new()
                .name(format!("world-streamer-{i}"))
                .spawn(move || {
                    while let Ok(job) = queue.recv() {
                        if sender.send(job.run()).is_err() {
                            break; // streamer dropped
                        }
                    }
                });
            if let Err(e) = started {
                eprintln!("⚠ streamer: {i} worker threads, and no more: {e}");
                break;
            }
        }
        Self {
            jobs,
            done,
            under_way: 0,
            made_here: Vec::new(),
        }
    }

    fn start(&mut self, job: Job) {
        match self.jobs.send(job) {
            Ok(()) => self.under_way += 1,
            Err(job) => self.made_here.push(job.into_inner().run()),
        }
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
        done.append(&mut self.made_here);
        done.sort_by_key(|done| done.id);
        done
    }
}

/// Of what may be used by this frame, the collision before what is only seen, however long that
/// has waited.
fn in_order(ready: &mut VecDeque<Done>, frame: u64) {
    let is_seen = |done: &Done| !matches!(done.made, Made::Chunk(_));
    ready
        .make_contiguous()
        .sort_by_key(|done| (done.due > frame, is_seen(done), done.due));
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

#[derive(Default)]
pub struct Runtime {
    workers: Option<Workers>,
    next_request_id: u64,

    /// Whether what stays as long as the world was loaded, even if none of it could be.
    has_begun: bool,
    pub(super) sectors: Sectors,
    /// If the world has some, and they could be loaded.
    pub(super) props: Option<Props>,
    /// If the world has some.
    pub(super) paint: Option<PaintPages>,
    /// It has a list since the last frame, and no pages yet.
    pub(super) has_new_paint: bool,
    pub(super) change: Change,

    // Collision chunks
    resident_chunks: HashSet<IVec2>,
    chunks_in_flight: HashMap<IVec2, u64>,
    failed_chunks: HashSet<IVec2>,

    /// Verified results waiting for budget.
    ready: VecDeque<Done>,
    /// How many updates there were.
    pub(super) frame: u64,
    /// Whether the last update wanted something that was not there.
    loading: bool,

    // Diagnostics (debug overlay)
    warnings: VecDeque<String>,
    frame_ms: VecDeque<f32>,
}

impl Runtime {
    pub(super) fn is_empty(&self) -> bool {
        !self.has_begun && self.resident_chunks.is_empty()
    }

    pub(super) fn warn(&mut self, msg: String) {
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

    /// Whether nobody has cancelled it, or asked for it anew.
    fn is_wanted(&self, done: &Done) -> bool {
        match done.made {
            Made::CellMesh(_) => self.sectors.is_asked(done.coord, done.id),
            Made::Chunk(_) => self.chunks_in_flight.get(&done.coord) == Some(&done.id),
            Made::Props(_) => {
                let props = self.props.as_ref();
                props.is_some_and(|it| it.is_asked(done.coord, done.id))
            }
            Made::Paint(_) => {
                let paint = self.paint.as_ref();
                paint.is_some_and(|it| it.is_asked(done.coord, done.id))
            }
            Made::Change(_) => self.change.is_job(done.id),
            Made::Repaint(_) => self.paint.as_ref().is_some_and(|it| it.is_job(done.id)),
        }
    }

    fn wanted(&self, camera: Vec3) -> Vec<Wanted> {
        let lacks_props = |at| self.props.as_ref().is_some_and(|it| it.is_absent(at));
        let lacks_paint = |at| self.paint.as_ref().is_some_and(|it| it.is_absent(at));
        self.sectors.wanted(camera, |at| {
            [
                lacks_props(at).then_some(Wanted::Props(at)),
                lacks_paint(at).then_some(Wanted::Paint(at)),
            ]
        })
    }

    fn waiting(&self) -> usize {
        let of_props = |at| self.props.as_ref().is_some_and(|it| it.is_waiting(at));
        let of_paint = |at| self.paint.as_ref().is_some_and(|it| it.is_waiting(at));
        self.sectors.waiting(|at| of_props(at) || of_paint(at))
    }

    /// The number that its result comes with.
    pub(super) fn start(&mut self, coord: IVec2, work: Work) -> u64 {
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

    /// Whether a sector near the camera does not show its cells, its props or all of its paint
    /// yet, the ground does not have its new heights or paint, or collision around the player is not there. What failed
    /// to load does not count.
    pub fn is_loading(&self) -> bool {
        let rt = &self.runtime;
        let is_painting = rt.paint.as_ref().is_some_and(PaintPages::is_changing);
        rt.loading || rt.change.is_under_way() || is_painting
    }

    /// How many sectors near the camera wait for their cells, their props or their paint.
    pub fn waiting_sectors(&self) -> usize {
        self.runtime.waiting()
    }

    /// Worst main-thread streaming time over the last 300 frames, in ms.
    pub fn worst_frame_ms(&self) -> f32 {
        self.runtime.frame_ms.iter().copied().fold(0.0, f32::max)
    }

    pub fn recent_warnings(&self) -> impl Iterator<Item = &str> {
        self.runtime.warnings.iter().map(|s| s.as_str())
    }

    // ------------------------------------------------------------ update

    /// Per-frame streaming: the collision around a place in the world, and the ground for these
    /// views, the camera's first. Dispatches the work and applies budgeted main-thread
    /// effects. Returns the zone event (if any) for the caller to forward to the ECS event
    /// queue.
    pub fn update_streaming(
        &mut self,
        center: Vec3,
        views: &[CullView],
        ctx: &mut StreamingCtx<'_>,
    ) -> StreamingFrameOutput {
        crate::profile_function!();
        if self.world.is_none() {
            return StreamingFrameOutput::default();
        }
        let start = Instant::now();
        let center_cell = world_grid::chunk_coord(center - self.offset.extend(0.0));

        let zone_changed = self.update_zone(center_cell);
        if !std::mem::replace(&mut self.runtime.has_begun, true) {
            self.end_change();
            self.show_sectors(ctx);
            self.show_props(ctx);
            self.runtime.has_new_paint = true;
        }
        if std::mem::take(&mut self.runtime.has_new_paint) {
            self.show_paint(ctx);
        }
        let Some(chunks) = self.wanted_chunks(center_cell) else {
            return StreamingFrameOutput::default();
        };

        self.runtime.frame += 1;
        // First, for the new ground says which sectors are near.
        self.collect_results();
        self.finish_change(ctx);
        self.start_change(ctx.geometry);
        self.finish_painting();
        self.start_painting();
        if self.synchronous {
            self.collect_results();
            self.finish_change(ctx);
            self.finish_painting();
        }
        let rt = &mut self.runtime;
        rt.sectors.look_around(views, self.whole_ground);
        if let Some(props) = &mut rt.props {
            props.look_around(|at| rt.sectors.is_near(at));
        }
        let camera = views.first().map_or(center, |view| view.camera_position);
        if let Some(paint) = &mut rt.paint {
            paint.look_around(rt.sectors.distances(camera));
        }
        self.forget_undesired(&chunks.loads);
        let wanted = self.runtime.wanted(camera);
        self.dispatch(&wanted, &chunks.loads, ctx.geometry);
        self.collect_results();
        self.apply_effects(start, &chunks.unloads, ctx);

        let rt = &mut self.runtime;
        let is_missing =
            |it: &IVec2| !rt.resident_chunks.contains(it) && !rt.failed_chunks.contains(it);
        rt.loading = rt.waiting() > 0 || chunks.loads.iter().any(is_missing);
        rt.record_frame(start.elapsed().as_secs_f32() * 1000.0);
        StreamingFrameOutput { zone_changed }
    }

    /// What collision to load and unload. Runs in every frame, so it looks at the places
    /// around the camera and at what is resident, however large the world is.
    pub(super) fn wanted_chunks(&self, center: IVec2) -> Option<StreamOps> {
        let world = self.world.as_ref()?;
        let chunks = &self.runtime.resident_chunks;
        Some(diff_ops(
            center,
            chunks.iter().copied(),
            |at| chunks.contains(&at),
            |at| world.has_chunk(at),
            &self.config,
        ))
    }

    /// Drops the requests of places that are not wanted any more, and the marks of those that
    /// failed there: they are tried again when the camera comes back.
    fn forget_undesired(&mut self, chunk_loads: &[IVec2]) {
        let wanted: HashSet<IVec2> = chunk_loads.iter().copied().collect();
        let rt = &mut self.runtime;
        rt.chunks_in_flight.retain(|at, _| wanted.contains(at));
        rt.failed_chunks.retain(|at| wanted.contains(at));
        // Those that have come and wait for a frame with time left, too.
        let mut ready = std::mem::take(&mut rt.ready);
        ready.retain(|done| rt.is_wanted(done));
        rt.ready = ready;
    }

    /// Goes on with `new`, which is the same world cooked again: its cells stay, and only
    /// chunks that are others are read again, or that failed. It also keeps its heights and its
    /// paint: give it others with [`set_heights`](Self::set_heights) and
    /// [`set_paint`](Self::set_paint). False if more of it changed; then it
    /// has to be loaded anew.
    pub fn replace_chunks(&mut self, mut new: LoadedWorld, ctx: &mut StreamingCtx<'_>) -> bool {
        let is_same = |old: &&LoadedWorld| {
            let [now, then] = [*old, &new].map(|world| {
                let sectors = world.ground.heights().sectors();
                sectors.map(|(at, sector)| (at, sector.material()))
            });
            old.name == new.name
                && old.manifest == new.manifest
                && now.eq(then)
                && old.large_props == new.large_props
        };
        let Some(old) = self.world.as_ref().filter(is_same) else {
            return false;
        };
        // Whoever has a copy of its heights shares the sectors with it.
        new.ground = old.ground.clone();
        let is_other = |at: &IVec2| old.cooked_chunks.get(at) != new.cooked_chunks.get(at);
        let mut others = self.runtime.resident_chunks.clone();
        others.retain(is_other);
        for coord in others {
            self.unload_chunk(coord, ctx);
        }
        new.paint = self.world.take().and_then(|old| old.paint);
        self.world = Some(new);
        let rt = &mut self.runtime;
        rt.failed_chunks.clear();
        // What is on its way may be of the files from before.
        rt.chunks_in_flight.clear();
        rt.ready
            .retain(|result| !matches!(result.made, Made::Chunk(_)));
        true
    }

    /// Gives the workers up to `max_in_flight` jobs, those that they have included. Nearest
    /// first, and the collision before what is only seen: it is small, and one stands on it.
    fn dispatch(
        &mut self,
        wanted: &[Wanted],
        chunk_loads: &[IVec2],
        geometry: &Arc<GeometryStore>,
    ) {
        let world = self.world.as_ref().expect("active");
        let rt = &mut self.runtime;
        let mut room = if self.synchronous {
            usize::MAX
        } else {
            let max = self.config.max_in_flight;
            // A change of the ground has a place of its own, or a brush would leave none.
            let is_painting = rt.paint.as_ref().is_some_and(PaintPages::has_job);
            let changes = usize::from(rt.change.has_job()) + usize::from(is_painting);
            (max + changes).saturating_sub(rt.workers().under_way)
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
        // What waits for a frame with time left has its memory, too.
        room = room.saturating_sub(rt.ready.len());
        for &wanted in wanted {
            if room == 0 {
                return;
            }
            let (part, coord) = match wanted {
                Wanted::Cell(at) => (Some(Part::Ground), at),
                Wanted::Props(at) => (Some(Part::Props), at),
                Wanted::Paint(at) => (None, at),
            };
            if part.is_some_and(|part| is_held_back(&mut self.fault, part, coord)) {
                continue;
            }
            match wanted {
                Wanted::Cell(_) => {
                    let work = Work::CellMesh {
                        ground: world.ground.clone(),
                        whole: self.whole_ground,
                        geometry: geometry.clone(),
                    };
                    let id = rt.start(coord, work);
                    rt.sectors.asked(coord, id);
                }
                Wanted::Props(_) => {
                    let job = rt.props.as_ref().and_then(|it| it.job(coord));
                    let Some(job) = job else { continue };
                    let id = rt.start(coord, Work::Props(job));
                    if let Some(props) = &mut rt.props {
                        props.asked(coord, id);
                    }
                }
                Wanted::Paint(_) => {
                    let pages = rt.paint.as_ref().zip(world.paint.as_ref());
                    let job = pages.and_then(|(pages, paint)| pages.near_job(paint, coord));
                    let Some(job) = job else { continue };
                    let id = rt.start(coord, Work::Paint(job));
                    if let Some(paint) = &mut rt.paint {
                        paint.asked(coord, id);
                    }
                }
            }
            room -= 1;
        }
    }

    /// Takes what the workers are done with, without what was cancelled meanwhile.
    fn collect_results(&mut self) {
        let synchronous = self.synchronous;
        let rt = &mut self.runtime;
        for mut done in rt.workers().finished(synchronous) {
            if rt.is_wanted(&done) {
                done.due = rt.frame + u64::from(self.slow);
                match done.made {
                    Made::Change(_) => rt.change.ready = Some(done),
                    Made::Repaint(_) => {
                        if let Some(paint) = &mut rt.paint {
                            paint.is_ready(done);
                        }
                    }
                    _ => rt.ready.push_back(done),
                }
            }
        }
        in_order(&mut rt.ready, rt.frame);
    }

    /// Budgeted main-thread stage: first the sectors that are ready to show something else,
    /// then ready loads (nearest were dispatched first, so arrival order approximates
    /// priority), then unloads. At least one op per frame guarantees progress under budget
    /// pressure.
    fn apply_effects(&mut self, start: Instant, chunks: &[IVec2], ctx: &mut StreamingCtx<'_>) {
        let budget = std::time::Duration::from_secs_f32(self.config.budget_ms / 1000.0);
        let mut switches: VecDeque<IVec2> = self.runtime.sectors.to_switch().collect();
        // Those of a sector that still shows them have become free by then.
        let mut cells: VecDeque<IVec2> = self.runtime.sectors.to_unload().collect();
        let mut chunks = chunks.iter();

        let mut ops_done = 0usize;
        while ops_done == 0 || self.synchronous || start.elapsed() < budget {
            let rt = &mut self.runtime;
            let is_due = rt.ready.front().is_some_and(|done| done.due <= rt.frame);
            if let Some(sector) = switches.pop_front() {
                self.switch(sector, ctx);
            } else if let Some(done) = is_due.then(|| rt.ready.pop_front()).flatten() {
                let sector = match done.made {
                    Made::CellMesh(_) => Some(sector_of(done.coord)),
                    _ => None,
                };
                self.apply_load(done, ctx);
                // Its last cell has come.
                let sectors = &self.runtime.sectors;
                switches.extend(sector.filter(|it| sectors.is_to_switch(*it)));
            } else if let Some(cell) = cells.pop_front() {
                self.unload_cell(cell, ctx);
            } else if let Some(chunk) = chunks.next() {
                self.unload_chunk(*chunk, ctx);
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
                if let Err(e) = mesh.and_then(|mesh| self.load_cell(coord, mesh, ctx)) {
                    self.runtime.sectors.failed(coord);
                    self.runtime.warn(format!("cell {coord}: {e}"));
                }
            }
            Made::Props(staged) => {
                let came = rt.props.as_mut().map(|it| it.came(coord, staged));
                if let Some(Err(e)) = came {
                    rt.warn(format!("props of sector {coord}: {e}"));
                }
            }
            Made::Paint(staged) => {
                let came = rt.paint.as_mut().map(|it| it.came(coord, staged));
                if let Some(Err(e)) = came {
                    rt.warn(format!("the paint of sector {coord}: {e}"));
                }
            }
            // They have their own way: `finish_change` and `finish_painting`.
            Made::Change(_) | Made::Repaint(_) => {}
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

    fn unload_chunk(&mut self, coord: IVec2, ctx: &mut StreamingCtx<'_>) {
        if self.runtime.resident_chunks.remove(&coord) {
            ctx.collision.remove_chunk(coord);
        }
    }

    // ------------------------------------------------------------ flush

    /// Synchronously tears down all streamed content: despawns cells,
    /// releases meshes, removes chunks, cancels in-flight IO. Must run
    /// before scene swaps, tab parking, and asset hot-reload rebuilds.
    pub fn flush(&mut self, ctx: &mut StreamingCtx<'_>) {
        self.end_change();
        self.remove_sectors(ctx);
        self.remove_props(ctx);
        self.runtime.paint = None;
        self.runtime.has_begun = false;
        let mut chunks: Vec<IVec2> = self.runtime.resident_chunks.iter().copied().collect();
        chunks.sort_by_key(|c| (c.y, c.x));
        for coord in chunks {
            self.unload_chunk(coord, ctx);
        }
        // Cancel pending IO: tokens won't match on arrival.
        self.runtime.chunks_in_flight.clear();
        self.runtime.ready.clear();
        self.runtime.loading = false;
        self.runtime.failed_chunks.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collision_that_is_ready_goes_before_meshes_that_waited_longer() {
        let done = |id, due, made| Done {
            id,
            due,
            coord: IVec2::ZERO,
            made,
        };
        let mesh = |id, due| done(id, due, Made::CellMesh(Err(String::new())));
        let chunk = |id, due| done(id, due, Made::Chunk(Err(String::new())));
        let mut ready = [
            mesh(0, 10),
            mesh(1, 10),
            mesh(2, 13),
            chunk(3, 11),
            chunk(4, 13),
        ]
        .into();
        in_order(&mut ready, 11);
        assert!(ready.iter().map(|done| done.id).eq([3, 0, 1, 4, 2]));
    }

    #[test]
    fn a_job_that_no_thread_takes_is_done_all_the_same() {
        let mut workers = Workers {
            jobs: crossbeam_channel::unbounded().0,
            done: crossbeam_channel::unbounded().1,
            under_way: 0,
            made_here: Vec::new(),
        };
        let path = "none.ccol".to_string();
        workers.start(Job {
            id: 7,
            coord: IVec2::ZERO,
            work: Work::Chunk { path, hash: None },
        });
        for wait in [false, true] {
            let ids: Vec<u64> = workers.finished(wait).iter().map(|done| done.id).collect();
            assert_eq!(ids, if wait { vec![] } else { vec![7] });
            assert_eq!(workers.under_way, 0);
        }
    }
}
