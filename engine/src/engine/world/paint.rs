//! What the ground of a world is painted with. The weights for far away of all sectors are on
//! the GPU as long as the world is there, the finest ones of a sector while the camera is near
//! it. That goes by the distance alone: the mesh of a sector and those of its cells show the
//! same weights, and neither of them waits for any.
//!
//! What a brush changes takes its place some frames later, all sectors of a stroke in one frame,
//! so that no line shows between two of them. Until then all stays as it was.

use super::changes::WAIT;
use super::ground::in_parallel;
use super::lifecycle::{Done, Made, StreamingCtx, Work};
use super::near::{FARTHER, NEAR};
use super::streamer::WorldStreamer;
use crate::engine::assets::asset_source::{self, AssetFiles};
use crate::engine::rendering::rendering_3d::{
    FramePaint, GeometryStore, MaterialStore, PaintArena, PaintStager, StagedPaint, SPARE_FAR_PAGES,
};
use game_shared::paint::{
    Far, PaintList, PaintMaterial, PaintedSector, Weights, LAYERS, PAINT_LIST_VERSION,
};
use game_shared::world_manifest::WorldManifest;
use glam::IVec2;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// How many sectors change in one frame at most: there are free pages for so many. Only a change
/// that is larger shows its edges for some frames. The largest brush touches 16, and no more than
/// 32 are ever near.
const AT_ONCE: usize = SPARE_FAR_PAGES as usize;

/// Where the weights of a sector are.
#[derive(Clone, Debug)]
pub enum PaintSource {
    File(PaintedSector),
    Edited(Arc<Weights>),
}

impl PaintSource {
    /// Not whether two that were painted have the same by chance.
    fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::File(own), Self::File(other)) => own == other,
            (Self::Edited(own), Self::Edited(other)) => Arc::ptr_eq(own, other),
            _ => false,
        }
    }
}

/// What the ground of a world is painted with, drawn or not.
pub struct GroundPaint {
    /// With the files of when it was read.
    list: Arc<PaintList>,
    /// Those that have something else than the first material.
    sectors: HashMap<IVec2, PaintSource>,
}

impl GroundPaint {
    pub fn new(list: PaintList) -> Self {
        let sectors = list.sectors.iter();
        let sectors = sectors.map(|it| (it.coord.into(), PaintSource::File(it.clone())));
        Self {
            sectors: sectors.collect(),
            list: Arc::new(list),
        }
    }

    /// As it was read. Later its materials are those of the last
    /// [`set_paint`](WorldStreamer::set_paint).
    pub fn list(&self) -> &PaintList {
        &self.list
    }

    /// For a sector that is painted.
    fn job(&self, at: IVec2, stager: PaintStager, parts: Parts) -> Option<PaintJob> {
        Some(PaintJob {
            source: self.sectors.get(&at)?.clone(),
            list: self.list.clone(),
            stager,
            parts,
        })
    }
}

/// Which of its weights to make ready.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Parts {
    Near,
    Far,
    Both,
}

/// What a worker needs for a sector.
pub(super) struct PaintJob {
    source: PaintSource,
    list: Arc<PaintList>,
    stager: PaintStager,
    parts: Parts,
}

/// The weights of a sector, which only lack their places on the GPU.
pub(super) struct StagedSector {
    near: Option<StagedPaint>,
    far: Option<StagedPaint>,
}

impl PaintJob {
    pub(super) fn run(self) -> Result<StagedSector, String> {
        let near = (self.parts != Parts::Far).then(|| self.near());
        let far = (self.parts != Parts::Near).then(|| self.far());
        Ok(StagedSector {
            near: near.transpose()?,
            far: far.transpose()?,
        })
    }

    fn near(&self) -> Result<StagedPaint, String> {
        let staged = match &self.source {
            PaintSource::Edited(weights) => self.stager.near(weights),
            PaintSource::File(it) => {
                let weights = read(&it.weights, |bytes| self.list.weights(it, bytes))?;
                self.stager.near(&weights)
            }
        };
        staged.map_err(|e| e.to_string())
    }

    fn far(&self) -> Result<StagedPaint, String> {
        let far = match &self.source {
            PaintSource::Edited(weights) => Far::of(weights),
            PaintSource::File(it) => read(&it.far, |bytes| self.list.far(bytes))?,
        };
        self.stager.far(&far).map_err(|e| e.to_string())
    }
}

fn read<T>(path: &str, of: impl FnOnce(&[u8]) -> Result<T, String>) -> Result<T, String> {
    let bytes = asset_source::read_bytes(path).map_err(|e| e.to_string());
    let made = bytes.and_then(|bytes| of(&bytes));
    made.map_err(|e| format!("{path}: {e}"))
}

enum Near {
    Absent,
    /// With the number of its job.
    Asked(u64),
    Loaded,
    /// Tried again after the camera was away.
    Failed,
}

/// The pages of a world, and what is under way to them.
pub(super) struct PaintPages {
    arena: PaintArena,
    /// Of the painted sectors around the camera. The others have only the coarse ones.
    near: HashMap<IVec2, Near>,
    /// What somebody painted, and no job has begun with.
    wanted: BTreeSet<(i32, i32)>,
    /// The number of the job that has some of it, and which sectors.
    job: Option<(u64, BTreeSet<(i32, i32)>)>,
    /// It is ready, and waits for its frame, or for pages.
    ready: Option<Done>,
    /// Those that failed, which stay as they were, and the frame in which they are tried again.
    failed: BTreeSet<(i32, i32)>,
    again: u64,
}

/// All sectors of a change. `None` for one on which nothing is painted any more, and an error for
/// one that stays as it is.
pub(super) type Painted = Vec<(IVec2, Result<Option<StagedSector>, String>)>;

/// The same for the workers.
pub(super) type Repaint = Vec<(IVec2, Option<PaintJob>)>;

pub(super) fn repaint(sectors: Repaint) -> Painted {
    let staged = sectors.into_iter();
    staged
        .map(|(at, job)| (at, job.map(PaintJob::run).transpose()))
        .collect()
}

impl PaintPages {
    fn new(
        paint: &GroundPaint,
        sectors: usize,
        geometry: &Arc<GeometryStore>,
        warnings: &mut Vec<String>,
    ) -> Result<Self, String> {
        let arena = PaintArena::new(geometry.clone(), sectors);
        let mut arena = arena.map_err(|e| e.to_string())?;
        let jobs = paint.sectors.keys().filter_map(|at| {
            let job = paint.job(*at, arena.stager(), Parts::Far)?;
            Some((*at, job))
        });
        let jobs: Vec<_> = jobs.collect();
        let staged = in_parallel(&jobs, |(at, job)| (*at, job.far()));
        for (at, staged) in staged {
            let page = staged.and_then(|it| arena.place(it).ok_or("no page is free".into()));
            match page {
                Ok(far) => arena.set_far(at, far),
                Err(e) => warnings.push(format!("the paint of sector {at}: {e}")),
            }
        }
        Ok(Self {
            arena,
            near: HashMap::new(),
            wanted: BTreeSet::new(),
            job: None,
            ready: None,
            failed: BTreeSet::new(),
            again: 0,
        })
    }

    /// Finds out which sectors need their finest weights, lets go of those of the others, and
    /// forgets what was asked for them. `sectors` are all, with how far away they are, squared.
    pub(super) fn look_around(&mut self, sectors: impl Iterator<Item = (IVec2, f32)>) {
        for (at, squared_distance) in sectors {
            if squared_distance >= (NEAR + FARTHER).powi(2) {
                if let Some(Near::Loaded) = self.near.remove(&at) {
                    self.arena.set_near(at, None);
                }
            } else if squared_distance < NEAR.powi(2) && self.arena.has(at) {
                self.near.entry(at).or_insert(Near::Absent);
            }
        }
    }

    /// Whether they are to be asked for. The change that a sector waits for brings them: alone
    /// they would show what its other sectors do not yet.
    pub(super) fn is_absent(&self, at: IVec2) -> bool {
        matches!(self.near.get(&at), Some(Near::Absent)) && !self.changes(at)
    }

    fn changes(&self, at: IVec2) -> bool {
        let at = (at.y, at.x);
        let is_in = |(_, sectors): &(u64, BTreeSet<_>)| sectors.contains(&at);
        let waits = self.wanted.contains(&at) || self.failed.contains(&at);
        waits || self.job.as_ref().is_some_and(is_in)
    }

    /// Whether they are still to come.
    pub(super) fn is_waiting(&self, at: IVec2) -> bool {
        matches!(self.near.get(&at), Some(Near::Absent | Near::Asked(_)))
    }

    /// For the finest weights of a sector.
    pub(super) fn near_job(&self, paint: &GroundPaint, at: IVec2) -> Option<PaintJob> {
        paint.job(at, self.arena.stager(), Parts::Near)
    }

    pub(super) fn asked(&mut self, at: IVec2, id: u64) {
        self.near.insert(at, Near::Asked(id));
    }

    pub(super) fn is_asked(&self, at: IVec2, id: u64) -> bool {
        matches!(self.near.get(&at), Some(Near::Asked(asked)) if *asked == id)
    }

    pub(super) fn came(
        &mut self,
        at: IVec2,
        staged: Result<StagedSector, String>,
    ) -> Result<(), String> {
        let page = staged.map(|it| it.near.and_then(|near| self.arena.place(near)));
        let state = match &page {
            Ok(Some(_)) => Near::Loaded,
            // Frames that are on their way still have the last free ones.
            Ok(None) => Near::Absent,
            Err(_) => Near::Failed,
        };
        self.near.insert(at, state);
        self.arena.set_near(at, page?);
        Ok(())
    }

    pub(super) fn has_job(&self) -> bool {
        self.job.is_some()
    }

    pub(super) fn is_job(&self, id: u64) -> bool {
        self.job.as_ref().is_some_and(|(job, _)| *job == id)
    }

    pub(super) fn is_ready(&mut self, done: Done) {
        self.ready = Some(done);
    }

    pub(super) fn is_changing(&self) -> bool {
        self.job.is_some() || !self.wanted.is_empty()
    }

    /// Shows all sectors of a change, or gives it back if there are not pages for all. Tells
    /// which of them failed.
    fn show(&mut self, painted: Painted) -> Result<Vec<(IVec2, String)>, Painted> {
        let count = |of: fn(&StagedSector) -> bool| {
            let staged = painted
                .iter()
                .filter_map(|(_, it)| it.as_ref().ok()?.as_ref());
            staged.filter(|it| of(it)).count()
        };
        let needed = [count(|it| it.near.is_some()), count(|it| it.far.is_some())];
        let [near, far] = self.arena.free_pages();
        if near < needed[0] || far < needed[1] {
            return Err(painted);
        }
        let mut failed = Vec::new();
        for (at, staged) in painted {
            let staged = match staged {
                Ok(Some(staged)) => staged,
                Ok(None) => {
                    self.arena.remove(at);
                    self.near.remove(&at);
                    continue;
                }
                Err(e) => {
                    failed.push((at, e));
                    continue;
                }
            };
            let far = staged.far.and_then(|it| self.arena.place(it));
            if let Some(far) = far {
                self.arena.set_far(at, far);
            }
            if let Some(near) = staged.near.and_then(|it| self.arena.place(it)) {
                self.arena.set_near(at, Some(near));
                self.near.insert(at, Near::Loaded);
            }
        }
        Ok(failed)
    }
}

impl WorldStreamer {
    /// In the first frame of a world.
    pub(super) fn show_paint(&mut self, ctx: &mut StreamingCtx<'_>) {
        crate::profile_function!();
        let world = self.world.as_ref().expect("active");
        let Some(paint) = &world.paint else {
            return;
        };
        let mut warnings = Vec::new();
        // Also those whose heights are missing.
        let sectors = world.manifest.sectors.len();
        match PaintPages::new(paint, sectors, ctx.geometry, &mut warnings) {
            Ok(pages) => self.runtime.paint = Some(pages),
            Err(e) => warnings.push(format!("the ground has no paint: {e}")),
        }
        for warning in warnings {
            self.runtime.warn(warning);
        }
    }

    /// The ground is to be painted with these materials, and like this in these sectors: the
    /// others have the first material. New weights are seen some frames later, and what is set
    /// meanwhile comes after that. The world needs no list for it.
    pub fn set_paint(
        &mut self,
        materials: Vec<PaintMaterial>,
        mut sectors: HashMap<IVec2, PaintSource>,
    ) {
        let Some(world) = &mut self.world else {
            return;
        };
        let known = world.manifest.sectors.iter();
        let known: HashSet<_> = known.map(|it| IVec2::from(it.coord)).collect();
        sectors.retain(|at, _| known.contains(at));
        if world.paint.is_none() {
            // Its pages come with the next frame.
            self.runtime.has_new_paint = true;
        }
        let paint = world.paint.get_or_insert_with(|| {
            GroundPaint::new(PaintList {
                version: PAINT_LIST_VERSION,
                materials: Vec::new(),
                sectors: Vec::new(),
            })
        });
        if paint.list.materials != materials {
            Arc::make_mut(&mut paint.list).materials = materials;
        }
        let old = std::mem::replace(&mut paint.sectors, sectors);
        let Some(pages) = &mut self.runtime.paint else {
            return;
        };
        let new = &paint.sectors;
        let gone = old.keys().filter(|at| !new.contains_key(at));
        let others = new.iter().filter(|(at, new)| {
            let old = old.get(at);
            !old.is_some_and(|old| old.is_same(new))
        });
        let others = gone.chain(others.map(|(at, _)| at));
        pages.wanted.extend(others.map(|at| (at.y, at.x)));
    }

    /// Whether the ground is drawn with a list of materials.
    pub fn has_paint(&self) -> bool {
        self.world
            .as_ref()
            .is_some_and(|world| world.paint.is_some())
    }

    pub(super) fn start_painting(&mut self) {
        let world = self.world.as_ref().expect("active");
        let rt = &mut self.runtime;
        let (Some(pages), Some(paint)) = (&mut rt.paint, &world.paint) else {
            return;
        };
        if pages.again <= rt.frame {
            pages.wanted.append(&mut pages.failed);
        }
        if pages.job.is_some() || pages.wanted.is_empty() {
            return;
        }
        let mut sectors = Repaint::new();
        let mut coords = BTreeSet::new();
        while let Some((y, x)) = pages.wanted.pop_first() {
            let at = IVec2::new(x, y);
            coords.insert((y, x));
            // The finest as well if they are there, or else it would lose them for some frames.
            let is_new = !pages.arena.has(at) && rt.sectors.is_near(at);
            let parts = match is_new || pages.near.contains_key(&at) {
                true => Parts::Both,
                false => Parts::Far,
            };
            sectors.push((at, paint.job(at, pages.arena.stager(), parts)));
            if sectors.len() == AT_ONCE {
                break;
            }
        }
        let job = rt.start(IVec2::ZERO, Work::Repaint(sectors));
        if let Some(pages) = &mut rt.paint {
            pages.job = Some((job, coords));
        }
    }

    pub(super) fn finish_painting(&mut self) {
        let rt = &mut self.runtime;
        let frame = rt.frame;
        let Some(pages) = &mut rt.paint else {
            return;
        };
        let Some(done) = pages.ready.take_if(|done| done.due <= frame) else {
            return;
        };
        let Made::Repaint(painted) = done.made else {
            return;
        };
        let mut warnings = Vec::new();
        match painted.map(|painted| pages.show(painted)) {
            Ok(Err(painted)) => {
                let made = Made::Repaint(Ok(painted));
                pages.ready = Some(Done { made, ..done });
                return;
            }
            Ok(Ok(failed)) => {
                pages
                    .failed
                    .extend(failed.iter().map(|(at, _)| (at.y, at.x)));
                let warning = |(at, e)| format!("sector {at} is not painted anew: {e}");
                warnings.extend(failed.into_iter().map(warning));
            }
            Err(e) => {
                let sectors = pages.job.take().map(|(_, sectors)| sectors);
                pages.failed.extend(sectors.into_iter().flatten());
                warnings.push(format!("the ground is not painted anew: {e}"));
            }
        }
        pages.job = None;
        if !warnings.is_empty() {
            pages.again = frame + WAIT;
        }
        for warning in warnings {
            rt.warn(warning);
        }
    }

    /// Those of the ground, for whoever loads what a frame draws.
    pub fn paint_materials(&self) -> impl Iterator<Item = &str> {
        let paint = self.world.iter().filter_map(|world| world.paint.as_ref());
        let materials = paint.flat_map(|it| &it.list.materials);
        materials.map(|it| it.material.as_str())
    }

    /// What a frame draws the ground with. `None` if the world has no paint: then each sector
    /// has the material of its heights. `materials` have been told of
    /// [`Self::paint_materials`].
    pub fn frame_paint(&self, materials: &MaterialStore) -> Option<FramePaint> {
        let paint = self.world.as_ref()?.paint.as_ref()?;
        let (mut indices, mut metres) = ([0; LAYERS], [0.0; LAYERS]);
        for (i, it) in paint.list.materials.iter().enumerate().take(LAYERS) {
            // What is wrong with one that is not there was said when it was loaded.
            indices[i] = materials.index(&it.material).unwrap_or(0);
            metres[i] = it.metres;
        }
        Some(self.runtime.paint.as_ref()?.arena.frame(indices, metres))
    }
}

/// The list of a scene that is called so, if it has one. An error is one that cannot be used.
pub fn read_list(
    files: &AssetFiles,
    scene: &str,
    world: &WorldManifest,
) -> Result<Option<PaintList>, String> {
    let path = format!("world/{scene}.paint.ron");
    if !files.exists(&path) {
        return Ok(None);
    }
    let list = files.read_content(&path);
    let checked = list.and_then(|list| check(list, scene, world));
    checked.map(Some).map_err(|e| format!("{path}: {e}"))
}

fn check(list: PaintList, scene: &str, world: &WorldManifest) -> Result<PaintList, String> {
    list.check(scene)?;
    let mut lists = list.sectors.iter();
    if let Some(it) = lists.find(|it| world.sectors.iter().all(|own| own.coord != it.coord)) {
        return Err(format!("the world has no sector {:?}", it.coord));
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::super::streamer::tests::world;
    use super::*;
    use crate::engine::camera::Camera3D;
    use crate::engine::collision::world::CollisionWorld;
    use crate::engine::rendering::common::gpu_context::GpuContext;
    use crate::engine::rendering::rendering_3d::{cull_views, MeshManager};
    use glam::Vec3;

    /// A world of six sectors by six, whose materials are of no matter here.
    struct View {
        gpu: Arc<GpuContext>,
        streamer: WorldStreamer,
        world: hecs::World,
        meshes: MeshManager,
        collision: CollisionWorld,
    }

    fn weights(first: u8) -> Option<Arc<Weights>> {
        Some(Arc::new(Weights::new(|_, _| [first, 255 - first, 0, 0])))
    }

    impl View {
        fn new() -> Option<Self> {
            let gpu = GpuContext::for_tests()?;
            let mut loaded = world(24);
            loaded.cooked_chunks.clear();
            let material = |path: &str| PaintMaterial {
                material: path.into(),
                metres: 4.0,
            };
            loaded.paint = Some(GroundPaint::new(PaintList {
                version: PAINT_LIST_VERSION,
                materials: vec![material("a.material"), material("b.material")],
                sectors: Vec::new(),
            }));
            let mut streamer = WorldStreamer::default();
            (streamer.world, streamer.synchronous) = (Some(loaded), true);
            Some(Self {
                gpu,
                streamer,
                world: hecs::World::new(),
                meshes: MeshManager::default(),
                collision: CollisionWorld::new(),
            })
        }

        fn with<R>(&mut self, f: impl FnOnce(&mut WorldStreamer, &mut StreamingCtx<'_>) -> R) -> R {
            let mut ctx = StreamingCtx {
                world: &mut self.world,
                meshes: &mut self.meshes,
                geometry: &self.gpu.geometry,
                collision: &mut self.collision,
            };
            f(&mut self.streamer, &mut ctx)
        }

        fn tick(&mut self, x: f32) {
            let place = Vec3::new(x, 128.0, 2.0);
            let clip = Camera3D::new(480.0, 270.0).view().clip_from_relative();
            let views = cull_views(clip, 270.0, place, None);
            self.with(|streamer, ctx| streamer.update_streaming(place, &views, ctx));
            // Copies what waits, as a frame does.
            self.gpu.geometry.upload_all();
        }

        /// Something else on these sectors, or nothing.
        fn paint(&mut self, others: impl IntoIterator<Item = (IVec2, Option<Arc<Weights>>)>) {
            let paint = self
                .streamer
                .world
                .as_ref()
                .and_then(|it| it.paint.as_ref());
            let paint = paint.expect("a list");
            let (materials, mut sectors) = (paint.list.materials.clone(), paint.sectors.clone());
            for (at, weights) in others {
                match weights {
                    Some(weights) => drop(sectors.insert(at, PaintSource::Edited(weights))),
                    None => drop(sectors.remove(&at)),
                }
            }
            self.streamer.set_paint(materials, sectors);
        }

        fn pages(&self) -> &PaintPages {
            self.streamer.runtime.paint.as_ref().expect("paint")
        }

        /// What the shader gets of a sector: its coarse page and its finest one.
        fn shown(&self, at: IVec2) -> [u32; 2] {
            let paint = self.pages().arena.frame([0; LAYERS], [1.0; LAYERS]);
            paint.of(at, IVec2::ZERO)
        }

        fn has_finest(&self, at: IVec2) -> bool {
            self.shown(at)[1] != 0xffff
        }
    }

    #[test]
    fn the_finest_weights_of_a_sector_come_and_go_with_the_camera() {
        let Some(mut view) = View::new() else {
            return;
        };
        let (here, far) = (IVec2::ZERO, IVec2::new(2, 0));
        view.paint([(here, weights(9)), (far, weights(8))]);
        view.tick(10.0);
        let free = view.pages().arena.free_pages();
        assert!(view.has_finest(here));
        // It is 502 m away, and the next one is not painted.
        assert!(view.has_finest(far));
        assert!(!view.has_finest(IVec2::X));
        assert_eq!(view.shown(IVec2::X), view.shown(IVec2::NEG_X));
        assert!(!view.streamer.is_loading());

        view.tick(-50.0);
        assert!(view.has_finest(far), "562 m away it still has them");
        view.tick(-70.0);
        assert!(!view.has_finest(far));
        assert_eq!(view.pages().arena.free_pages(), [free[0] + 1, free[1]]);
        view.tick(-50.0);
        assert!(!view.has_finest(far), "it does not get them back yet");
        view.tick(10.0);
        assert!(view.has_finest(far));
        assert_eq!(view.pages().arena.free_pages(), free);
    }

    #[test]
    fn a_stroke_shows_in_all_of_its_sectors_at_once() {
        let Some(mut view) = View::new() else {
            return;
        };
        let both = [IVec2::ZERO, IVec2::X];
        view.paint(both.map(|at| (at, weights(9))));
        view.tick(200.0);
        let before = both.map(|at| view.shown(at));
        let free = view.pages().arena.free_pages();

        view.streamer.slow = 3;
        view.paint(both.map(|at| (at, weights(80))));
        for _ in 0..3 {
            view.tick(200.0);
            assert_eq!(both.map(|at| view.shown(at)), before);
            assert!(view.streamer.is_loading());
        }
        view.tick(200.0);
        for (at, before) in both.into_iter().zip(before) {
            let now = view.shown(at);
            assert!(now[0] != before[0] && now[1] != before[1], "{at}");
        }
        assert!(!view.streamer.is_loading());
        assert_eq!(view.pages().arena.free_pages(), free);

        view.streamer.slow = 0;
        view.paint([(IVec2::ZERO, None), (IVec2::X, weights(7))]);
        view.tick(200.0);
        assert_eq!(view.shown(IVec2::ZERO), view.shown(IVec2::NEG_X));
        assert!(view.has_finest(IVec2::X));
        assert_eq!(view.pages().arena.free_pages(), [free[0] + 1, free[1] + 1]);
    }

    /// Those that were read before a stroke, and come after it.
    #[test]
    fn weights_that_come_late_do_not_take_the_place_of_newer_ones() {
        let Some(mut view) = View::new() else {
            return;
        };
        view.paint([(IVec2::X, weights(9))]);
        view.tick(-900.0);
        view.tick(-900.0);
        assert!(!view.has_finest(IVec2::X));
        view.streamer.slow = 3;
        view.tick(100.0);
        assert!(view.streamer.is_loading(), "they are asked for");
        // Those of the stroke are ready at once.
        view.streamer.slow = 0;
        view.paint([(IVec2::X, weights(80))]);
        view.tick(100.0);
        let new = view.shown(IVec2::X);
        assert!(view.has_finest(IVec2::X));
        for _ in 0..4 {
            view.tick(100.0);
            assert_eq!(view.shown(IVec2::X), new);
        }
        assert!(!view.streamer.is_loading());
    }

    /// The finest weights of a sector that comes near while it changes.
    #[test]
    fn a_change_shows_nowhere_before_all_of_it_is_there() {
        let Some(mut view) = View::new() else {
            return;
        };
        let both = [IVec2::X, IVec2::new(2, 0)];
        view.paint(both.map(|at| (at, weights(9))));
        view.tick(-900.0);
        let before = both.map(|at| view.shown(at));
        view.streamer.slow = 3;
        view.paint(both.map(|at| (at, weights(80))));
        view.tick(-900.0);
        view.streamer.slow = 0;
        for _ in 0..2 {
            view.tick(500.0);
            assert_eq!(both.map(|at| view.shown(at)), before);
            assert!(view.streamer.is_loading());
        }
        view.tick(500.0);
        view.tick(500.0);
        for (at, before) in both.into_iter().zip(before) {
            assert!(
                view.shown(at)[0] != before[0] && view.has_finest(at),
                "{at}"
            );
        }
        assert!(!view.streamer.is_loading());
    }

    /// Frames that are on their way have the pages of before.
    #[test]
    fn a_change_waits_until_there_are_pages_for_all_of_it() {
        let Some(mut view) = View::new() else {
            return;
        };
        let both = [IVec2::ZERO, IVec2::X];
        let mut frames = Vec::new();
        let mut last = None;
        for i in 0..100 {
            let new = weights(i);
            view.paint(both.map(|at| (at, new.clone())));
            view.tick(200.0);
            let now = both.map(|at| view.shown(at));
            if last == Some(now) {
                break;
            }
            last = Some(now);
            frames.push(view.pages().arena.frame([0; LAYERS], [1.0; LAYERS]));
        }
        assert!(view.pages().arena.free_pages()[0] < 2, "it did not wait");
        view.tick(200.0);
        assert_eq!(last, Some(both.map(|at| view.shown(at))));
        assert!(view.streamer.is_loading());

        frames.clear();
        view.tick(200.0);
        assert!(!view.streamer.is_loading());
        let now = both.map(|at| view.shown(at));
        assert!(now[0] != last.expect("shown")[0] && now[1] != last.expect("shown")[1]);
    }

    #[test]
    fn a_change_that_fails_is_tried_again() {
        asset_source::init_filesystem_if_unset("content".into());
        let Some(mut view) = View::new() else {
            return;
        };
        view.tick(100.0);
        let base = view.shown(IVec2::X);
        let set = |view: &mut View, source| {
            let world = view.streamer.world.as_mut().expect("a world");
            let paint = world.paint.as_mut().expect("paint");
            paint.sectors.insert(IVec2::X, source);
        };
        view.paint([(IVec2::ZERO, weights(9))]);
        set(
            &mut view,
            PaintSource::File(PaintedSector::new("none", [1, 0], 0)),
        );
        let pages = view.streamer.runtime.paint.as_mut().expect("paint");
        pages.wanted.insert((0, 1));
        view.tick(100.0);
        assert!(view.has_finest(IVec2::ZERO), "the other one shows");
        assert_eq!(view.shown(IVec2::X), base);
        assert!(!view.streamer.is_loading(), "nobody waits for it");
        // The file is there now.
        set(&mut view, PaintSource::Edited(weights(7).expect("weights")));
        (0..WAIT - 1).for_each(|_| view.tick(100.0));
        assert_eq!(view.shown(IVec2::X), base);
        view.tick(100.0);
        assert!(view.has_finest(IVec2::X));
    }

    #[test]
    fn a_world_that_is_built_anew_keeps_what_was_painted() {
        let Some(mut view) = View::new() else {
            return;
        };
        let all: Vec<_> = (0..36).map(|i| IVec2::new(i % 6 - 3, i / 6 - 3)).collect();
        view.tick(0.0);
        view.paint(all.iter().map(|at| (*at, weights(9))));
        view.tick(0.0);
        // All of them at once.
        let is_painted = |view: &View| {
            let base = view.pages().arena.free_pages()[1];
            all.iter().all(|at| view.pages().arena.has(*at)) && base == AT_ONCE
        };
        assert!(is_painted(&view));
        let free = view.pages().arena.free_pages();
        view.with(|streamer, ctx| streamer.flush(ctx));
        assert!(view.streamer.runtime.paint.is_none());
        view.tick(0.0);
        assert!(is_painted(&view));
        assert_eq!(view.pages().arena.free_pages(), free);
    }
}
