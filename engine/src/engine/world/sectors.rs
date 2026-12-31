//! What shows the ground of each sector: its own mesh, which is there as long as the world, or
//! near the camera those of its cells. They take each other's place in one frame, and only once
//! all cells are there: no frame has a hole, or the same ground twice.
//!
//! A cell that fails leaves its sector with its own mesh. It is tried again after the camera was
//! away.

use super::ground::{cells_of, in_parallel, Piece};
use super::lifecycle::StreamingCtx;
use super::near::is_near;
use super::streamer::{LoadedWorld, WorldStreamer};
use crate::engine::ecs::components::{EntityGuid, MeshRenderer, Name, Transform, TransformDirty};
use crate::engine::ecs::hierarchy::NotInScene;
use crate::engine::math::Aabb;
use crate::engine::rendering::rendering_3d::gpu_cull::CullView;
use crate::engine::rendering::rendering_3d::StagedGpuMesh;
use game_shared::terrain::{sector_of, SECTOR_CELLS};
use glam::{IVec2, Vec2, Vec3};
use std::collections::{BTreeMap, HashMap};

/// Marker on the streamed ground's entities, which are [`NotInScene`], too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamedGround(pub Piece);

enum Cell {
    Absent,
    /// With the number of its job.
    Asked(u64),
    /// Asked for, and then its ground changed.
    Outdated,
    /// Its mesh has its place on the GPU, and nothing draws it.
    Loaded,
    Shown(hecs::Entity),
}

struct Sector {
    /// Where it stands, with what its own mesh is off the heights.
    bounds: Aabb,
    error: f32,
    /// Without its own mesh, which the GPU had no room for, it shows its cells wherever it is.
    has_mesh: bool,
    is_near: bool,
    /// One of its cells did, since the camera came near or went away.
    has_failed: bool,
    /// Draws its own mesh, while that shows.
    own: Option<hecs::Entity>,
    /// All of them while it is near, and only those that still have to go when it is not: most
    /// of a world is far away, and every frame walks this.
    cells: BTreeMap<(i32, i32), Cell>,
}

impl Sector {
    fn squared_distance(&self, from: Vec3) -> f32 {
        from.distance_squared(from.clamp(self.bounds.min, self.bounds.max))
    }

    fn wants_cells(&self) -> bool {
        (self.is_near || !self.has_mesh) && !self.has_failed
    }

    fn shows_cells(&self) -> bool {
        self.cells.values().any(|it| matches!(it, Cell::Shown(_)))
    }

    /// Whether it is time that the other takes its place.
    fn is_to_switch(&self) -> bool {
        let mut cells = self.cells.values();
        match self.wants_cells() {
            true => cells.all(|it| matches!(it, Cell::Loaded)),
            false => self.shows_cells(),
        }
    }
}

/// What to ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wanted {
    Cell(IVec2),
    /// The small ones of this sector.
    Props(IVec2),
    /// The finest weights of what this sector is painted with.
    Paint(IVec2),
}

/// In a sector.
const CELLS: usize = (SECTOR_CELLS * SECTOR_CELLS) as usize;

fn key(at: IVec2) -> (i32, i32) {
    (at.y, at.x)
}

fn place((y, x): (i32, i32)) -> IVec2 {
    IVec2::new(x, y)
}

/// All that the world has, row by row, and so are their cells.
#[derive(Default)]
pub(super) struct Sectors {
    all: BTreeMap<(i32, i32), Sector>,
    guids: HashMap<uuid::Uuid, hecs::Entity>,
}

impl Sectors {
    fn cells(&self) -> impl Iterator<Item = (IVec2, &Cell)> {
        let cells = self.all.values().flat_map(|sector| &sector.cells);
        cells.map(|(at, cell)| (place(*at), cell))
    }

    fn cell(&mut self, at: IVec2) -> Option<&mut Cell> {
        let sector = self.all.get_mut(&key(sector_of(at)))?;
        sector.cells.get_mut(&key(at))
    }

    /// Finds out which of them are near, and forgets what was asked for the others.
    pub(super) fn look_around(&mut self, views: &[CullView], all_are_near: bool) {
        for (at, sector) in &mut self.all {
            let was_near = sector.is_near;
            sector.is_near = all_are_near || is_near(&sector.bounds, sector.error, was_near, views);
            sector.has_failed &= sector.is_near == was_near;
            if !sector.wants_cells() {
                sector
                    .cells
                    .retain(|_, it| matches!(it, Cell::Loaded | Cell::Shown(_)));
            } else if sector.cells.len() < CELLS {
                for cell in cells_of(place(*at)) {
                    sector.cells.entry(key(cell)).or_insert(Cell::Absent);
                }
            }
        }
    }

    /// Each sector and how far away it is, squared.
    pub(super) fn distances(&self, camera: Vec3) -> impl Iterator<Item = (IVec2, f32)> + '_ {
        let all = self.all.iter();
        all.map(move |(at, sector)| (place(*at), sector.squared_distance(camera)))
    }

    /// What to ask for, the nearest sector first, and of each its cells before what else it
    /// `lacks` near the camera. The outdated cells come last: a brush that never stops would
    /// take the place of all others.
    pub(super) fn wanted(
        &self,
        camera: Vec3,
        lacks: impl Fn(IVec2) -> [Option<Wanted>; 2],
    ) -> Vec<Wanted> {
        let all = self.all.iter().map(|(at, sector)| (place(*at), sector));
        let mut sectors: Vec<_> = all
            .filter_map(|(at, sector)| {
                let wants_cells = sector.wants_cells() && !sector.shows_cells();
                let others = if sector.is_near { lacks(at) } else { [None; 2] };
                let distance = sector.squared_distance(camera);
                let wants_any = wants_cells || others != [None; 2];
                wants_any.then_some((distance, sector, wants_cells, others))
            })
            .collect();
        sectors.sort_by(|(a, ..), (b, ..)| a.total_cmp(b));
        let (mut wanted, mut outdated) = (Vec::new(), Vec::new());
        for (_, sector, wants_cells, others) in sectors {
            for (at, cell) in sector.cells.iter().filter(|_| wants_cells) {
                match cell {
                    Cell::Absent => wanted.push(Wanted::Cell(place(*at))),
                    Cell::Outdated => outdated.push(Wanted::Cell(place(*at))),
                    Cell::Asked(_) | Cell::Loaded | Cell::Shown(_) => {}
                }
            }
            wanted.extend(others.into_iter().flatten());
        }
        wanted.append(&mut outdated);
        wanted
    }

    pub(super) fn is_near(&self, at: IVec2) -> bool {
        self.all.get(&key(at)).is_some_and(|it| it.is_near)
    }

    pub(super) fn asked(&mut self, at: IVec2, id: u64) {
        if let Some(cell) = self.cell(at) {
            *cell = Cell::Asked(id);
        }
    }

    /// Whether this job is still wanted.
    pub(super) fn is_asked(&self, at: IVec2, id: u64) -> bool {
        let sector = self.all.get(&key(sector_of(at)));
        let cell = sector.and_then(|sector| sector.cells.get(&key(at)));
        matches!(cell, Some(Cell::Asked(asked)) if *asked == id)
    }

    /// How many are near and do not show their cells yet, without those that cannot, or lack
    /// what else belongs to them.
    pub(super) fn waiting(&self, lacks: impl Fn(IVec2) -> bool) -> usize {
        let waits = self.all.iter().filter(|(at, it)| {
            it.wants_cells() && !it.shows_cells() || it.is_near && lacks(place(**at))
        });
        waits.count()
    }

    pub(super) fn to_switch(&self) -> impl Iterator<Item = IVec2> + '_ {
        let sectors = self.all.iter().filter(|(_, it)| it.is_to_switch());
        sectors.map(|(at, _)| place(*at))
    }

    pub(super) fn is_to_switch(&self, at: IVec2) -> bool {
        self.all.get(&key(at)).is_some_and(Sector::is_to_switch)
    }

    /// The cells that nobody needs any more, once their sectors show themselves.
    pub(super) fn to_unload(&self) -> impl Iterator<Item = IVec2> + '_ {
        let sectors = self.all.values().filter(|it| !it.wants_cells());
        let cells = sectors.flat_map(|it| &it.cells);
        let there = cells.filter(|(_, it)| matches!(it, Cell::Loaded | Cell::Shown(_)));
        there.map(|(at, _)| place(*at))
    }

    /// The pieces whose meshes have a place on the GPU, whether something shows them or not.
    pub(super) fn with_mesh(&self) -> impl Iterator<Item = Piece> + '_ {
        let own = self.all.iter().filter(|(_, sector)| sector.has_mesh);
        let own = own.map(|(at, _)| Piece::Sector(place(*at)));
        let cells = self.cells();
        let there = cells.filter(|(_, cell)| matches!(cell, Cell::Loaded | Cell::Shown(_)));
        own.chain(there.map(|(at, _)| Piece::Cell(at)))
    }

    pub(super) fn has_mesh(&self, piece: Piece) -> bool {
        match piece {
            Piece::Sector(at) => self.all.get(&key(at)).is_some_and(|it| it.has_mesh),
            Piece::Cell(at) => {
                let sector = self.all.get(&key(sector_of(at)));
                let cell = sector.and_then(|sector| sector.cells.get(&key(at)));
                matches!(cell, Some(Cell::Loaded | Cell::Shown(_)))
            }
        }
    }

    pub(super) fn set_measured(&mut self, at: IVec2, bounds: Aabb, error: f32) {
        if let Some(sector) = self.all.get_mut(&key(at)) {
            (sector.bounds, sector.error) = (bounds, error);
        }
    }

    #[cfg(test)]
    pub(super) fn measured(&self, at: IVec2) -> Option<(Aabb, f32)> {
        let sector = self.all.get(&key(at))?;
        Some((sector.bounds, sector.error))
    }

    pub(super) fn asked_cells(&self) -> impl Iterator<Item = IVec2> + '_ {
        let asked = self.cells().filter(|(_, it)| matches!(it, Cell::Asked(_)));
        asked.map(|(at, _)| at)
    }

    /// What its job makes is not wanted any more.
    pub(super) fn ask_again(&mut self, at: IVec2) {
        if let Some(cell @ Cell::Asked(_)) = self.cell(at) {
            *cell = Cell::Outdated;
        }
    }

    pub(super) fn failed(&mut self, cell: IVec2) {
        if let Some(sector) = self.all.get_mut(&key(sector_of(cell))) {
            sector.has_failed = true;
        }
        if let Some(cell) = self.cell(cell) {
            *cell = Cell::Absent;
        }
    }
}

impl WorldStreamer {
    /// Those that show their ground, not those of sectors that do it for them.
    pub fn shown_cells(&self) -> impl Iterator<Item = IVec2> + '_ {
        let cells = self.runtime.sectors.cells();
        let shown = cells.filter(|(_, cell)| matches!(cell, Cell::Shown(_)));
        shown.map(|(at, _)| at)
    }

    /// The entity of a cell that shows its ground, by its GUID in the manifest (M4 scope;
    /// the engine-wide registry is M5).
    pub fn entity_for_guid(&self, guid: uuid::Uuid) -> Option<hecs::Entity> {
        self.runtime.sectors.guids.get(&guid).copied()
    }

    /// In the first frame of a world: the meshes of all sectors, which stay until it goes.
    pub(super) fn show_sectors(&mut self, ctx: &mut StreamingCtx<'_>) {
        crate::profile_function!();
        let world = self.world.as_ref().expect("active");
        let ground = &world.ground;
        let sectors: Vec<IVec2> = ground.heights().sectors().map(|(at, _)| at).collect();
        let made = in_parallel(&sectors, |at| {
            let mesh = ground.mesh(Piece::Sector(*at)).ok_or("no heights")?;
            let staged = StagedGpuMesh::of_ground(&mesh, ctx.geometry);
            Ok::<_, &str>((
                staged.map_err(|e| e.to_string()),
                mesh.bounds,
                mesh.errors[0],
            ))
        });
        let mut warnings = Vec::new();
        for (at, made) in sectors.into_iter().zip(made) {
            let piece = Piece::Sector(at);
            let (staged, bounds, error) = match made {
                Ok(made) => made,
                Err(e) => {
                    warnings.push(format!("sector {at}: {e}"));
                    continue;
                }
            };
            let placed = staged.and_then(|staged| {
                let path = world.ground_path(piece);
                let mesh = ctx
                    .meshes
                    .acquire_streamed(&path, vec![staged], ctx.geometry);
                mesh.map_err(|e| e.to_string())
            });
            if let Err(e) = &placed {
                warnings.push(format!("sector {at}: GPU upload failed: {e}"));
            }
            let has_mesh = placed.is_ok();
            let sector = Sector {
                bounds: piece.placed(bounds, self.offset),
                error,
                has_mesh,
                is_near: false,
                has_failed: false,
                own: has_mesh.then(|| spawn(ctx.world, world, self.offset, piece)),
                cells: BTreeMap::new(),
            };
            self.runtime.sectors.all.insert(key(at), sector);
        }
        for warning in warnings {
            self.runtime.warn(warning);
        }
    }

    /// The cells of a sector take the place of its own mesh, or the other way round.
    pub(super) fn switch(&mut self, at: IVec2, ctx: &mut StreamingCtx<'_>) {
        let world = self.world.as_ref().expect("active");
        let Sectors { all, guids } = &mut self.runtime.sectors;
        let Some(sector) = all.get_mut(&key(at)) else {
            return;
        };
        if sector.wants_cells() {
            if let Some(own) = sector.own.take() {
                let _ = ctx.world.despawn(own);
            }
            for (at, cell) in &mut sector.cells {
                let at = place(*at);
                let entity = spawn(ctx.world, world, self.offset, Piece::Cell(at));
                *cell = Cell::Shown(entity);
                // `WorldManifest::check` has seen that it is one.
                let guid = world.cell(at).map(|cell| &cell.root_entity_guid);
                if let Some(guid) = guid.and_then(|guid| EntityGuid::from_string(guid)) {
                    guids.insert(guid.0, entity);
                    let _ = ctx.world.insert_one(entity, guid);
                }
            }
        } else {
            for cell in sector.cells.values_mut() {
                if let Cell::Shown(entity) = *cell {
                    if let Ok(guid) = ctx.world.get::<&EntityGuid>(entity) {
                        guids.remove(&guid.0);
                    }
                    let _ = ctx.world.despawn(entity);
                    *cell = Cell::Loaded;
                }
            }
            if sector.has_mesh {
                sector.own = Some(spawn(ctx.world, world, self.offset, Piece::Sector(at)));
            }
        }
    }

    pub(super) fn load_cell(
        &mut self,
        at: IVec2,
        mesh: StagedGpuMesh,
        ctx: &mut StreamingCtx<'_>,
    ) -> Result<(), String> {
        let world = self.world.as_ref().expect("active");
        let path = world.ground_path(Piece::Cell(at));
        ctx.meshes
            .acquire_streamed(&path, vec![mesh], ctx.geometry)
            .map_err(|e| format!("GPU upload failed: {e}"))?;
        if let Some(cell) = self.runtime.sectors.cell(at) {
            *cell = Cell::Loaded;
        }
        self.runtime.change.cell_came(at);
        Ok(())
    }

    /// Of a cell that nothing shows any more.
    pub(super) fn unload_cell(&mut self, at: IVec2, ctx: &mut StreamingCtx<'_>) {
        let world = self.world.as_ref().expect("active");
        if let Some(cell @ Cell::Loaded) = self.runtime.sectors.cell(at) {
            *cell = Cell::Absent;
            // GPU safety: frames in flight hold their own Arc<Subbuffer>
            // clones inside FramePacket; vulkano frees after the last user.
            let path = world.ground_path(Piece::Cell(at));
            ctx.meshes.release_streamed(&path);
        }
    }

    pub(super) fn remove_sectors(&mut self, ctx: &mut StreamingCtx<'_>) {
        let Some(world) = &self.world else {
            return;
        };
        for (at, sector) in std::mem::take(&mut self.runtime.sectors).all {
            let mut remove = |entity: Option<hecs::Entity>, piece: Piece| {
                if let Some(entity) = entity {
                    let _ = ctx.world.despawn(entity);
                }
                ctx.meshes.release_streamed(&world.ground_path(piece));
            };
            for (at, cell) in sector.cells {
                match cell {
                    Cell::Shown(entity) => remove(Some(entity), Piece::Cell(place(at))),
                    Cell::Loaded => remove(None, Piece::Cell(place(at))),
                    Cell::Absent | Cell::Asked(_) | Cell::Outdated => {}
                }
            }
            if sector.has_mesh {
                remove(sector.own, Piece::Sector(place(at)));
            }
        }
    }
}

fn spawn(
    entities: &mut hecs::World,
    world: &LoadedWorld,
    offset: Vec2,
    piece: Piece,
) -> hecs::Entity {
    let sector = match piece {
        Piece::Sector(at) => at,
        Piece::Cell(at) => sector_of(at),
    };
    let sector = world.ground.heights().sector(sector);
    let material = sector.map(|it| it.material().to_string());
    entities.spawn((
        Name::new(piece.to_string()),
        Transform::new((offset + piece.origin()).extend(0.0)),
        MeshRenderer {
            mesh_path: world.ground_path(piece),
            material_paths: material.into_iter().collect(),
            ..Default::default()
        },
        StreamedGround(piece),
        NotInScene,
        // As many can leave in the same frame, and then nothing else tells the
        // transform cache of it.
        TransformDirty,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::camera::Camera3D;
    use crate::engine::rendering::rendering_3d::cull_views;

    /// One at the origin, with flat ground.
    fn one() -> Sectors {
        Sectors {
            all: [((0, 0), sector(0.0))].into(),
            guids: HashMap::new(),
        }
    }

    fn sector(west: f32) -> Sector {
        let from = Vec3::X * west;
        Sector {
            bounds: Aabb::new(from, from + Vec3::new(256.0, 256.0, 1.0)),
            error: 0.0,
            has_mesh: true,
            is_near: false,
            has_failed: false,
            own: None,
            cells: BTreeMap::new(),
        }
    }

    /// The cells to ask for.
    fn wanted(sectors: &Sectors) -> Vec<IVec2> {
        let wanted = sectors.wanted(Vec3::ZERO, |_| [None; 2]);
        let cells = wanted.into_iter().map(|it| match it {
            Wanted::Cell(at) => at,
            it => panic!("the sectors lack nothing else: {it:?}"),
        });
        cells.collect()
    }

    fn look_from(sectors: &mut Sectors, x: f32) {
        let camera = Vec3::new(x, 128.0, 1.0);
        let clip = Camera3D::new(1920.0, 1080.0).view().clip_from_relative();
        sectors.look_around(&cull_views(clip, 1080.0, camera, None), false);
    }

    #[test]
    fn a_cell_that_fails_leaves_the_sector_with_its_own_mesh_until_the_camera_was_away() {
        let mut sectors = one();
        look_from(&mut sectors, 0.0);
        let cells = wanted(&sectors);
        assert_eq!((cells.len(), sectors.waiting(|_| false)), (16, 1));
        for (id, at) in (0..).zip(&cells) {
            sectors.asked(*at, id);
        }
        assert!(wanted(&sectors).is_empty(), "each is asked for once");
        *sectors.cell(cells[0]).expect("one") = Cell::Loaded;
        sectors.failed(cells[1]);
        for _ in 0..3 {
            look_from(&mut sectors, 0.0);
            assert!(wanted(&sectors).is_empty());
            assert_eq!(sectors.waiting(|_| false), 0, "nothing more comes");
            assert!(!sectors.is_asked(cells[2], 2));
            assert!(sectors.to_unload().eq([cells[0]]));
            assert_eq!(sectors.to_switch().count(), 0);
        }
        *sectors.cell(cells[0]).expect("one") = Cell::Absent;
        look_from(&mut sectors, 5_000.0);
        look_from(&mut sectors, 0.0);
        assert_eq!(wanted(&sectors), cells);
    }

    #[test]
    fn the_nearest_sector_is_asked_for_all_that_it_has_before_the_next_one() {
        let mut sectors = one();
        sectors.all.insert((0, -1), sector(-256.0));
        look_from(&mut sectors, 300.0);
        let [near, far] = [IVec2::ZERO, IVec2::NEG_X];
        let all = |at| {
            let cells = cells_of(at).map(Wanted::Cell);
            let others = [Wanted::Props(at), Wanted::Paint(at)];
            cells.chain(others).collect::<Vec<_>>()
        };
        let camera = Vec3::X * 300.0;
        let lacks = |at| [Some(Wanted::Props(at)), Some(Wanted::Paint(at))];
        assert_eq!(
            sectors.wanted(camera, lacks),
            [all(near), all(far)].concat()
        );
        // A brush on its first cell holds up none of the others.
        let first = cells_of(near).next().expect("one");
        sectors.asked(first, 0);
        sectors.ask_again(first);
        let mut last = [all(near), all(far)].concat();
        last.rotate_left(1);
        assert_eq!(sectors.wanted(camera, lacks), last);
        // Its cells have come, and its props have not.
        for cell in sectors
            .all
            .get_mut(&key(near))
            .expect("one")
            .cells
            .values_mut()
        {
            *cell = Cell::Loaded;
        }
        let lacks = |at| [(at == near).then_some(Wanted::Props(at)), None];
        let first = sectors.wanted(camera, lacks)[0];
        assert_eq!(first, Wanted::Props(near));
    }

    #[test]
    fn a_sector_that_is_far_away_has_no_cells_to_walk() {
        let mut sectors = one();
        look_from(&mut sectors, 5_000.0);
        assert_eq!(sectors.cells().count(), 0);
        look_from(&mut sectors, 0.0);
        assert_eq!(sectors.cells().count(), CELLS);
        let cells = wanted(&sectors);
        sectors.asked(cells[0], 0);
        *sectors.cell(cells[1]).expect("one") = Cell::Loaded;
        look_from(&mut sectors, 5_000.0);
        assert!(sectors.cells().map(|(at, _)| at).eq([cells[1]]));
        assert!(sectors.to_unload().eq([cells[1]]));
    }

    #[test]
    fn a_sector_without_its_own_mesh_shows_its_cells_wherever_it_is() {
        let mut sectors = one();
        sectors.all.get_mut(&(0, 0)).expect("one").has_mesh = false;
        for x in [50_000.0, 0.0, 50_000.0] {
            look_from(&mut sectors, x);
            let cells = wanted(&sectors);
            assert_eq!(cells.len(), CELLS);
            // One that fails is not asked for in every frame, but again once the camera comes
            // near or goes away.
            sectors.failed(cells[0]);
            look_from(&mut sectors, x);
            assert!(wanted(&sectors).is_empty());
        }
    }

    #[test]
    fn a_sector_shows_its_cells_once_the_last_has_come() {
        let mut sectors = one();
        look_from(&mut sectors, 0.0);
        for at in cells_of(IVec2::ZERO) {
            assert!(!sectors.is_to_switch(IVec2::ZERO));
            *sectors.cell(at).expect("one") = Cell::Loaded;
        }
        assert!(sectors.to_switch().eq([IVec2::ZERO]));
        // Away and back before they were shown: they are there still.
        look_from(&mut sectors, 5_000.0);
        assert_eq!(sectors.to_switch().count(), 0);
        assert_eq!(sectors.to_unload().count(), 16);
        look_from(&mut sectors, 0.0);
        assert!(sectors.to_switch().eq([IVec2::ZERO]));
        assert_eq!(sectors.to_unload().count(), 0);
    }
}
