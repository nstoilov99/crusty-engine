//! Ground that changes while it is drawn: under a brush, and when a stroke is undone. A worker
//! makes all meshes that become others together, and they take their places in one frame, so that
//! no gap opens between two of them. Until then all of the ground stays as it was.

use super::ground::{in_parallel, Difference, Ground, Piece};
use super::lifecycle::{Done, Made, StreamingCtx, Work};
use super::streamer::WorldStreamer;
use crate::engine::math::Aabb;
use crate::engine::physics::PhysicsWorld;
use crate::engine::rendering::rendering_3d::{GeometryStore, StagedGpuMesh};
use game_shared::terrain::Terrain;
use glam::IVec2;
use std::sync::Arc;

/// How many frames pass after a change that failed, until it is tried again.
pub(super) const WAIT: u64 = 120;

/// What the ground is to become.
#[derive(Default)]
pub(super) struct Change {
    /// The heights that the ground is to have and does not have yet.
    wanted: Option<Terrain>,
    /// No job has begun with those.
    is_new: bool,
    /// The last job failed. In this frame another begins with the same heights.
    again: Option<u64>,
    /// The number of the job that is under way.
    job: Option<u64>,
    /// The cells that have come since it began, whose meshes are of the ground of before.
    late: Vec<IVec2>,
    /// It is ready, and waits for its frame.
    pub(super) ready: Option<Done>,
}

impl Change {
    pub(super) fn has_job(&self) -> bool {
        self.job.is_some()
    }

    pub(super) fn is_job(&self, id: u64) -> bool {
        self.job == Some(id)
    }

    pub(super) fn cell_came(&mut self, at: IVec2) {
        if self.job.is_some() {
            self.late.push(at);
        }
    }

    pub(super) fn is_under_way(&self) -> bool {
        self.is_new || self.job.is_some()
    }
}

/// The mesh of a piece of ground, which only lacks its place on the GPU.
pub(super) struct StagedPiece {
    piece: Piece,
    pub(super) mesh: StagedGpuMesh,
    bounds: Aabb,
    /// How far it is off the heights where it is finest.
    error: f32,
}

impl StagedPiece {
    /// `whole`: a cell without its coarse levels.
    pub(super) fn new(
        ground: &Ground,
        piece: Piece,
        whole: bool,
        geometry: &GeometryStore,
    ) -> Result<Self, String> {
        let mesh = ground.mesh(piece).ok_or("no heights")?;
        let is_whole = whole && matches!(piece, Piece::Cell(_));
        let mesh = if is_whole { mesh.whole() } else { mesh };
        Ok(Self {
            piece,
            mesh: StagedGpuMesh::of_ground(&mesh, geometry).map_err(|e| e.to_string())?,
            bounds: mesh.bounds,
            error: mesh.errors[0],
        })
    }
}

/// The new ground, and the meshes that are others in it.
pub(super) struct Changed {
    ground: Arc<Ground>,
    difference: Difference,
    pieces: Vec<StagedPiece>,
}

impl Changed {
    /// `pieces` are those that have a mesh now.
    pub(super) fn new(
        before: &Ground,
        heights: Terrain,
        mut pieces: Vec<Piece>,
        whole: bool,
        geometry: &GeometryStore,
    ) -> Result<Self, String> {
        crate::profile_function!();
        let ground = before.with(heights);
        let difference = ground.difference(before);
        pieces.retain(|piece| ground.is_other(before, &difference, *piece));
        let pieces = in_parallel(&pieces, |piece| {
            StagedPiece::new(&ground, *piece, whole, geometry)
        });
        Ok(Self {
            pieces: pieces.into_iter().collect::<Result<_, _>>()?,
            difference,
            ground: Arc::new(ground),
        })
    }
}

impl WorldStreamer {
    /// The ground is to have these heights in the sectors that it has. It has them some frames
    /// later, and those that are set meanwhile after that. Before the first update of a world it
    /// has them at once, and gets the other sectors too.
    pub fn set_heights(&mut self, heights: Terrain) {
        let now = self.heights();
        if now.is_none_or(|now| heights.is_same(now)) {
            return;
        }
        if let Some(world) = self.world.as_mut().filter(|_| self.runtime.is_empty()) {
            world.ground = Arc::new(world.ground.with(heights));
            return;
        }
        let Some(world) = &self.world else {
            return;
        };
        let heights = world.ground.heights().with_heights_of(&heights);
        let change = &mut self.runtime.change;
        change.wanted = Some(heights);
        change.is_new = true;
    }

    /// Those of the world, or those that it is to have, if some were set since.
    pub fn heights(&self) -> Option<&Terrain> {
        let world = self.world.as_ref()?;
        let wanted = self.runtime.change.wanted.as_ref();
        Some(wanted.unwrap_or(world.ground.heights()))
    }

    /// Whether it is to have other heights than those that are drawn.
    pub fn is_changing(&self) -> bool {
        self.runtime.change.wanted.is_some()
    }

    /// Puts [`Self::heights`] under the bodies that can fall, drawn or not. To be called before
    /// each step of the game.
    pub fn lay_ground(&self, physics: &mut PhysicsWorld) {
        if let Some(heights) = self.heights() {
            physics.lay_ground(heights, self.offset);
        }
    }

    pub(super) fn start_change(&mut self, geometry: &Arc<GeometryStore>) {
        let world = self.world.as_ref().expect("active");
        let rt = &mut self.runtime;
        let is_time = rt.change.again.is_some_and(|frame| frame <= rt.frame);
        if rt.change.job.is_some() || !(rt.change.is_new || is_time) {
            return;
        }
        rt.change.again = None;
        let Some(heights) = rt.change.wanted.clone() else {
            return;
        };
        let work = Work::Change {
            ground: world.ground.clone(),
            heights,
            pieces: rt.sectors.with_mesh().collect(),
            whole: self.whole_ground,
            geometry: geometry.clone(),
        };
        let job = rt.start(IVec2::ZERO, work);
        rt.change.job = Some(job);
        rt.change.is_new = false;
        rt.change.late.clear();
    }

    pub(super) fn finish_change(&mut self, ctx: &mut StreamingCtx<'_>) {
        let rt = &mut self.runtime;
        let frame = rt.frame;
        let Some(done) = rt.change.ready.take_if(|done| done.due <= frame) else {
            return;
        };
        rt.change.job = None;
        let Made::Change(changed) = done.made else {
            return;
        };
        match changed.and_then(|changed| self.use_changed(changed, ctx)) {
            Ok(()) if self.runtime.change.is_new => {}
            Ok(()) => self.runtime.change.wanted = None,
            // The next heights that are set bring these with them, too.
            Err(e) => {
                self.runtime.change.again = Some(frame + WAIT);
                self.runtime
                    .warn(format!("the ground stays as it was: {e}"));
            }
        }
    }

    /// Changes nothing if one of the meshes gets no place.
    fn use_changed(&mut self, changed: Changed, ctx: &mut StreamingCtx<'_>) -> Result<(), String> {
        crate::profile_function!();
        let world = self.world.as_mut().expect("active");
        let rt = &mut self.runtime;
        let Changed {
            ground,
            difference,
            mut pieces,
        } = changed;
        let is_other = |piece: &Piece| ground.is_other(&world.ground, &difference, *piece);

        let late = std::mem::take(&mut rt.change.late);
        let late = late.into_iter().map(Piece::Cell);
        for piece in late.filter(|it| rt.sectors.has_mesh(*it) && is_other(it)) {
            pieces.retain(|other| other.piece != piece);
            let mesh = StagedPiece::new(&ground, piece, self.whole_ground, ctx.geometry)?;
            pieces.push(mesh);
        }
        // Some may be gone since.
        pieces.retain(|it| rt.sectors.has_mesh(it.piece));
        let placed = pieces.into_iter().map(|it| {
            let mesh = it.mesh.place(ctx.geometry).map_err(|e| e.to_string())?;
            Ok((it.piece, mesh, it.bounds, it.error))
        });
        let placed: Vec<_> = placed.collect::<Result<_, String>>()?;

        for (piece, mesh, bounds, error) in placed {
            // It keeps its slot, so for the next frame nothing moved, and what is known of the
            // last one still counts.
            ctx.meshes.replace(&world.ground_path(piece), vec![mesh]);
            if let Piece::Sector(at) = piece {
                let bounds = piece.placed(bounds, self.offset);
                rt.sectors.set_measured(at, bounds, error);
            }
        }
        // They would come from the ground of before.
        let asked = rt.sectors.asked_cells();
        let old: Vec<_> = asked.filter(|at| is_other(&Piece::Cell(*at))).collect();
        old.into_iter().for_each(|at| rt.sectors.ask_again(at));
        world.ground = ground;
        Ok(())
    }

    /// Whatever draws the ground is gone, so that it can have its new heights at once.
    pub(super) fn end_change(&mut self) {
        let change = std::mem::take(&mut self.runtime.change);
        if let (Some(world), Some(heights)) = (&mut self.world, change.wanted) {
            world.ground = Arc::new(world.ground.with(heights));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::ground::rough_height;
    use super::super::sectors::StreamedGround;
    use super::super::streamer::tests::world;
    use super::*;
    use crate::engine::camera::Camera3D;
    use crate::engine::collision::world::CollisionWorld;
    use crate::engine::rendering::common::gpu_context::GpuContext;
    use crate::engine::rendering::rendering_3d::{cull_views, MeshManager};
    use game_shared::brush::Brush;
    use game_shared::sculpt::{Sculpt, Stroke, Tool};
    use game_shared::terrain::Sector;
    use glam::Vec3;
    use std::collections::BTreeMap;

    /// A world of two sectors by two, that a camera looks at.
    struct View {
        gpu: Arc<GpuContext>,
        streamer: WorldStreamer,
        world: hecs::World,
        meshes: MeshManager,
        collision: CollisionWorld,
    }

    impl View {
        fn new(gpu: &Arc<GpuContext>, heights: Terrain) -> Self {
            let mut loaded = world(8);
            loaded.cooked_chunks.clear();
            loaded.ground = Arc::new(Ground::new(heights));
            let mut streamer = WorldStreamer::default();
            (streamer.world, streamer.synchronous) = (Some(loaded), true);
            Self {
                gpu: gpu.clone(),
                streamer,
                world: hecs::World::new(),
                meshes: MeshManager::default(),
                collision: CollisionWorld::new(),
            }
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

        fn tick(&mut self, place: Vec3) {
            let clip = Camera3D::new(480.0, 270.0).view().clip_from_relative();
            let views = cull_views(clip, 270.0, place, None);
            self.with(|streamer, ctx| streamer.update_streaming(place, &views, ctx));
        }

        fn heights(&self) -> &Terrain {
            self.streamer.world().expect("a world").ground.heights()
        }

        /// All that the GPU has of the ground, and where the streamer believes that it is.
        fn uploaded(&self) -> BTreeMap<String, String> {
            self.gpu.geometry.upload_all();
            let world = self.streamer.world().expect("a world");
            let pieces = self.streamer.runtime.sectors.with_mesh().map(|piece| {
                let slot = self.meshes.first_index_for_path(&world.ground_path(piece));
                let mesh = self.meshes.get(slot.expect("a mesh")).expect("a mesh");
                let bytes = self.gpu.geometry.read_back(&mesh.geometry);
                let bounds = (mesh.aabb_min, mesh.aabb_max, mesh.center, mesh.radius);
                let levels = (mesh.geometry.level_ends(), mesh.geometry.detail());
                let known = match piece {
                    Piece::Sector(at) => self.streamer.runtime.sectors.measured(at),
                    Piece::Cell(_) => None,
                };
                let all = format!("{bytes:?} {bounds:?} {levels:?} {known:?}");
                (piece.to_string(), all)
            });
            pieces.collect()
        }

        fn assert_is_as_loaded(&mut self, heights: &Terrain) {
            assert!(self.heights() == heights);
            let mut fresh = View::new(&self.gpu, heights.clone());
            fresh.tick(HOME);
            let (is, wanted) = (self.uploaded(), fresh.uploaded());
            assert!(is.keys().eq(wanted.keys()));
            assert_eq!(is.len(), 4 + 64);
            for (piece, wanted) in wanted {
                assert!(is[&piece] == wanted, "{piece} is another");
            }
            fresh.with(|streamer, ctx| streamer.flush(ctx));
        }
    }

    /// All sectors are near.
    const HOME: Vec3 = Vec3::new(32.0, 32.0, 10.0);

    fn rough() -> Terrain {
        let mut terrain = Terrain::default();
        for at in [(-1, -1), (0, -1), (-1, 0), (0, 0)].map(IVec2::from) {
            let height = |x, y| rough_height(at * 128 + IVec2::new(x, y));
            terrain.insert(at, Sector::new("", height));
        }
        terrain
    }

    /// With the brush down once at each of these places in centimetres.
    fn raised(ground: &Terrain, places: &[(i32, i32)]) -> Terrain {
        let brush = Brush {
            radius: 1_500,
            falloff: 0.5,
        };
        let sculpt = Sculpt {
            tool: Tool::Raise,
            brush,
            strength: 1.0,
        };
        let mut new = ground.clone();
        let mut stroke = Stroke::new(sculpt, ground);
        for place in places {
            stroke.press(&mut new, (*place).into());
        }
        new
    }

    /// In the middle of a cell, over the edge of two, and over the corner of four sectors.
    const PLACES: [(i32, i32); 3] = [(9_600, 9_600), (-6_400, 3_000), (100, -200)];

    #[test]
    fn after_a_stroke_the_gpu_has_what_it_would_have_of_these_heights() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let before = rough();
        let mut view = View::new(&gpu, before.clone());
        view.tick(HOME);
        let slots = |view: &View| {
            let world = view.streamer.world().expect("a world");
            let pieces = view.streamer.runtime.sectors.with_mesh();
            let slot = |piece| view.meshes.first_index_for_path(&world.ground_path(piece));
            pieces.map(slot).collect::<Vec<_>>()
        };
        let slots_before = slots(&view);
        let shown: Vec<_> = view
            .world
            .query::<&StreamedGround>()
            .iter()
            .map(|it| it.0)
            .collect();
        for place in PLACES {
            let after = raised(&before, &[place]);
            for heights in [&after, &before] {
                view.streamer.set_heights(heights.clone());
                view.tick(HOME);
                assert!(!view.streamer.is_loading());
                view.assert_is_as_loaded(heights);
            }
        }
        assert!(
            shown.iter().all(|it| view.world.contains(*it)),
            "the same entities"
        );
        assert_eq!(slots(&view), slots_before);
        view.with(|streamer, ctx| streamer.flush(ctx));
        assert_eq!((view.meshes.mesh_count(), view.world.len()), (0, 0));
    }

    /// The heights of a scene that nobody has saved, when its tab comes to the front again.
    #[test]
    fn a_world_that_nobody_has_seen_yet_has_other_heights_at_once() {
        let after = raised(&rough(), &PLACES);
        let mut loaded = world(8);
        loaded.ground = Arc::new(Ground::new(rough()));
        let mut streamer = WorldStreamer::default();
        streamer.set_heights(after.clone());
        assert!(streamer.heights().is_none(), "there is no world");
        streamer.world = Some(loaded);
        streamer.set_heights(after.clone());
        let ground = &streamer.world.as_ref().expect("a world").ground;
        assert_eq!(ground.heights(), &after);
        assert!(!streamer.is_loading());
    }

    /// While the world loads, and with others before the first are drawn.
    #[test]
    fn cells_that_come_while_the_ground_changes_are_of_the_new_ground() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let mut heights = rough();
        let mut view = View::new(&gpu, heights.clone());
        view.streamer.synchronous = false;
        view.streamer.config.max_in_flight = 4;
        for i in 0..40 {
            view.tick(HOME);
            heights = raised(&heights, &[PLACES[i % 3]]);
            view.streamer.set_heights(heights.clone());
            assert!(view.streamer.is_loading());
        }
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while view.streamer.is_loading() {
            assert!(std::time::Instant::now() < end, "it does not end");
            view.tick(HOME);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        view.assert_is_as_loaded(&heights);
        view.with(|streamer, ctx| streamer.flush(ctx));
    }

    /// The camera comes near while a change is under way, which ends before the cells come.
    #[test]
    fn cells_that_were_asked_of_the_ground_of_before_are_asked_again() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let after = raised(&rough(), &PLACES);
        for frames in 1..=4 {
            let mut view = View::new(&gpu, rough());
            view.tick(HOME + Vec3::X * 1_000.0);
            assert_eq!(view.streamer.shown_cells().count(), 0);
            view.streamer.slow = 4;
            view.streamer.set_heights(after.clone());
            (0..frames).for_each(|_| view.tick(HOME + Vec3::X * 1_000.0));
            (0..20).for_each(|_| view.tick(HOME));
            assert!(!view.streamer.is_loading());
            view.assert_is_as_loaded(&after);
            view.with(|streamer, ctx| streamer.flush(ctx));
        }
    }

    #[test]
    fn the_world_goes_on_loading_beside_a_brush_that_never_stops() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let mut heights = rough();
        let mut view = View::new(&gpu, heights.clone());
        view.streamer.synchronous = false;
        view.streamer.config.max_in_flight = 1;
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        // The sector of the brush may have to wait, and those beside it for its skirts.
        let far = |view: &View| {
            let cells = view.streamer.shown_cells();
            cells.filter(|at| at.x < 0 && at.y < 0).count()
        };
        while far(&view) < 16 {
            assert!(std::time::Instant::now() < end, "it does not load");
            heights = raised(&heights, &[(20_000, 20_000)]);
            view.streamer.set_heights(heights.clone());
            view.tick(HOME);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        view.with(|streamer, ctx| streamer.flush(ctx));
    }

    #[test]
    fn a_world_that_is_taken_down_keeps_its_new_heights() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let heights = raised(&rough(), &PLACES);
        for ticks in 0..2 {
            let mut view = View::new(&gpu, rough());
            view.tick(HOME);
            view.streamer.synchronous = false;
            view.streamer.set_heights(heights.clone());
            (0..ticks).for_each(|_| view.tick(HOME));
            view.with(|streamer, ctx| streamer.flush(ctx));
            assert!(*view.heights() == heights);
            view.streamer.synchronous = true;
            view.tick(HOME);
            view.assert_is_as_loaded(&heights);
            view.with(|streamer, ctx| streamer.flush(ctx));
        }
    }

    #[test]
    fn a_change_that_fails_comes_with_the_next() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let mut view = View::new(&gpu, rough());
        view.tick(HOME);
        let first = raised(&rough(), &PLACES[..1]);
        view.streamer.runtime.change = Change {
            wanted: Some(first.clone()),
            job: Some(7),
            ready: Some(Done {
                id: 7,
                due: 0,
                coord: IVec2::ZERO,
                made: Made::Change(Err("no memory".into())),
            }),
            ..Default::default()
        };
        view.tick(HOME);
        assert!(!view.streamer.is_loading());
        assert_eq!(view.streamer.recent_warnings().count(), 1);
        view.assert_is_as_loaded(&rough());
        // Some time later it is tried again, unless there are others before.
        for frame in 1..=WAIT {
            view.tick(HOME);
            assert_eq!(view.heights() == &first, frame == WAIT, "{frame}");
        }
        let both = raised(&first, &PLACES[1..]);
        view.streamer.set_heights(both.clone());
        view.tick(HOME);
        view.assert_is_as_loaded(&both);
        view.with(|streamer, ctx| streamer.flush(ctx));
    }
}
