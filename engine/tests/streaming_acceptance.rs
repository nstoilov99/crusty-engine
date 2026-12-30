//! M4 acceptance (package 5): streamed-vs-full collision parity, streamed
//! cell GUID stability across load/unload/reload, and the D4 flythrough
//! hitch harness (streaming main-thread budget).
//!
//! The GPU-backed tests create a headless Vulkan device; on hosts without a
//! Vulkan driver they skip with a message instead of failing.

use std::collections::HashMap;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use game_shared::collision::LoadedChunk;
use game_shared::terrain::Sector;
use game_shared::world_grid::{self, CHUNK_SIZE};
use glam::{IVec2, Mat4, Vec2, Vec3};
use rust_engine::engine::assets::asset_source;
use rust_engine::engine::collision::CollisionWorld;
use rust_engine::engine::ecs::components::EntityGuid;
use rust_engine::engine::ecs::hierarchy::TransformCache;
use rust_engine::engine::rendering::common::gpu_context::skip_device_test;
use rust_engine::engine::rendering::common::Renderer;
use rust_engine::engine::rendering::rendering_3d::{GeometryStore, MeshManager};
use rust_engine::engine::world::{
    load_world, LoadedWorld, StreamedCell, StreamingCtx, WorldStreamer,
};

const SCENE: &str = "scenes/greybox.scene";

fn init_content() {
    static INIT: Once = Once::new();
    INIT.call_once(|| asset_source::init_filesystem("../content".into()));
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

fn chebyshev(a: IVec2, b: IVec2) -> i32 {
    (a.x - b.x).abs().max((a.y - b.y).abs())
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
        let mut streamer = WorldStreamer::default();
        let report = streamer.load_for_scene(SCENE);
        assert!(report.disabled.is_none(), "{:?}", report.disabled);
        let mut collision = CollisionWorld::new();
        collision.begin_streaming(SCENE);
        Self {
            streamer,
            world: hecs::World::new(),
            meshes: MeshManager::default(),
            collision,
            geometry,
        }
    }

    /// One streaming update; returns the main-thread time in ms.
    fn tick(&mut self, center: Vec3) -> f32 {
        let start = Instant::now();
        let mut ctx = StreamingCtx {
            world: &mut self.world,
            meshes: &mut self.meshes,
            geometry: &self.geometry,
            collision: &mut self.collision,
        };
        self.streamer.update_streaming(center, &mut ctx);
        start.elapsed().as_secs_f32() * 1000.0
    }

    /// Ticks until the resident cell set matches `expected_cells` and no IO
    /// is pending.
    fn converge(&mut self, center: Vec3, expected_cells: usize) {
        for _ in 0..4000 {
            self.tick(center);
            if self.streamer.resident_cell_count() == expected_cells
                && self.streamer.in_flight_count() == 0
                && self.streamer.ready_queue_depth() == 0
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!(
            "streaming never converged to {expected_cells} cells at {center} (resident {})",
            self.streamer.resident_cell_count()
        );
    }

    /// Ticks until every cell in the load ring is resident and no IO is
    /// pending. Unlike `converge`, tolerates extra trailing residents kept
    /// by hysteresis.
    fn converge_ring(&mut self, center: Vec3) {
        let center_cell = world_grid::chunk_coord(center);
        let r = self.streamer.config.r_load;
        let required: Vec<IVec2> = self
            .streamer
            .world()
            .expect("world loaded")
            .cell_coords()
            .iter()
            .copied()
            .filter(|&c| chebyshev(c, center_cell) <= r)
            .collect();
        for _ in 0..4000 {
            self.tick(center);
            let resident = self.cell_guids();
            if required.iter().all(|c| resident.contains_key(c))
                && self.streamer.in_flight_count() == 0
                && self.streamer.ready_queue_depth() == 0
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!(
            "load ring at {center} never fully resident ({} cells)",
            self.streamer.resident_cell_count()
        );
    }

    /// Manifest cells within the load ring of `center_cell`.
    fn expected_ring(&self, center_cell: IVec2) -> usize {
        let r = self.streamer.config.r_load;
        self.streamer
            .world()
            .expect("world loaded")
            .cell_coords()
            .iter()
            .filter(|&&c| chebyshev(c, center_cell) <= r)
            .count()
    }

    fn cell_guids(&self) -> HashMap<IVec2, uuid::Uuid> {
        self.world
            .query::<(&StreamedCell, &EntityGuid)>()
            .iter()
            .map(|(_, (cell, guid))| (cell.coord, guid.0))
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

/// A headless run sets `synchronous`: one update leaves the whole load ring
/// resident with nothing pending, so no frame depends on how fast IO was.
#[test]
fn synchronous_streaming_finishes_inside_one_update() {
    init_content();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::new(geometry);
    h.streamer.synchronous = true;

    let home = Vec3::new(32.0, 32.0, 10.0); // cell (0, 0), world center
    h.tick(home);
    assert_eq!(
        h.streamer.resident_cell_count(),
        h.expected_ring(IVec2::ZERO)
    );
    assert_eq!(h.streamer.in_flight_count(), 0);
    assert_eq!(h.streamer.ready_queue_depth(), 0);
    let at_home = h.cell_guids();

    // Four cells east: the far cells unload and the new ring loads, again
    // in a single update.
    let east = home + Vec3::new(4.0 * CHUNK_SIZE, 0.0, 0.0);
    h.tick(east);
    let east_cell = world_grid::chunk_coord(east);
    let r_load = h.streamer.config.r_load;
    let r_unload = h.streamer.config.r_unload;
    let resident = h.cell_guids();
    assert_eq!(h.streamer.in_flight_count(), 0);
    assert!(resident
        .keys()
        .all(|c| chebyshev(*c, east_cell) <= r_unload));
    assert_eq!(
        resident
            .keys()
            .filter(|c| chebyshev(**c, east_cell) <= r_load)
            .count(),
        h.expected_ring(east_cell)
    );
    assert!(
        at_home.keys().any(|c| !resident.contains_key(c)),
        "cells behind the move unloaded"
    );
    h.flush();
}

/// Where a cell is drawn comes from the transform cache, which has to hear of one that
/// comes in the frame in which another leaves.
#[test]
fn moved_cells_stay_moved_while_the_camera_flies() {
    init_content();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::new(geometry);
    h.streamer.synchronous = true;
    h.streamer.offset = Vec2::splat(16_000.0);
    let offset = h.streamer.offset.extend(0.0);
    let mut cache = TransformCache::new();
    let mut swapped = 0;
    let mut before = Vec::new();
    for x in [-24.0, 8.0, 72.0, 136.0, 40.0] {
        h.tick(offset + Vec3::X * x);
        let mut cells: Vec<_> = h.cell_guids().into_keys().collect();
        cells.sort_by_key(|cell| cell.to_array());
        assert!(!cells.is_empty(), "nothing at x {x}");
        swapped += u32::from(cells.len() == before.len() && cells != before);
        before = cells;
        cache.propagate(&mut h.world);
        for (entity, cell) in h.world.query::<&StreamedCell>().iter() {
            let place = cache.get_world(entity).w_axis.truncate();
            let own = world_grid::chunk_origin(cell.coord).extend(0.0);
            assert_eq!(place, offset + own, "cell {} at x {x}", cell.coord);
        }
    }
    assert!(swapped > 0, "as many must come as leave");
}

/// The camera left before there was time to draw what had been loaded for it.
#[test]
fn what_was_loaded_for_a_place_left_behind_is_not_drawn() {
    init_content();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::new(geometry);
    h.streamer.config.max_in_flight = 32;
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
    let (west, east) = (Vec3::new(-224.0, 32.0, 10.0), Vec3::new(224.0, 32.0, 10.0));
    // Longer each time, so that several come between two frames, however slow that is.
    let mut pause = Duration::from_millis(1);
    h.tick(west);
    while h.streamer.ready_queue_depth() == 0 {
        assert!(pause < Duration::from_secs(10), "nothing waits");
        std::thread::sleep(pause);
        pause *= 2;
        h.tick(west);
    }
    let before = h.cell_guids();
    let r_unload = h.streamer.config.r_unload;
    let there = world_grid::chunk_coord(east);
    for _ in 0..20 {
        h.tick(east);
        for cell in h.cell_guids().into_keys() {
            let is_expected = before.contains_key(&cell) || chebyshev(cell, there) <= r_unload;
            assert!(is_expected, "cell {cell} came after the camera had left");
        }
    }
    h.flush();
}

/// A camera that goes back and forth would otherwise leave more and more work behind it, and
/// what it needs would wait for that.
#[test]
fn work_for_a_place_left_behind_counts_until_it_is_done() {
    init_content();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::new(geometry);
    h.streamer.config.max_in_flight = 3;
    let mut most = 0;
    for i in 0..200 {
        let x = if i % 2 == 0 { -224.0 } else { 224.0 };
        h.tick(Vec3::new(x, 32.0, 10.0));
        most = most.max(h.streamer.in_flight_count());
    }
    assert_eq!(most, 3);
    h.flush();
}

/// The scene was cooked again. What is drawn stays, and so do the chunks that are the same.
#[test]
fn a_world_that_is_cooked_again_keeps_its_cells() {
    init_content();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::new(geometry);
    h.streamer.synchronous = true;
    let home = Vec3::new(32.0, 32.0, 10.0);
    h.tick(home);
    let (cells, chunks) = (h.cell_guids(), h.streamer.resident_chunk_count());
    let entity = h
        .world
        .query::<&StreamedCell>()
        .iter()
        .next()
        .expect("one")
        .0;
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
    h.tick(home);
    assert_eq!(h.streamer.resident_chunk_count(), chunks - 2);
    // Now its file is there.
    assert!(replace(&mut h, &|_| {}));
    h.tick(home);
    assert_eq!(h.streamer.resident_chunk_count(), chunks);
    assert_eq!(h.cell_guids(), cells);
    assert!(h.world.contains(entity), "the cells were loaded again");

    let zone = |new: &mut LoadedWorld| new.manifest.cells[0].zone_id += 1;
    assert!(!replace(&mut h, &zone), "its zones are others");
    let flat = |new: &mut LoadedWorld| {
        let terrain = Arc::make_mut(&mut new.terrain);
        let material = terrain.sector(IVec2::ZERO).expect("one").material();
        let flat = Sector::new(material, |_, _| 0.0);
        terrain.insert(IVec2::ZERO, flat);
    };
    assert!(!replace(&mut h, &flat), "what is drawn is another");
    h.flush();
}

/// Between two requests nothing is pending, and the world is not there yet.
#[test]
fn a_world_loads_until_its_last_cell_is_there() {
    init_content();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::new(geometry);
    h.streamer.config.max_in_flight = 1;
    let home = Vec3::new(32.0, 32.0, 10.0);
    let expected = h.expected_ring(IVec2::ZERO);
    let deadline = Instant::now() + Duration::from_secs(20);
    h.tick(home);
    while h.streamer.is_loading() {
        assert!(Instant::now() < deadline, "it did not load");
        std::thread::sleep(Duration::from_millis(1));
        h.tick(home);
    }
    assert_eq!(h.streamer.resident_cell_count(), expected);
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
    init_content();

    let mut full = CollisionWorld::new();
    let report = full.load_for_scene(SCENE);
    assert_eq!(report.disabled, None);
    assert_eq!(report.skipped, 0, "warnings: {:?}", report.warnings);

    let (world, report) = load_world(SCENE);
    assert!(report.disabled.is_none(), "{:?}", report.disabled);
    let world = world.expect("loaded world");

    let mut streamed = CollisionWorld::new();
    streamed.begin_streaming(SCENE);
    let mut coords: Vec<IVec2> = world.chunk_coords().into_iter().collect();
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
    init_content();
    let Some(geometry) = headless_geometry() else {
        return;
    };
    let mut h = Harness::new(geometry);

    let home = Vec3::new(32.0, 32.0, 10.0); // cell (0, 0), world center
    let expected = h.expected_ring(IVec2::ZERO);
    assert_eq!(expected, 25, "5×5 load ring fully inside the 8×8 world");
    h.converge(home, expected);

    let before = h.cell_guids();
    assert_eq!(before.len(), expected);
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
        assert_eq!(h.world.get::<&StreamedCell>(entity).unwrap().coord, coord);
    }

    // Far jump: everything leaves the unload ring. Chunk unloads trail the
    // cell unloads under the frame budget, so keep ticking until drained.
    let far = Vec3::new(2000.0, 2000.0, 10.0);
    h.converge(far, 0);
    for _ in 0..200 {
        if h.streamer.resident_chunk_count() == 0 {
            break;
        }
        h.tick(far);
    }
    assert_eq!(h.streamer.resident_chunk_count(), 0);
    assert!(before
        .values()
        .all(|&g| h.streamer.entity_for_guid(g).is_none()));
    assert_eq!(h.cell_guids().len(), 0);

    // Return: same GUIDs on fresh entities.
    h.converge(home, expected);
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

/// D4 acceptance: straight-line flythrough across the greybox world at 3×
/// run speed. Streaming main-thread work must never exceed 2 ms per frame,
/// and its p99 must sit within 1 ms of the standing-still baseline.
/// (Headless: measures the streaming update itself, not renderer frame time.)
///
/// One frame of a flight can lose its core to another program, so there are
/// three flights, each in a new world, and one of them has to stay within both
/// limits. Slow streaming is slow in all three.
#[test]
fn flythrough_streaming_stays_within_budget() {
    init_content();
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
    const RUN_SPEED: f32 = 8.0; // m/s humanoid run reference
    let speed = 3.0 * RUN_SPEED;
    let dt = 1.0 / 60.0;
    // Cell row y=0, from one cell outside the west edge to one outside the
    // east edge: 9 boundary crossings on X.
    let start = Vec3::new(-288.0, 32.0, 10.0);
    let end_x = 288.0;

    // Standing-still baseline.
    h.converge(start, h.expected_ring(world_grid::chunk_coord(start)));
    let mut baseline = Vec::new();
    for _ in 0..300 {
        baseline.push(h.tick(start));
        std::thread::sleep(Duration::from_millis(1));
    }

    // Flythrough.
    let mut pos = start;
    let mut frames = Vec::new();
    let mut crossings = 0usize;
    let mut prev_cell = world_grid::chunk_coord(pos);
    while pos.x < end_x {
        pos.x += speed * dt;
        let cell = world_grid::chunk_coord(pos);
        if cell != prev_cell {
            crossings += 1;
            prev_cell = cell;
        }
        frames.push(h.tick(pos));
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(crossings >= 8, "only {crossings} cell boundary crossings");

    // Streaming kept up: the ring at the end position is fully resident
    // (hysteresis may keep trailing cells too).
    h.converge_ring(pos);
    h.flush();

    let worst = frames.iter().copied().fold(0.0f32, f32::max);
    (worst, p99(&frames), p99(&baseline))
}

// ------------------------------------------------------- memory on the GPU

/// The greybox world is loaded, drawn and unloaded twice through the render
/// thread. Each time the GPU memory ends where it started: blocks, staging
/// memory and all.
#[test]
fn a_world_that_unloads_gives_its_gpu_memory_back() {
    use rust_engine::engine::camera::Camera3D;
    use rust_engine::engine::debug_draw::DebugDrawData;
    use rust_engine::engine::rendering::frame_packet::{FramePacket, RenderEvent, RenderMode};
    use rust_engine::engine::rendering::render_thread::{
        OffscreenConfig, RenderOutput, RenderThread, RenderThreadConfig,
    };
    use rust_engine::engine::rendering::rendering_3d::{
        CullCheck, DrawInstance, DrawList, MaterialStore, SceneLight, SkinningBackend,
    };

    const SIZE: [u32; 2] = [64, 48];
    init_content();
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
    // Draws every mesh there is, and returns the triangles and the memory.
    let mut draw = |h: &Harness| {
        for (slot, mesh) in (0..).map_while(|slot| Some((slot, h.meshes.get(slot)?))) {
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
    let (nothing, empty) = draw(&h);
    assert_eq!(nothing, 0);
    let mut drawn = Vec::new();
    for round in 0..2 {
        h.tick(Vec3::new(32.0, 32.0, 10.0));
        assert!(h.meshes.mesh_count() > 10, "a world was loaded");
        let (triangles, loaded) = draw(&h);
        assert!(loaded > empty);
        drawn.push(triangles);

        h.flush();
        assert_eq!(h.meshes.mesh_count(), 0);
        assert_eq!(draw(&h), (0, empty), "round {round}");
    }
    assert!(drawn[0] > 0);
    assert_eq!(drawn[0], drawn[1]);
}
