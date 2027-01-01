//! M4 acceptance (package 5): streamed-vs-full collision parity, streamed
//! cell GUID stability across load/unload/reload, and the D4 flythrough
//! hitch harness (streaming main-thread budget).
//!
//! The GPU-backed tests create a headless Vulkan device; on hosts without a
//! Vulkan driver they skip with a message instead of failing.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Once, PoisonError, RwLock, RwLockReadGuard};
use std::time::{Duration, Instant};

use game_shared::collision::LoadedChunk;
use game_shared::props::{self, Prop, PropKind, PropList};
use game_shared::terrain::Sector;
use game_shared::world_grid::{self, CHUNK_SIZE};
use game_shared::world_manifest::WorldManifest;
use glam::{IVec2, Mat4, Vec2, Vec3};
use rust_engine::engine::assets::asset_source;
use rust_engine::engine::assets::mesh_import::mesh_binary_bytes;
use rust_engine::engine::assets::model_loader::{LoadedMesh, Model};
use rust_engine::engine::camera::Camera3D;
use rust_engine::engine::collision::CollisionWorld;
use rust_engine::engine::ecs::components::EntityGuid;
use rust_engine::engine::ecs::hierarchy::TransformCache;
use rust_engine::engine::rendering::common::gpu_context::skip_device_test;
use rust_engine::engine::rendering::common::Renderer;
use rust_engine::engine::rendering::rendering_3d::mesh::create_sphere;
use rust_engine::engine::rendering::rendering_3d::{cull_views, GeometryStore, MeshManager};
use rust_engine::engine::world::ground::{cells_of, Ground, Piece};
use rust_engine::engine::world::{
    load_world, Fault, LoadedWorld, Part, StreamedGround, StreamingCtx, WorldStreamer,
};

/// Two sectors each way around the origin, of 4 × 4 cells and 256 m each.
const SCENE: &str = "scenes/greybox.scene";
const CELLS: usize = 64;
/// From here all of them are near.
const HOME: Vec3 = Vec3::new(32.0, 32.0, 10.0);
/// From here only the two on this side, and from the other side the other two.
const EAST: Vec3 = Vec3::new(700.0, 32.0, 10.0);
const WEST: Vec3 = Vec3::new(-700.0, 32.0, 10.0);
const FAR: Vec3 = Vec3::new(2000.0, 2000.0, 10.0);

/// The test that measures time holds it alone: on a small computer the others take the
/// processor away from it.
static BUSY: RwLock<()> = RwLock::new(());

fn init_content() {
    static INIT: Once = Once::new();
    INIT.call_once(|| asset_source::init_filesystem("../content".into()));
}

/// To be kept until the test ends.
fn beside_others() -> RwLockReadGuard<'static, ()> {
    init_content();
    BUSY.read().unwrap_or_else(PoisonError::into_inner)
}

/// `None` without a Vulkan device (`skip_device_test`).
fn headless_renderer() -> Option<Renderer> {
    Renderer::new_headless([64, 48], false)
        .inspect_err(|e| skip_device_test(e))
        .ok()
}

fn headless_geometry() -> Option<Arc<GeometryStore>> {
    Some(headless_renderer()?.gpu.geometry.clone())
}

// ------------------------------------------------------------------ harness

struct Harness {
    streamer: WorldStreamer,
    world: hecs::World,
    meshes: MeshManager,
    collision: CollisionWorld,
    geometry: Arc<GeometryStore>,
}

impl Harness {
    fn new(geometry: Arc<GeometryStore>) -> Self {
        Self::of(SCENE, geometry)
    }

    fn of(scene: &str, geometry: Arc<GeometryStore>) -> Self {
        let mut streamer = WorldStreamer::default();
        let report = streamer.load_for_scene(scene);
        assert!(report.disabled.is_none(), "{:?}", report.disabled);
        let mut collision = CollisionWorld::new();
        collision.begin_streaming(scene);
        Self {
            streamer,
            world: hecs::World::new(),
            meshes: MeshManager::default(),
            collision,
            geometry,
        }
    }

    /// One streaming update; returns the main-thread time in ms. The picture is small enough
    /// that a sector is near for its distance alone, and not for its error.
    fn tick(&mut self, center: Vec3) -> f32 {
        let camera = Camera3D {
            position: center,
            ..Camera3D::new(480.0, 270.0)
        };
        let clip = camera.view().clip_from_relative();
        let start = Instant::now();
        let mut ctx = StreamingCtx {
            world: &mut self.world,
            meshes: &mut self.meshes,
            geometry: &self.geometry,
            collision: &mut self.collision,
        };
        let views = cull_views(clip, 270.0, center, None);
        self.streamer.update_streaming(center, &views, &mut ctx);
        let time = start.elapsed().as_secs_f32() * 1000.0;
        self.check_that_all_is_covered();
        time
    }

    /// Each sector shows its own mesh or all of its cells, and never both, and what is
    /// drawn is on the GPU.
    fn check_that_all_is_covered(&self) {
        let shown: HashSet<Piece> = self.shown().into_iter().map(|(_, piece)| piece).collect();
        let world = self.streamer.world().expect("a world");
        for (at, _) in world.ground.heights().sectors() {
            let cells = cells_of(at).filter(|cell| shown.contains(&Piece::Cell(*cell)));
            let own = shown.contains(&Piece::Sector(at));
            assert_eq!(cells.count(), if own { 0 } else { 16 }, "sector {at}");
        }
        for piece in shown {
            let mesh = self.meshes.first_index_for_path(&world.ground_path(piece));
            assert!(mesh.is_some(), "{piece} has no mesh");
        }
    }

    fn shown(&self) -> Vec<(hecs::Entity, Piece)> {
        let mut query = self.world.query::<&StreamedGround>();
        query.iter().map(|(entity, it)| (entity, it.0)).collect()
    }

    /// Ticks until so many cells show, and nothing is under way.
    fn converge(&mut self, center: Vec3, expected_cells: usize) {
        for _ in 0..4000 {
            self.tick(center);
            if self.cell_count() == expected_cells
                && !self.streamer.is_loading()
                && self.streamer.in_flight_count() == 0
                && self.streamer.ready_queue_depth() == 0
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!(
            "streaming never converged to {expected_cells} cells at {center} (there are {})",
            self.cell_count()
        );
    }

    fn cell_count(&self) -> usize {
        self.streamer.shown_cells().count()
    }

    fn cell_guids(&self) -> HashMap<IVec2, uuid::Uuid> {
        self.world
            .query::<(&StreamedGround, &EntityGuid)>()
            .iter()
            .filter_map(|(_, (ground, guid))| match ground.0 {
                Piece::Cell(at) => Some((at, guid.0)),
                Piece::Sector(_) => None,
            })
            .collect()
    }

    fn flush(&mut self) {
        let mut ctx = StreamingCtx {
            world: &mut self.world,
            meshes: &mut self.meshes,
            geometry: &self.geometry,
            collision: &mut self.collision,
        };
        self.streamer.flush(&mut ctx);
    }
}

// ------------------------------------------------- synchronous (headless)

/// A headless run sets `synchronous`: one update leaves everything near the camera there with
/// nothing pending, so no frame depends on how fast IO was.
#[test]
fn synchronous_streaming_finishes_inside_one_update() {
    let _beside = beside_others();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::new(geometry);
    h.streamer.synchronous = true;
    // All of them, two sectors, and none.
    for (place, cells) in [
        (HOME, CELLS),
        (EAST, 32),
        (FAR, 0),
        (WEST, 32),
        (HOME, CELLS),
    ] {
        h.tick(place);
        assert_eq!(h.cell_count(), cells, "at {place}");
        assert_eq!(h.shown().len(), cells + (CELLS - cells) / 16);
        assert!(!h.streamer.is_loading());
        assert_eq!(h.streamer.in_flight_count(), 0);
        assert_eq!(h.streamer.ready_queue_depth(), 0);
        // A mesh of each sector, and those of the cells that show.
        assert_eq!(h.meshes.mesh_count(), 4 + cells);
        let around = world_grid::chunk_coord(place);
        let has_own_chunk = h.collision.store().contains(around);
        assert_eq!(has_own_chunk, place == HOME, "at {place}");
    }
    h.flush();
    assert_eq!((h.meshes.mesh_count(), h.world.len()), (0, 0));
}

/// `--slow`: what is asked for in a frame comes so many later.
#[test]
fn slow_loads_come_as_many_frames_later() {
    let _beside = beside_others();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::new(geometry);
    h.streamer.synchronous = true;
    h.streamer.slow = 2;
    let counts = [(); 4].map(|()| {
        h.tick(HOME);
        let chunks = h.streamer.resident_chunk_count();
        (h.streamer.waiting_sectors(), h.cell_count(), chunks > 0)
    });
    let waits = (4, 0, false);
    assert_eq!(counts, [waits, waits, (0, CELLS, true), (0, CELLS, true)]);
    h.flush();
}

/// Where a piece is drawn comes from the transform cache, which has to hear of one that
/// comes in the frame in which another leaves.
#[test]
fn moved_ground_stays_moved_while_the_camera_flies() {
    let _beside = beside_others();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::new(geometry);
    h.streamer.synchronous = true;
    h.streamer.offset = Vec2::splat(16_000.0);
    let offset = h.streamer.offset.extend(0.0);
    let mut cache = TransformCache::new();
    let mut before = HashSet::new();
    for place in [WEST, EAST, WEST] {
        h.tick(offset + place);
        let shown: HashSet<Piece> = h.shown().into_iter().map(|(_, it)| it).collect();
        assert_eq!(shown.len(), 32 + 2);
        assert_ne!(shown, before, "as many must come as leave");
        before = shown;
        cache.propagate(&mut h.world);
        for (entity, piece) in h.shown() {
            let place = cache.get_world(entity).w_axis.truncate();
            assert_eq!(place, offset + piece.origin().extend(0.0), "{piece}");
        }
    }
    h.flush();
}

/// The camera left before there was time to use what had been loaded for it.
#[test]
fn what_was_loaded_for_a_place_left_behind_is_not_used() {
    let _beside = beside_others();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::new(geometry);
    // One thing for each frame.
    h.streamer.config.budget_ms = 0.0;
    // Without collision, so that all that waits is a cell.
    let mut new = load_world(SCENE).0.expect("a streamed world");
    new.cooked_chunks.clear();
    let mut ctx = StreamingCtx {
        world: &mut h.world,
        meshes: &mut h.meshes,
        geometry: &h.geometry,
        collision: &mut h.collision,
    };
    assert!(h.streamer.replace_chunks(new, &mut ctx));
    // Longer each time, so that several come between two frames, however slow that is.
    let mut pause = Duration::from_millis(1);
    h.tick(WEST);
    while h.streamer.ready_queue_depth() == 0 {
        assert!(pause < Duration::from_secs(10), "nothing waits");
        std::thread::sleep(pause);
        pause *= 2;
        h.tick(WEST);
    }
    let of_the_west = |h: &Harness| -> usize {
        let world = h.streamer.world().expect("a world");
        let cells = [IVec2::new(-1, -1), IVec2::new(-1, 0)];
        let cells = cells.into_iter().flat_map(cells_of);
        let paths = cells.map(|cell| world.ground_path(Piece::Cell(cell)));
        paths
            .filter(|path| h.meshes.first_index_for_path(path).is_some())
            .count()
    };
    let mut there = of_the_west(&h);
    assert!(there < 32);
    for _ in 0..200 {
        h.tick(EAST);
        let now = of_the_west(&h);
        assert!(now <= there, "a cell came after the camera had left");
        there = now;
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(there, 0, "they are gone");
    h.flush();
}

/// A camera that goes back and forth would otherwise leave more and more work behind it, and
/// what it needs would wait for that.
#[test]
fn work_for_a_place_left_behind_counts_until_it_is_done() {
    let _beside = beside_others();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::new(geometry);
    h.streamer.config.max_in_flight = 3;
    let mut most = 0;
    for i in 0..200 {
        h.tick(if i % 2 == 0 { WEST } else { EAST });
        most = most.max(h.streamer.in_flight_count());
    }
    assert_eq!(most, 3);
    h.flush();
}

/// The scene was cooked again. What is drawn stays, and so do the chunks that are the same.
#[test]
fn a_world_that_is_cooked_again_keeps_its_cells() {
    let _beside = beside_others();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::new(geometry);
    h.streamer.synchronous = true;
    h.tick(HOME);
    let (cells, chunks) = (h.cell_guids(), h.streamer.resident_chunk_count());
    let (entity, _) = h.shown()[0];
    let replace = |h: &mut Harness, change: &dyn Fn(&mut LoadedWorld)| {
        let mut new = load_world(SCENE).0.expect("a streamed world");
        change(&mut new);
        let mut ctx = StreamingCtx {
            world: &mut h.world,
            meshes: &mut h.meshes,
            geometry: &h.geometry,
            collision: &mut h.collision,
        };
        h.streamer.replace_chunks(new, &mut ctx)
    };

    // One is gone and one is another, whose file is not there yet.
    let changed = replace(&mut h, &|new| {
        new.cooked_chunks.remove(&IVec2::ZERO);
        new.cooked_chunks.insert(IVec2::ONE, 1);
    });
    assert!(changed);
    assert_eq!(h.streamer.resident_chunk_count(), chunks - 2);
    h.tick(HOME);
    assert_eq!(h.streamer.resident_chunk_count(), chunks - 2);
    // Now its file is there.
    assert!(replace(&mut h, &|_| {}));
    h.tick(HOME);
    assert_eq!(h.streamer.resident_chunk_count(), chunks);
    assert_eq!(h.cell_guids(), cells);
    assert!(h.world.contains(entity), "the cells were loaded again");

    let zone = |new: &mut LoadedWorld| new.manifest.cells[0].zone_id += 1;
    assert!(!replace(&mut h, &zone), "its zones are others");
    let with = |material: Option<&str>| {
        let material = material.map(str::to_string);
        move |new: &mut LoadedWorld| {
            let mut terrain = new.ground.heights().clone();
            let old = terrain.sector(IVec2::ZERO).expect("one").material();
            let flat = Sector::new(material.as_deref().unwrap_or(old), |_, _| 0.0);
            terrain.insert(IVec2::ZERO, flat);
            new.ground = Arc::new(Ground::new(terrain));
        }
    };
    assert!(!replace(&mut h, &with(Some("b"))), "it looks different");
    // Somebody may have edited it, and says what it is to be.
    let before = h.streamer.heights().cloned();
    assert!(replace(&mut h, &with(None)));
    assert_eq!(h.streamer.heights().cloned(), before);
    h.flush();
}

/// Between two requests nothing is pending, and the world is not there yet.
#[test]
fn a_world_loads_until_its_last_cell_is_there() {
    let _beside = beside_others();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::new(geometry);
    h.streamer.config.max_in_flight = 1;
    let deadline = Instant::now() + Duration::from_secs(20);
    h.tick(HOME);
    while h.streamer.is_loading() {
        assert!(Instant::now() < deadline, "it did not load");
        std::thread::sleep(Duration::from_millis(1));
        h.tick(HOME);
    }
    assert_eq!(h.cell_count(), CELLS);
    h.flush();
}

// ---------------------------------------------------------------- props

type Files = std::collections::BTreeMap<String, Vec<u8>>;

/// Greybox once more, with 3 large props, and 100, 101, 102 and 103 small ones in its sectors.
/// Gives its scene. `change` can take away what it needs.
fn with_props(name: &str, change: impl FnOnce(&mut WorldManifest, &mut Files)) -> String {
    let mut manifest: WorldManifest =
        asset_source::read_content("world/greybox.world.ron").expect("greybox");
    let scene = format!("scenes/{name}.scene");
    manifest.scene = scene.clone();
    manifest.prop_kinds = vec![PropKind {
        mesh: format!("{name}/ball.mesh"),
        material: "none.material".into(),
        collision: None,
    }];
    let mut files = Files::new();
    let mut list = |file: String, count: u32| {
        let prop = |i: u32| Prop {
            kind: 0,
            place: Vec3::new(i as f32, 0.0, 0.0),
            size: 1.0,
            heading: Vec2::X,
        };
        let props: Vec<Prop> = (0..count).map(prop).collect();
        let path = format!("{name}/{file}");
        files.insert(file, props::to_bytes(&props));
        let counts = vec![count];
        Some(PropList { path, counts })
    };
    manifest.large_props = list("large.props".into(), 3);
    for (i, sector) in manifest.sectors.iter_mut().enumerate() {
        sector.props = list(format!("{i}.props"), 100 + i as u32);
    }
    let (vertices, indices) = create_sphere(8, 4);
    let mut model = Model::new("ball".into());
    model.meshes.push(LoadedMesh {
        vertices,
        indices,
        center: Vec3::ZERO,
        radius: 1.0,
        aabb_min: Vec3::NEG_ONE,
        aabb_max: Vec3::ONE,
        material_index: None,
        skinning: None,
        levels: None,
    });
    files.insert("ball.mesh".into(), mesh_binary_bytes(&model));
    change(&mut manifest, &mut files);
    asset_source::use_made(name, Arc::new(files));
    let text = ron::to_string(&manifest).expect("a manifest");
    // Nobody else has a folder in memory for the worlds.
    static WORLDS: std::sync::Mutex<Files> = std::sync::Mutex::new(Files::new());
    let mut worlds = WORLDS.lock().unwrap_or_else(PoisonError::into_inner);
    worlds.insert(format!("{name}.world.ron"), text.into_bytes());
    asset_source::use_made("world", Arc::new(worlds.clone()));
    scene
}

#[test]
fn small_props_come_and_go_with_their_sector_and_large_ones_stay() {
    let _beside = beside_others();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::of(&with_props("props_near", |_, _| ()), geometry);
    h.streamer.synchronous = true;
    let coords = |h: &Harness| -> Vec<IVec2> {
        let sectors = &h.streamer.world().expect("a world").manifest.sectors;
        sectors.iter().map(|it| it.coord.into()).collect()
    };
    let of = |h: &Harness, x: i32| -> u32 {
        let all = coords(h).into_iter().zip(100..);
        all.filter(|(at, _)| at.x == x)
            .map(|(_, count)| count)
            .sum()
    };
    let (west, east) = (of(&h, -1), of(&h, 0));
    assert_eq!(west + east, 100 + 101 + 102 + 103);
    for (place, small) in [
        (FAR, 0),
        (EAST, east),
        (WEST, west),
        (HOME, west + east),
        (FAR, 0),
        (HOME, west + east),
    ] {
        h.tick(place);
        assert_eq!(h.streamer.shown_props(), 3 + small, "at {place}");
        assert!(!h.streamer.is_loading());
    }
    assert_eq!(h.meshes.mesh_count(), 4 + CELLS + 1);
    // Play and Stop do this, and so does another tab.
    h.flush();
    assert_eq!((h.meshes.mesh_count(), h.streamer.shown_props()), (0, 0));
    h.tick(EAST);
    assert_eq!(h.streamer.shown_props(), 3 + east);
    h.flush();
}

#[test]
fn a_sector_whose_props_are_gone_shows_its_ground() {
    let _beside = beside_others();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let scene = with_props("props_gone", |_, files| drop(files.remove("1.props")));
    let mut h = Harness::of(&scene, geometry);
    h.converge(HOME, CELLS);
    assert_eq!(h.streamer.shown_props(), 3 + 100 + 102 + 103);
    let warnings: Vec<&str> = h.streamer.recent_warnings().collect();
    assert!(matches!(warnings[..], [one] if one.contains("props_gone/1.props")));
    // It is tried again once the camera was away, and not before.
    h.tick(HOME);
    assert_eq!(h.streamer.recent_warnings().count(), 1);
    h.converge(FAR, 0);
    h.converge(HOME, CELLS);
    assert_eq!(h.streamer.recent_warnings().count(), 2);
    h.flush();
}

/// What stays as long as the world is loaded once, even if there is no ground.
#[test]
fn a_world_without_its_heights_loads_its_props_once() {
    let _beside = beside_others();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let scene = with_props("props_bare", |manifest, _| {
        for (i, sector) in manifest.sectors.iter_mut().enumerate() {
            sector.heights = format!("props_bare/none_{i}.heights");
        }
    });
    let mut h = Harness::of(&scene, geometry);
    h.streamer.synchronous = true;
    for _ in 0..2 {
        for _ in 0..3 {
            h.tick(HOME);
            assert_eq!((h.streamer.shown_props(), h.meshes.mesh_count()), (3, 1));
        }
        h.flush();
        assert_eq!(h.meshes.mesh_count(), 0);
        assert_eq!(h.meshes.paths().count(), 0);
    }
}

/// The camera goes to and fro, and never stays for the ground of the sectors that it leaves
/// again. The one that is always near has its props all the same.
#[test]
fn ground_that_never_ends_does_not_keep_props_from_coming() {
    let _beside = beside_others();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::of(&with_props("props_wait", |_, _| ()), geometry);
    h.streamer.config.max_in_flight = 1;
    let sectors = &h.streamer.world().expect("a world").manifest.sectors;
    let always = sectors.iter().position(|it| it.coord == [0, 0]);
    let always = 100 + always.expect("one") as u32;
    let north = Vec3::new(EAST.y, EAST.x, EAST.z);
    for round in 0.. {
        assert!(round < 2000, "its props never came");
        h.tick(if round % 2 == 0 { EAST } else { north });
        if h.streamer.shown_props() == 3 + always {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    h.flush();
}

/// What `--late` and the flight tell of, by what a frame draws.
#[test]
fn a_frame_lacks_the_props_that_it_does_not_draw_with_all_their_textures() {
    use rust_engine::engine::rendering::rendering_3d::{DeferredRenderer, MaterialStore};
    let _beside = beside_others();
    let Some(renderer) = headless_renderer() else {
        return;
    };
    let gpu = &renderer.gpu;
    let deferred = DeferredRenderer::new(
        gpu.device.clone(),
        gpu.queue.clone(),
        gpu.memory_allocator.clone(),
        gpu.command_buffer_allocator.clone(),
        gpu.descriptor_set_allocator.clone(),
        64,
        48,
    )
    .expect("a renderer");
    let mut materials =
        MaterialStore::new(gpu.clone(), deferred.material_layout()).expect("the materials");
    let scene = with_props("props_drawn", |manifest, _| {
        // Nobody has a prop of the other kind, whose material cannot be read.
        let mut other = manifest.prop_kinds[0].clone();
        other.material = "unread.material".into();
        manifest.prop_kinds.push(other);
        let lists = manifest
            .sectors
            .iter_mut()
            .filter_map(|it| it.props.as_mut());
        for list in lists.chain(&mut manifest.large_props) {
            list.counts.push(0);
        }
    });
    let mut h = Harness::of(&scene, gpu.geometry.clone());
    h.streamer.synchronous = true;
    let lacks = |h: &Harness, materials: &MaterialStore| {
        let frame = h.streamer.frame_props(None, materials);
        let frame = frame.expect("a frame");
        let lacks = h.streamer.without_props(frame.as_ref(), materials);
        lacks.into_iter().collect::<HashSet<_>>()
    };
    let all: HashSet<IVec2> = [(-1, -1), (0, -1), (-1, 0), (0, 0)].map(IVec2::from).into();
    let west: HashSet<IVec2> = [(-1, -1), (-1, 0)].map(IVec2::from).into();
    let good = Some(materials.fallback().clone());
    materials.insert("unread.material", None, Vec::new());
    materials.insert("none.material", None, Vec::new());
    materials.update().expect("a table");
    h.tick(HOME);
    assert_eq!(lacks(&h, &materials), all, "their material cannot be read");
    materials.insert("none.material", good, Vec::new());
    materials.update().expect("a table");
    assert_eq!(lacks(&h, &materials), HashSet::new());
    h.tick(EAST);
    assert_eq!(lacks(&h, &materials), west);
    materials.lacks_texture("none.material");
    materials.update().expect("a table");
    assert_eq!(lacks(&h, &materials), all);
    h.streamer.no_props = true;
    let lacks = h.streamer.without_props(None, &materials);
    assert!(lacks.is_empty(), "none are to be there: {lacks:?}");
    h.flush();
}

/// `--slow` and `--late`.
#[test]
fn props_can_be_late() {
    let _beside = beside_others();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::of(&with_props("props_late", |_, _| ()), geometry);
    h.streamer.synchronous = true;
    h.streamer.slow = 1;
    h.streamer.fault = Some(Fault {
        part: Part::Props,
        cell: IVec2::new(-3, 2),
        frames: Some(2),
    });
    let sectors = &h.streamer.world().expect("a world").manifest.sectors;
    let late = sectors.iter().position(|it| it.coord == [-1, 0]);
    let late = 100 + late.expect("one") as u32;
    let all = 3 + 100 + 101 + 102 + 103;
    let counts = [(); 5].map(|()| {
        h.tick(HOME);
        (h.streamer.shown_props(), h.streamer.waiting_sectors())
    });
    let some = (all - late, 1);
    assert_eq!(counts, [(3, 4), some, some, (all, 0), (all, 0)]);
    h.flush();
}

// ----------------------------------------------------- collision parity

fn compare_ray(
    full: &CollisionWorld,
    streamed: &CollisionWorld,
    origin: Vec3,
    dir: Vec3,
    max_toi: f32,
) -> usize {
    let a = full.store().raycast(origin, dir, max_toi);
    let b = streamed.store().raycast(origin, dir, max_toi);
    match (a, b) {
        (None, None) => 0,
        (Some(a), Some(b)) => {
            assert_eq!(a.triangle_id, b.triangle_id, "ray {origin} dir {dir}");
            assert_eq!(a.toi, b.toi, "ray {origin} dir {dir}");
            assert_eq!(a.position, b.position, "ray {origin} dir {dir}");
            assert_eq!(a.normal, b.normal, "ray {origin} dir {dir}");
            assert_eq!(a.flags, b.flags, "ray {origin} dir {dir}");
            1
        }
        (a, b) => panic!(
            "parity mismatch at {origin} dir {dir}: full={:?} streamed={:?}",
            a.map(|h| h.toi),
            b.map(|h| h.toi)
        ),
    }
}

/// A chunk-streamed CollisionWorld (insert/remove/reinsert) must answer
/// raycasts identically to the monolithic full load.
#[test]
fn streamed_collision_matches_full_load() {
    let _beside = beside_others();

    let mut full = CollisionWorld::new();
    let report = full.load_for_scene(SCENE);
    assert_eq!(report.disabled, None);
    assert_eq!(report.skipped, 0, "warnings: {:?}", report.warnings);

    let (world, report) = load_world(SCENE);
    assert!(report.disabled.is_none(), "{:?}", report.disabled);
    let world = world.expect("loaded world");

    let mut streamed = CollisionWorld::new();
    streamed.begin_streaming(SCENE);
    let mut coords: Vec<IVec2> = world.cooked_chunks.keys().copied().collect();
    coords.sort_by_key(|c| (c.y, c.x));
    assert_eq!(coords.len(), full.store().len());

    let insert = |cw: &mut CollisionWorld, coord: IVec2| {
        let bytes = asset_source::read_bytes(&world.chunk_path(coord)).expect("chunk bytes");
        cw.insert_chunk(LoadedChunk::read(&bytes).expect("chunk"));
    };
    for &c in &coords {
        insert(&mut streamed, c);
    }
    // Unload + reload one column: parity must survive remove/reinsert churn.
    for &c in coords.iter().filter(|c| c.x == 0) {
        assert!(streamed.remove_chunk(c));
    }
    for &c in coords.iter().rev().filter(|c| c.x == 0) {
        insert(&mut streamed, c);
    }

    // Battery: 3×3 downward rays per chunk, plus long horizontal and
    // diagonal rays across the whole world.
    let mut hits = 0usize;
    let mut casts = 0usize;
    for &coord in &coords {
        let origin = world_grid::chunk_origin(coord);
        for sy in 0..3 {
            for sx in 0..3 {
                let p = Vec3::new(
                    origin.x + (sx as f32 + 0.5) * CHUNK_SIZE / 3.0,
                    origin.y + (sy as f32 + 0.5) * CHUNK_SIZE / 3.0,
                    80.0,
                );
                hits += compare_ray(&full, &streamed, p, Vec3::NEG_Z, 200.0);
                casts += 1;
            }
        }
    }
    for i in -8..=8 {
        let t = i as f32 * 30.0;
        hits += compare_ray(&full, &streamed, Vec3::new(-300.0, t, 1.5), Vec3::X, 600.0);
        hits += compare_ray(&full, &streamed, Vec3::new(t, -300.0, 3.0), Vec3::Y, 600.0);
        let diag = Vec3::new(1.0, 0.2, -0.15).normalize();
        hits += compare_ray(&full, &streamed, Vec3::new(-300.0, t, 60.0), diag, 700.0);
        casts += 3;
    }
    assert!(hits * 2 > casts, "battery too sparse: {hits}/{casts} hits");
}

// ----------------------------------------------------- GUID stability

/// Cells keep their manifest GUID across load → unload → reload; the
/// streamed-cell GUID map tracks the live entity.
#[test]
fn streamed_cell_guids_stable_across_reload() {
    let _beside = beside_others();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::new(geometry);

    h.converge(HOME, CELLS);

    let before = h.cell_guids();
    assert_eq!(before.len(), CELLS);
    {
        let world = h.streamer.world().expect("world loaded");
        for (&coord, &guid) in &before {
            let manifest = EntityGuid::from_string(&world.cell(coord).unwrap().root_entity_guid)
                .expect("valid manifest guid");
            assert_eq!(guid, manifest.0, "cell {coord} guid != manifest");
        }
    }
    for (&coord, &guid) in &before {
        let entity = h.streamer.entity_for_guid(guid).expect("guid resolves");
        assert_eq!(
            h.world.get::<&StreamedGround>(entity).unwrap().0,
            Piece::Cell(coord)
        );
    }

    // Far jump: every sector shows its own mesh. Chunk unloads trail the
    // cell unloads under the frame budget, so keep ticking until drained.
    h.converge(FAR, 0);
    for _ in 0..200 {
        if h.streamer.resident_chunk_count() == 0 {
            break;
        }
        h.tick(FAR);
    }
    assert_eq!(h.streamer.resident_chunk_count(), 0);
    assert!(before
        .values()
        .all(|&g| h.streamer.entity_for_guid(g).is_none()));
    assert_eq!(h.cell_guids().len(), 0);

    // Return: same GUIDs on fresh entities.
    h.converge(HOME, CELLS);
    assert_eq!(before, h.cell_guids());
    for &guid in before.values() {
        assert!(h.streamer.entity_for_guid(guid).is_some());
    }
    h.flush();
}

// ----------------------------------------------------- flythrough harness

fn p99(samples: &[f32]) -> f32 {
    let mut v = samples.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() as f32 * 0.99).ceil() as usize).clamp(1, v.len()) - 1]
}

/// D4 acceptance: straight-line flythrough across the greybox world and past it on both
/// sides, as fast as the camera of M16's gate. Streaming main-thread work must never exceed
/// 2 ms per frame, and its p99 must sit within 1 ms of the standing-still baseline.
/// (Headless: measures the streaming update itself, not renderer frame time.)
///
/// One frame of a flight can lose its core to another program, so there are
/// three flights, each in a new world, and one of them has to stay within both
/// limits. Slow streaming is slow in all three.
#[test]
fn flythrough_streaming_stays_within_budget() {
    init_content();
    let _alone = BUSY.write().unwrap_or_else(PoisonError::into_inner);
    const FLIGHTS: usize = 3;
    for flight in 1..=FLIGHTS {
        let Some(geometry) = headless_geometry() else {
            return;
        };
        let (worst, fly, base) = fly_across(Harness::new(geometry));
        println!(
            "flight {flight}: worst {worst:.3} ms, p99 {fly:.3} ms (baseline p99 {base:.3} ms)"
        );
        if worst < 2.0 && fly <= base + 1.0 {
            return;
        }
    }
    panic!("none of {FLIGHTS} flights stayed below 2 ms per frame and 1 ms over the baseline p99");
}

/// Stands still, then flies across the world. Returns the flight's worst frame,
/// its p99 and the p99 of standing still, in ms of main-thread work.
fn fly_across(mut h: Harness) -> (f32, f32, f32) {
    let speed = 60.0;
    let dt = 1.0 / 60.0;
    // Along y = 32 m, from where no sector is near yet to where none is any more.
    let start = Vec3::new(-900.0, 32.0, 10.0);
    let end_x = 900.0;

    // Standing-still baseline.
    h.converge(start, 0);
    let mut baseline = Vec::new();
    for _ in 0..300 {
        baseline.push(h.tick(start));
        std::thread::sleep(Duration::from_millis(1));
    }

    // Flythrough.
    let mut pos = start;
    let mut frames = Vec::new();
    let mut most_cells = 0;
    while pos.x < end_x {
        pos.x += speed * dt;
        frames.push(h.tick(pos));
        most_cells = most_cells.max(h.cell_count());
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(most_cells, CELLS, "streaming did not keep up");
    h.converge(pos, 0);
    h.flush();

    let worst = frames.iter().copied().fold(0.0f32, f32::max);
    (worst, p99(&frames), p99(&baseline))
}

// ------------------------------------------------------- memory on the GPU

/// The greybox world is loaded, drawn and unloaded twice through the render
/// thread. Each time the GPU memory ends where it started: blocks, staging
/// memory and all. In between the camera goes away and comes back, which leaves nothing
/// behind either.
#[test]
fn a_world_that_unloads_gives_its_gpu_memory_back() {
    use rust_engine::engine::debug_draw::DebugDrawData;
    use rust_engine::engine::rendering::frame_packet::{FramePacket, RenderEvent, RenderMode};
    use rust_engine::engine::rendering::render_thread::{
        OffscreenConfig, RenderOutput, RenderThread, RenderThreadConfig,
    };
    use rust_engine::engine::rendering::rendering_3d::{
        CullCheck, DrawInstance, DrawList, MaterialStore, SceneLight, SkinningBackend,
    };

    const SIZE: [u32; 2] = [64, 48];
    let _beside = beside_others();
    let Some(renderer) = headless_renderer() else {
        return;
    };
    let mut skinning =
        SkinningBackend::new(renderer.gpu.memory_allocator.clone()).expect("the rings");
    let thread = RenderThread::spawn(RenderThreadConfig {
        gpu_context: renderer.gpu.clone(),
        render_mode: RenderMode::Standalone,
        initial_dimensions: SIZE,
        output: RenderOutput::Offscreen(OffscreenConfig {
            size: SIZE,
            capture_frames: Vec::new(),
            supersample: false,
            // Its jitter puts a sector at the border into one frame and not into the next.
            no_anti_aliasing: true,
            render_scale_percent: None,
            timings: false,
        }),
        palette_sync: skinning.sync().clone(),
        #[cfg(feature = "editor")]
        viewport_dimensions: None,
        #[cfg(any(feature = "editor", feature = "hud"))]
        crusty_text: None,
    });
    let ready = thread
        .wait_for_ready(Duration::from_secs(60))
        .expect("the render thread starts");
    let RenderEvent::RenderThreadReady {
        material_layout, ..
    } = ready
    else {
        panic!("the render thread failed");
    };
    let materials =
        MaterialStore::new(renderer.gpu.clone(), material_layout).expect("the materials");

    let mut frame = 0;
    let mut list = DrawList::default();
    // Draws all ground that shows, and returns the triangles and the memory.
    let mut draw = |h: &Harness| {
        let shown = h.shown().into_iter().filter_map(|(_, piece)| {
            let path = h.streamer.world()?.ground_path(piece);
            let slot = h.meshes.first_index_for_path(&path)?;
            Some((slot, h.meshes.get(slot)?))
        });
        for (slot, mesh) in shown {
            list.add(None, slot, mesh, DrawInstance::new(Mat4::IDENTITY));
        }
        let mut drawn = list.finish();
        let check = CullCheck {
            instances: drawn.instances().to_vec(),
            hashes: vec![0; drawn.instances().len()],
        };
        skinning.begin_frame(frame).expect("a free region");
        skinning
            .write_instances(drawn.instances())
            .expect("written");
        let mut packet = FramePacket::build_standalone(
            std::mem::take(&mut drawn.meshes),
            materials.table().clone(),
            SceneLight {
                directional_light_dir: [0.0, 0.0, -1.0],
                shadow_normal_offset: 4.0,
                directional_light_color: [1.0; 3],
                directional_light_intensity: 1.0,
                ambient_above: [0.03; 3],
                ambient_below: [0.03; 3],
                shadow_enabled: 1.0,
            },
            Camera3D::new(SIZE[0] as f32, SIZE[1] as f32).view(),
            false,
            DebugDrawData::empty(),
            SIZE,
            frame,
            Vec::new(),
        );
        packet.palette = Some(skinning.end_frame());
        packet.cull_check = Some(check);
        assert!(thread.send(packet).is_ok(), "the render thread runs");
        let output = thread.wait_frame_finished(frame).expect("a frame");
        frame += 1;
        (
            output.counters.triangles,
            renderer.gpu.memory_allocator.live_bytes(),
        )
    };

    let mut h = Harness::new(renderer.gpu.geometry.clone());
    h.streamer.synchronous = true;
    // The first world that is drawn makes buffers which all later frames use, too.
    h.tick(HOME);
    for _ in 0..10 {
        draw(&h);
    }
    h.flush();
    let (nothing, empty) = draw(&h);
    assert_eq!(nothing, 0);
    let mut drawn = Vec::new();
    for round in 0..2 {
        h.tick(HOME);
        assert!(h.meshes.mesh_count() > 10, "a world was loaded");
        let (triangles, _) = draw(&h);
        // The copies are done after some frames, and their memory is free.
        let loaded = (0..10).map(|_| draw(&h).1).last().expect("ten");
        assert!(loaded > empty);
        drawn.push(triangles);
        let entities = h.world.len();
        let mut first = None;
        for i in 0..100 {
            h.tick(FAR);
            assert!(draw(&h).0 > 0, "trip {i}: the sectors show");
            h.tick(HOME);
            let (again, bytes) = draw(&h);
            assert_eq!((again, h.world.len()), (triangles, entities), "trip {i}");
            assert_eq!(bytes, *first.get_or_insert(bytes), "trip {i}");
        }
        // As after the first load, once the last copies are done.
        let after = (0..10).map(|_| draw(&h).1).last().expect("ten");
        assert_eq!(after, loaded, "round {round}");

        h.flush();
        assert_eq!(h.meshes.mesh_count(), 0);
        assert_eq!(draw(&h), (0, empty), "round {round}");
    }
    assert!(drawn[0] > 0);
    assert_eq!(drawn[0], drawn[1]);
}
