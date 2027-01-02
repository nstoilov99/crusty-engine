//! Standalone game application (no editor UI)
//!
//! Runs the game with direct swapchain rendering, no UI, no editor panels.

use super::{game_setup, render_loop, world_setup};
use rust_engine::assets::asset_source;
use rust_engine::assets::asset_source::AssetFiles;
use rust_engine::assets::AssetManager;
use rust_engine::engine::animation::AnimationUpdateSystem;
use rust_engine::engine::camera::Shot;
use rust_engine::engine::collision::CollisionWorld;
use rust_engine::engine::ecs::components::{Camera, MeshRenderer, Sky};
use rust_engine::engine::ecs::game_world::GameWorld;
use rust_engine::engine::ecs::hierarchy::{TransformCache, TransformPropagationSystem};
use rust_engine::engine::ecs::resources::{EditorState, PlayMode};
use rust_engine::engine::ecs::schedule::Schedule;
use rust_engine::engine::ecs::sky::{self, SkyClockSystem};
use rust_engine::engine::input::enhanced_action::InputActionSet;
use rust_engine::engine::input::gamepad::GamepadState;
use rust_engine::engine::input::host_input::HostInput;
use rust_engine::engine::input::input_file;
use rust_engine::engine::input::subsystem::InputSubsystem;
use rust_engine::engine::physics::{PhysicsSettings, PhysicsWorld};
use rust_engine::engine::plugins::ProjectPlugins;
use rust_engine::engine::rendering::frame_packet::{FramePacket, ProbeCells};
use rust_engine::engine::rendering::render_thread::{RenderThread, RenderThreadConfig};
use rust_engine::engine::rendering::rendering_3d::DebugView;
use rust_engine::engine::rendering::rendering_3d::{DrawList, MaterialStore, SkinningBackend};
use rust_engine::engine::world::ground::Piece;
use rust_engine::engine::world::{
    detail, flight, probes, Part, StreamedGround, StreamingCtx, WorldStreamer,
};
use rust_engine::{GameLoop, InputManager, Renderer};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;
use winit::event::WindowEvent;
use winit::keyboard::KeyCode;
use winit::window::CursorGrabMode;

#[allow(dead_code)]
pub struct StandaloneApp {
    /// The window, or the headless target and capture.
    output: crate::headless::Output,
    /// `--preset`'s settings, or the defaults.
    post_processing: rust_engine::engine::rendering::rendering_3d::PostProcessingSettings,
    shadows: rust_engine::engine::rendering::rendering_3d::shadow::ShadowSettings,
    /// `--camera-path`, and the seconds one frame advances it by.
    camera_path: Option<(crate::camera_path::CameraPath, f32)>,
    /// Headless, `--flight`: the second of the path that the run begins at, and those of a
    /// frame.
    flight: Option<(f32, f32)>,
    /// Headless, `--late`: the materials of the cell that is drawn without them.
    held_back: Vec<String>,
    /// `--bench-world`.
    bench_world: usize,
    /// `--bench-lights`.
    bench_lights: usize,
    /// `--every-light`.
    every_light: bool,
    /// `--hour`.
    hour: Option<f32>,
    /// `--day-minutes`.
    day_minutes: Option<f32>,
    pub renderer: Renderer,
    pub asset_manager: Arc<AssetManager>,
    pub game_world: GameWorld,
    pub skinning: SkinningBackend,
    pub game_loop: GameLoop,
    debug_view: DebugView,
    draw_list: DrawList,
    plankton_emitter_buffer:
        Vec<rust_engine::engine::rendering::frame_packet::PlanktonEmitterFrameData>,
    schedule: Schedule,
    /// The built plugin set — owns the `on_world_loaded` callbacks that run
    /// at every content moment.
    plugin_set: rust_engine::engine::plugins::PluginSet,
    /// Node types registered by plugins. Unused by the runtime today (no
    /// graph evaluator ships yet), but plugin registrations must land
    /// somewhere that outlives startup rather than being dropped.
    #[allow(dead_code)]
    node_registry: std::sync::Arc<rust_engine::engine::node_graph::NodeRegistry>,
    /// Every component that a scene can have, those of plugins too.
    components: std::sync::Arc<rust_engine::engine::ecs::ComponentRegistry>,
    frame_number: u64,
    render_thread: Option<RenderThread>,
    /// Net session (M5); `Some` when launched with `--connect`.
    net: Option<crate::net::NetSession>,
    /// In-game HUD overlay (M7 D7): main-thread layout half; the paint list
    /// crosses to the render thread in the frame packet.
    #[cfg(feature = "hud")]
    hud: rust_engine::engine::gui::crusty::CrustyGui,
    /// Last net status shown in the window title (hud-less builds only —
    /// with the HUD it lives in the connection chip).
    #[cfg(not(feature = "hud"))]
    net_title_status: String,
    materials: MaterialStore,
    /// The meshes still missing after the last [`Self::resolve_meshes`], so that no
    /// frame tries them again.
    failed_meshes: HashSet<String>,
    /// What was wrong with the materials in the last frame.
    material_errors: Vec<String>,
    outdoor_light: render_loop::OutdoorLight,
    /// `FramePacket::probes` of the scene.
    probes: Option<ProbeCells>,
    local_lights: render_loop::LocalLightGather,
    /// M4 runtime streaming (net play on the greybox world); inert for
    /// manifest-less scenes.
    world_streamer: WorldStreamer,
    /// Headless, `--offset`: how far the scene is moved.
    offset: glam::Vec2,
    /// Streamed collision chunks (visual/debug parity; prediction keeps its
    /// own full `ChunkStore`).
    collision: CollisionWorld,
    /// False while a net session waits for the server-announced scene.
    world_ready: bool,
    /// Task 41.5 P0: `--stress-anim N` — characters spawned at world load.
    stress_anim: usize,
    /// Task 41.5 P0: `--bench-secs S` — per-frame metric collector.
    bench: Option<crate::bench::BenchRun>,
    /// `--fly`: the flight over the big world by the clock.
    fly: Option<crate::fly::Fly>,
    /// `--smoke`: the run that is watching this window, if one is.
    smoke: Option<crate::smoke::Smoke>,
    /// Task 41.6 D4: true while Escape has released the cursor.
    cursor_released: bool,
    /// Task 41.6 D10: the offline / fallback scene, `--scene <content-relative
    /// path>`, the one the game was packaged for, or `main`.
    offline_scene: String,
}

impl StandaloneApp {
    /// Started headless, frames go to an offscreen target on a fixed time
    /// step, with no network session, gamepad or cursor.
    pub fn new(
        start: crate::headless::Start<'_>,
        mut plugin_set: rust_engine::engine::plugins::PluginSet,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        println!("Rust Game Engine - Starting up (standalone)...");

        let headless = start.headless();
        let args: Vec<String> = std::env::args().collect();
        let bench_flags = crate::bench::parse_flags(&args);
        let offline_scene = crate::bench::arg_value(&args, "--scene");
        let offline_scene = offline_scene.unwrap_or_else(|| {
            let packaged_for = asset_source::start_scene();
            packaged_for.unwrap_or("scenes/main.scene").to_string()
        });
        println!("standalone: offline scene '{offline_scene}'");

        let window_config = rust_engine::engine::utils::WindowConfig::load_or_default();
        // Bench runs measure frame time; an fps cap from the configured
        // present mode would flatten the numbers, so force uncapped.
        let present_preference = if bench_flags.bench_secs.is_some() {
            rust_engine::engine::core::SwapchainPresentModePreference::Immediate
        } else {
            window_config.vsync.as_present_preference()
        };
        println!(
            "VSync = {:?} (present mode = {:?})",
            window_config.vsync, present_preference
        );
        let validate = crate::headless::validate_requested(&args);
        let mut renderer = start.renderer(present_preference, validate)?;
        let (asset_manager, _hot_reload_stub, _reload_rx_stub) = {
            let asset_manager = Arc::new(AssetManager::new(&renderer.gpu));
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            (asset_manager, tx, rx)
        };

        game_setup::add_primitives(&asset_manager)?;

        // Headless opens no gamepad.
        let physics = asset_source::read_project::<PhysicsSettings>()?;
        let input = input_file::load().unwrap_or_else(|error| {
            eprintln!("The game has no keys: {error}");
            InputActionSet::new()
        });
        let mut game_world = world_setup::game_world(&physics, headless.is_none(), input);
        if let Some(input) = game_world.resource_mut::<InputSubsystem>() {
            input.add_context("gameplay");
        }

        // Force PlayMode::Playing so RunIfPlaying always returns true
        if let Some(state) = game_world.resource_mut::<EditorState>() {
            state.play_mode = PlayMode::Playing;
        }

        // M9.6: the server announces the scene it simulates (`Config.world_scene`),
        // so a net session starts sceneless and loads the world once the
        // handshake delivers it (`load_world` below). Offline runs load the
        // demo scene right after construction.
        // A smoke run and a flight are as unattended as a headless one: they wait for
        // no server, and leave the mouse of whoever is at the desk alone.
        let fly = crate::fly::Fly::from_args(&args);
        let smoke = crate::smoke::requested(&args);
        let net = if headless.is_some() || smoke || fly.is_some() {
            None
        } else {
            crate::net::NetSession::from_args_or_config(&args)
        };

        let [width, height] = start.size();

        let skinning = SkinningBackend::new(renderer.gpu.memory_allocator.clone())?;

        // Set camera from first Camera entity, or use default
        {
            let tc = game_world
                .resource::<TransformCache>()
                .expect("TransformCache resource missing");
            Self::sync_camera_from_ecs(
                &mut renderer,
                game_world.hecs(),
                tc,
                width as f32,
                height as f32,
            );
        }

        let mut schedule = Schedule::new();
        schedule.add_system_described(
            SkyClockSystem,
            SkyClockSystem::stage(),
            SkyClockSystem::descriptor(),
        );
        schedule.add_system_described(
            AnimationUpdateSystem,
            AnimationUpdateSystem::stage(),
            AnimationUpdateSystem::descriptor(),
        );
        // Task 41: `.animgraph` state machines — same registration as the
        // editor build (see `app.rs`).
        {
            use rust_engine::engine::animation::graph::AnimGraphSystem;
            // Task 41.5 P6: foot placement feeds IK targets from ground
            // raycasts — serial, immediately before the graph system.
            schedule.add_system_described(
                rust_engine::engine::animation::FootPlacementSystem,
                rust_engine::engine::animation::FootPlacementSystem::stage(),
                rust_engine::engine::animation::FootPlacementSystem::descriptor(),
            );
            let system = AnimGraphSystem::new(Box::new(asset_source::AssetFiles::game()));
            // Task 41.5 P0: with --bench-secs the system is wrapped to record
            // its wall time; without the flag it registers plain (zero cost).
            if bench_flags.bench_secs.is_some() {
                schedule.add_system_described(
                    crate::bench::TimedAnimGraph(system),
                    AnimGraphSystem::stage(),
                    AnimGraphSystem::descriptor(),
                );
            } else {
                schedule.add_system_described(
                    system,
                    AnimGraphSystem::stage(),
                    AnimGraphSystem::descriptor(),
                );
            }
        }
        // `PhysicsStepSystem` is registered by `RapierPhysicsPlugin` below.
        // It carries `RunIfPlaying` there; `StandaloneApp` forces
        // `PlayMode::Playing` at construction precisely so that criteria is
        // always true in a shipped game.
        //
        // Plugins register *before* transform propagation, matching the
        // editor (39.8 D4): gameplay systems that move entities must run
        // before their transforms are propagated.
        let (node_registry, components) = world_setup::build_plugins(
            &mut game_world,
            &mut plugin_set,
            &mut schedule,
            Some(&asset_source::read_project::<ProjectPlugins>()?.plugins),
        );

        if let Some(failure) = plugin_set.failures().first() {
            // A shipped game missing a plugin it needs should not limp.
            return Err(format!(
                "plugin '{}' failed during {}: {}",
                failure.id,
                failure.phase.label(),
                failure.error
            )
            .into());
        }

        schedule.add_system_described(
            TransformPropagationSystem,
            TransformPropagationSystem::stage(),
            TransformPropagationSystem::descriptor(),
        );

        let validation_errors = schedule.validate();
        if !validation_errors.is_empty() {
            // No logger is installed in game_client — log::error! is
            // invisible. Put the errors where the user can see them.
            for err in &validation_errors {
                eprintln!("Schedule validation error: {err}");
            }
            panic!(
                "Schedule validation failed with {} error(s):\n{}",
                validation_errors.len(),
                validation_errors
                    .iter()
                    .map(|e| format!("  - {e}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
        }
        schedule.print_access_report();

        #[cfg(feature = "hud")]
        let hud = {
            let mut hud = rust_engine::engine::gui::crusty::CrustyGui::new(
                renderer.gpu.device.clone(),
                renderer.gpu.memory_allocator.clone(),
                [width as f32, height as f32],
            );
            if headless.is_some() {
                hud.use_bundled_fonts_only();
            }
            hud
        };

        let render_thread = RenderThread::spawn(RenderThreadConfig {
            gpu_context: renderer.gpu.clone(),
            render_mode: rust_engine::engine::rendering::frame_packet::RenderMode::Standalone,
            initial_dimensions: [width, height],
            palette_sync: skinning.sync().clone(),
            output: start.render_output(&renderer)?,
            #[cfg(feature = "editor")]
            viewport_dimensions: None,
            #[cfg(feature = "hud")]
            crusty_text: Some(hud.text_handle()),
        });

        // The world's meshes and materials resolve inside `load_world` (once
        // per world load, not per frame like the editor).
        let materials = match render_thread.wait_for_ready(std::time::Duration::from_secs(10)) {
            Ok(rust_engine::engine::rendering::frame_packet::RenderEvent::RenderThreadReady {
                material_layout,
                ..
            }) => {
                log::info!("standalone: render thread ready");
                MaterialStore::new(renderer.gpu.clone(), material_layout)?
            }
            Ok(rust_engine::engine::rendering::frame_packet::RenderEvent::RenderError {
                message,
            }) => {
                return Err(format!("render thread init failed: {}", message).into());
            }
            Ok(_) => {
                return Err("render thread sent another event before it was ready".into());
            }
            Err(e) => {
                return Err(format!("render thread did not become ready: {}", e).into());
            }
        };

        let mut world_streamer = WorldStreamer::default();
        world_streamer.synchronous = headless.is_some();
        if fly.is_some() || headless.is_some_and(|o| o.flight.is_some()) {
            world_streamer.config = crate::fly::streaming();
        }
        let offset = headless.map_or(glam::Vec2::ZERO, |o| o.offset);
        world_streamer.offset = offset;
        world_streamer.fault = headless.and_then(|o| o.late);
        world_streamer.slow = headless.map_or(0, |o| o.slow);
        world_streamer.whole_ground = headless.is_some_and(|o| o.whole_ground);
        world_streamer.no_props = headless.is_some_and(|o| o.no_props);
        let preset = headless.and_then(|options| options.preset.as_ref());
        let (mut post_processing, shadows) = preset
            .map(|(_, preset)| (preset.post_processing.clone(), preset.shadows.clone()))
            .unwrap_or_default();
        post_processing.indirect_light &= !headless.is_some_and(|o| o.no_indirect_light);
        let camera_path = match headless.and_then(|o| Some((o.camera_path.as_ref()?, o.dt))) {
            Some((file, dt)) => Some((crate::camera_path::CameraPath::load(file)?, dt)),
            None => None,
        };

        let mut app = Self {
            output: start.into_output(&renderer),
            post_processing,
            shadows,
            camera_path,
            flight: headless.and_then(|o| Some((o.flight?, o.dt))),
            held_back: Vec::new(),
            bench_world: headless.map_or(0, |o| o.bench_world),
            bench_lights: headless.map_or(0, |o| o.bench_lights),
            every_light: headless.is_some_and(|o| o.every_light),
            hour: headless.and_then(|o| o.hour),
            day_minutes: headless.and_then(|o| o.day_minutes),
            renderer,
            asset_manager,
            game_world,
            skinning,
            game_loop: GameLoop::new(),
            debug_view: headless.map_or(DebugView::None, |o| o.debug_view),
            draw_list: DrawList::forcing(headless.and_then(|o| o.level)),
            plankton_emitter_buffer: Vec::with_capacity(32),
            schedule,
            plugin_set,
            node_registry,
            components,
            frame_number: 0,
            render_thread: Some(render_thread),
            net,
            #[cfg(feature = "hud")]
            hud,
            #[cfg(not(feature = "hud"))]
            net_title_status: String::new(),
            materials,
            world_streamer,
            offset,
            collision: CollisionWorld::new(),
            failed_meshes: HashSet::new(),
            material_errors: Vec::new(),
            outdoor_light: Default::default(),
            probes: None,
            local_lights: Default::default(),
            world_ready: false,
            stress_anim: bench_flags.stress_anim,
            fly,
            smoke: crate::smoke::Smoke::from_args(&args),
            bench: bench_flags
                .bench_secs
                .map(|s| crate::bench::BenchRun::new(s, bench_flags.stress_anim)),
            cursor_released: true,
            offline_scene,
        };
        // D4: mouse look from the first frame; bench runs are unattended.
        let unattended = bench_flags.bench_secs.is_some() || smoke || app.fly.is_some();
        if !unattended && app.output.window().is_some() {
            app.set_cursor_captured(true);
        }
        if app.net.is_none() {
            let scene = app.offline_scene.clone();
            app.load_world(&scene)?;
        } else {
            println!("standalone: waiting for server world scene");
        }
        Ok(app)
    }

    /// Load a world into the (empty) ECS: scene + streaming manifest +
    /// physics registration + transform propagation + mesh/material
    /// resolution. Net sessions call this deferred, once the server has
    /// announced its scene (M9.6); offline runs call it at startup.
    ///
    /// With a window a scene that fails to load gives way to the test world;
    /// headless and in a smoke run that is an error, since the wrong world would
    /// pass for a good one.
    fn load_world(&mut self, scene_relative: &str) -> Result<(), Box<dyn std::error::Error>> {
        let unattended = self.output.is_headless() || self.smoke.is_some() || self.fly.is_some();
        let world = self.game_world.hecs_mut();
        let scene_loaded =
            match game_setup::load_or_create_scene(&self.components, world, scene_relative) {
                Ok(None) if unattended => {
                    return Err(format!("'{scene_relative}' is not in the game's content").into());
                }
                Ok(loaded) => loaded.is_some(),
                Err(e) if unattended => {
                    return Err(format!("--scene: '{scene_relative}' failed to load: {e}").into());
                }
                Err(e) => {
                    println!("standalone: failed to load '{scene_relative}': {e}");
                    false
                }
            };

        // A package has it in its pak.
        #[cfg(feature = "asset-disk")]
        if scene_loaded && asset_source::content_root_path().is_some() {
            match cook::collision::cook(&AssetFiles::game(), scene_relative, &|_| {}) {
                Ok(cooked) => {
                    for missing in &cooked.missing {
                        println!("standalone: collision: could not read {missing}");
                    }
                    cooked.use_it();
                }
                Err(e) => println!("standalone: {e}"),
            }
        }
        let report = self.world_streamer.load_for_scene(scene_relative);
        if let Some(reason) = &report.disabled {
            eprintln!("standalone: world streaming inert: {reason}");
        }
        if self.flight_second().is_some() && !self.world_streamer.is_active() {
            return Err(format!("'{scene_relative}' has no world to fly over").into());
        }
        for w in &report.warnings {
            eprintln!("standalone: world manifest warning: {w}");
        }

        if !scene_loaded {
            game_setup::spawn_physics_test_objects(self.game_world.hecs_mut());
        }

        // Task 41.5 P0: stress characters spawn before mesh/material
        // resolution below so their paths resolve with the scene's.
        if self.stress_anim > 0 {
            crate::bench::spawn_stress_characters(self.game_world.hecs_mut(), self.stress_anim);
        }
        if self.bench_world > 0 {
            let world = self.game_world.hecs_mut();
            crate::bench_world::spawn(world, &self.asset_manager, self.bench_world)?;
        }
        if self.bench_lights > 0 {
            let world = self.game_world.hecs_mut();
            crate::bench_world::spawn_lights(world, self.bench_lights, self.bench_world);
        }
        if let Some(hour) = self.hour {
            let world = self.game_world.hecs();
            let sky = sky::sky_entity(world).and_then(|e| world.get::<&mut Sky>(e).ok());
            let mut sky = sky.ok_or(format!("--hour: '{scene_relative}' has no Sky"))?;
            sky.hour = hour;
            if let Some(day_minutes) = self.day_minutes {
                sky.day_minutes = day_minutes;
            }
        }
        crate::world_setup::move_scene(self.game_world.hecs_mut(), self.offset);
        // For a scene without a camera.
        self.renderer.camera_3d.position += self.offset.extend(0.0);

        // Content moment (39.8 ruling §5.5): physics registration + plugin
        // `on_world_loaded`. A shipped game treats a failure here as fatal.
        crate::world_population::abort_on_failures(
            &crate::world_population::after_world_populated(
                &mut self.game_world,
                &mut self.plugin_set,
            ),
        );

        let mut transform_cache = self
            .game_world
            .resources_mut()
            .remove::<TransformCache>()
            .unwrap_or_default();
        transform_cache.propagate(self.game_world.hecs_mut());
        self.game_world.resources_mut().insert(transform_cache);
        // The first frame streams and animates around it before it draws.
        self.place_camera();

        // Beside the meshes and the textures, and before the first picture.
        let scene = game_setup::scene_file(scene_relative)
            .filter(|_| scene_loaded && self.post_processing.indirect_light);
        let (camera, offset) = (self.renderer.camera_3d.position, self.offset);
        let has_props = !self.world_streamer.no_props;
        let capture = scene.map(|scene| {
            let scene = scene.to_string();
            std::thread::spawn(move || {
                probes::of_scene(&AssetFiles::game(), &scene, camera, offset, has_props)
            })
        });
        self.resolve_meshes();
        self.resolve_materials();
        self.probes = None;
        match capture.map(|it| it.join()) {
            Some(Ok(Ok(captured))) => {
                for missing in &captured.missing {
                    println!("standalone: indirect light: could not read {missing}");
                }
                self.probes = (!captured.cells.is_empty()).then_some(captured.cells);
            }
            Some(Ok(Err(e))) => println!("standalone: no indirect light: {e}"),
            // It has said why.
            Some(Err(_)) => println!("standalone: no indirect light"),
            None => {}
        }
        self.world_ready = true;
        Ok(())
    }

    fn unresolved_meshes(&self, known: &HashSet<String>) -> HashSet<String> {
        let meshes = self.asset_manager.meshes.read();
        crate::asset_resolve::unresolved_meshes(self.game_world.hecs(), &meshes, known)
    }

    /// Load the meshes that entities name and nobody loaded yet.
    fn resolve_meshes(&mut self) {
        let errors = crate::asset_resolve::resolve_mesh_paths(
            self.game_world.hecs_mut(),
            &self.asset_manager,
            &mut Default::default(),
        );
        for error in errors {
            eprintln!("{error}");
        }
        self.failed_meshes = self.unresolved_meshes(&HashSet::new());
    }

    /// In every frame, for the materials that nothing names any more leave after some.
    fn resolve_materials(&mut self) {
        let errors = crate::asset_resolve::resolve_materials(
            self.game_world.hecs(),
            (self.world_streamer.prop_materials()).chain(self.world_streamer.paint_materials()),
            &self.asset_manager,
            &mut self.materials,
        );
        let last = std::mem::replace(&mut self.material_errors, errors);
        for error in self.material_errors.iter().filter(|e| !last.contains(e)) {
            eprintln!("{error}");
        }
    }

    /// `--late`: from when it is there, a cell is drawn without its material for a while.
    fn hold_back_textures(&mut self) {
        let Some(fault) = &mut self.world_streamer.fault else {
            return;
        };
        let cell = fault.cell;
        let cells = self.game_world.hecs_mut();
        let mut cells = cells.query::<(&StreamedGround, &mut MeshRenderer)>();
        let found = cells.iter().find(|(_, (it, _))| it.0 == Piece::Cell(cell));
        let Some((_, (_, renderer))) = found else {
            return;
        };
        if fault.holds_back(Part::Textures, cell) {
            if !renderer.material_paths.is_empty() {
                self.held_back = std::mem::take(&mut renderer.material_paths);
            }
        } else if !self.held_back.is_empty() {
            renderer.material_paths = std::mem::take(&mut self.held_back);
        }
    }

    /// While a net session is world-less: load the server-announced scene as
    /// soon as it arrives; if the scene is not in local content, refuse
    /// (disconnect) and fall back offline; if the connection dies first
    /// (handshake timeout, refusal), fall back offline.
    fn poll_deferred_world(&mut self) {
        enum Decision {
            Wait,
            Load(String),
            MissingScene(String),
            Offline,
        }
        let decision = match &self.net {
            Some(net) => match net.world_scene() {
                Some(scene) if asset_source::exists(scene) => Decision::Load(scene.to_string()),
                Some(scene) => Decision::MissingScene(scene.to_string()),
                None if net.is_disconnected() => Decision::Offline,
                None => Decision::Wait,
            },
            None => Decision::Offline,
        };
        let scene = match decision {
            Decision::Wait => return,
            Decision::Load(scene) => {
                println!("standalone: loading server world '{scene}'");
                scene
            }
            Decision::MissingScene(scene) => {
                println!(
                    "standalone: server world '{scene}' missing from local content; \
                     disconnecting (client build too old?)"
                );
                if let Some(net) = &mut self.net {
                    net.refuse_world();
                }
                self.offline_scene.clone()
            }
            Decision::Offline => {
                println!("standalone: no server world (connection failed); loading offline scene");
                self.offline_scene.clone()
            }
        };
        // Only a headless run refuses a world, and it has no net session.
        if let Err(e) = self.load_world(&scene) {
            eprintln!("standalone: {e}");
        }
    }

    /// Puts the renderer's camera where this frame is seen from, and returns the entity
    /// that has it.
    fn place_camera(&mut self) -> Option<hecs::Entity> {
        let size = self.output.size();
        let cache = self
            .game_world
            .resource::<TransformCache>()
            .expect("TransformCache resource missing");
        let entity = Self::sync_camera_from_ecs(
            &mut self.renderer,
            self.game_world.hecs(),
            cache,
            size.width as f32,
            size.height as f32,
        );
        if let Some((path, dt)) = &self.camera_path {
            let (from, to) = path.at(self.frame_number as f32 * dt);
            let camera = &mut self.renderer.camera_3d;
            camera.look_at(from, to);
            // The direction was worked out where the numbers are small.
            camera.position += self.offset.extend(0.0);
        }
        if let (Some(second), Some(world)) = (self.flight_second(), self.world_streamer.world()) {
            let (position, direction) = flight::camera(second, world.ground.heights());
            let camera = &mut self.renderer.camera_3d;
            camera.position = position + self.offset.extend(0.0);
            camera.direction = direction;
        }
        entity
    }

    /// Where on the fixed path over the big world this frame is, if it is flown.
    fn flight_second(&self) -> Option<f32> {
        let of_steps = |(from, dt)| from + self.frame_number as f32 * dt;
        let by_clock = self.fly.as_ref().map(|fly| fly.second());
        by_clock.or(self.flight.map(of_steps))
    }

    fn sync_camera_from_ecs(
        renderer: &mut Renderer,
        world: &hecs::World,
        cache: &TransformCache,
        width: f32,
        height: f32,
    ) -> Option<hecs::Entity> {
        let entity = rust_engine::engine::camera::active_camera(world)?;
        let camera = world.get::<&Camera>(entity).ok()?;
        let world_mat = cache.get_world(entity);

        let pos = world_mat.w_axis.truncate();
        let forward = world_mat.x_axis.truncate();

        renderer.camera_3d.position = pos;
        renderer.camera_3d.direction = forward.normalize_or(glam::Vec3::X);
        renderer.camera_3d.fov = camera.fov.to_radians();
        renderer.camera_3d.near = camera.near;
        renderer.camera_3d.far = camera.far;
        renderer.camera_3d.set_viewport_size(width, height);
        Some(entity)
    }

    pub fn begin_frame(&mut self) {
        self.output.begin_frame();
        puffin::GlobalProfiler::lock().new_frame();
        #[cfg(feature = "tracy")]
        tracy_client::Client::running().map(|c| c.frame_mark());
        if let Some(gp) = self.game_world.resource_mut::<GamepadState>() {
            gp.update();
        }
        self.game_world.begin_frame();
    }

    pub fn end_frame(&mut self) {
        if let Some(im) = self.game_world.resource_mut::<InputManager>() {
            im.clear_transient_state();
        }
    }

    pub fn update(&mut self) {
        let delta_time = self.game_loop.tick();
        world_setup::start_frame(&mut self.game_world, delta_time);

        if let Some(net) = &mut self.net {
            net.update(&mut self.game_world);
            // With the HUD the status lives in the connection chip; the
            // title keeps only the app name.
            #[cfg(not(feature = "hud"))]
            {
                let status = net.status_line();
                if status != self.net_title_status {
                    if let Some(window) = self.output.window() {
                        window.set_title(&format!("Rust Game Engine — {status}"));
                    }
                    self.net_title_status = status;
                }
            }
        }
        if !self.world_ready {
            self.poll_deferred_world();
        }
        if let Some(fly) = &mut self.fly {
            fly.begin_frame();
        }
        if self.flight_second().is_some() {
            // The world is to be there around this frame's camera, not the last one's.
            self.place_camera();
        }
        let start = self.fly.is_some().then(Instant::now);
        self.update_world_streaming();
        self.has_streamed(start);
        self.hold_back_textures();

        // Task 41.5 P4: the previous frame's camera feeds animation
        // significance bucketing (the same camera the
        // mesh path culls with; absent ⇒ machines evaluate at full rate).
        {
            use rust_engine::engine::animation::graph::AnimViewInfo;
            let cam = &self.renderer.camera_3d;
            self.game_world.resources_mut().insert(AnimViewInfo {
                camera_pos: cam.position,
                frustum: cam.relative_frustum(),
            });
        }

        self.game_world.run_schedule(&mut self.schedule);

        // Net players and graph prefabs appear after the scene was loaded. Last, so
        // that what this frame spawned is loaded before it is drawn.
        if self.world_ready {
            if !self.unresolved_meshes(&self.failed_meshes).is_empty() {
                self.resolve_meshes();
            }
            let start = self.fly.is_some().then(Instant::now);
            self.resolve_materials();
            self.has_streamed(start);
        }
    }

    fn has_streamed(&mut self, start: Option<Instant>) {
        if let (Some(fly), Some(start)) = (&mut self.fly, start) {
            fly.streamed(start);
        }
    }

    /// Per-frame world streaming around the predicted local player (camera
    /// as fallback until in world). Inert for manifest-less scenes.
    fn update_world_streaming(&mut self) {
        if !self.world_streamer.is_active() {
            return;
        }
        let center = self
            .net
            .as_ref()
            .and_then(|n| n.local_pos())
            .unwrap_or(self.renderer.camera_3d.position);
        let travel = self.smoke.as_ref().map(|smoke| smoke.travel());
        let travel = travel.unwrap_or_default();
        let mut camera = self.renderer.camera_3d.view();
        camera.position += travel;
        let views = render_loop::streaming_views(
            self.game_world.hecs(),
            &camera,
            self.output.size().height as f32,
            &self.shadows,
        );
        let geometry = self.renderer.gpu.geometry.clone();
        let mut meshes = self.asset_manager.meshes.write();
        let mut ctx = StreamingCtx {
            world: self.game_world.hecs_mut(),
            meshes: &mut meshes,
            geometry: &geometry,
            collision: &mut self.collision,
        };
        let output = self
            .world_streamer
            .update_streaming(center + travel, &views, &mut ctx);
        if let Some(smoke) = &mut self.smoke {
            smoke.streamed(self.world_streamer.shown_cells().collect());
            if let Some(why) = self.world_streamer.recent_warnings().next() {
                smoke.fail(format!("streamer: {why}"));
            }
        }
        if let Some(physics) = self.game_world.resource_mut::<PhysicsWorld>() {
            self.world_streamer.lay_ground(physics);
        }
        if let Some(event) = output.zone_changed {
            println!(
                "standalone: zone changed: {:?} -> {:?}",
                event.previous, event.current
            );
        }
    }

    /// D4: capture (confine, else lock, else give up) hides the cursor and
    /// switches the `look` axis to raw motion; release undoes all three.
    /// Same behaviour as the editor's Play-mode F1 toggle.
    pub fn set_cursor_captured(&mut self, captured: bool) {
        let Some(window) = self.output.window() else {
            return;
        };
        let mode = if captured {
            [CursorGrabMode::Confined, CursorGrabMode::Locked]
                .into_iter()
                .find(|m| window.set_cursor_grab(*m).is_ok())
        } else {
            None
        };
        if mode.is_none() {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
        }
        // Only a successful grab counts as captured; otherwise the cursor
        // would vanish while still free to leave the window.
        let captured = captured && mode.is_some();
        window.set_cursor_visible(!captured);
        if let Some(im) = self.game_world.resource_mut::<InputManager>() {
            im.set_use_raw_mouse(captured);
        }
        self.cursor_released = !captured;
    }

    /// What the window reports. Input is converted and handled in
    /// [`handle_input`](Self::handle_input); the rest is handled here.
    pub fn handle_window_event(&mut self, event: &WindowEvent) {
        #[cfg(feature = "hud")]
        if let WindowEvent::Resized(new_size) = event {
            self.hud
                .set_screen_size(new_size.width as f32, new_size.height as f32);
        }
        if let Some(input) = HostInput::from_window_event(event) {
            self.handle_input(&input);
        }
    }

    /// Input from the window or from a replay. The HUD takes none: it has
    /// no interactive widget.
    pub fn handle_input(&mut self, input: &HostInput) {
        // D4: Escape toggles cursor release / recapture.
        if let HostInput::Key {
            physical: Some(KeyCode::Escape),
            pressed: true,
            repeat: false,
            ..
        } = input
        {
            let recapture = self.cursor_released;
            self.set_cursor_captured(recapture);
        }
        // Raw motion feeds the `look` axis while the cursor is captured.
        if let Some(im) = self.game_world.resource_mut::<InputManager>() {
            im.handle_host_input(input);
        }
    }

    pub fn render(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        // Poll render thread events
        if let Some(ref rt) = self.render_thread {
            for event in rt.poll_events() {
                match &event {
                    rust_engine::engine::rendering::frame_packet::RenderEvent::SwapchainRecreated { dimensions } => {
                        self.renderer.camera_3d.set_viewport_size(
                            dimensions[0] as f32,
                            dimensions[1] as f32,
                        );
                        if let Some(smoke) = &mut self.smoke {
                            smoke.swapchain_recreated(*dimensions);
                        }
                    }
                    rust_engine::engine::rendering::frame_packet::RenderEvent::RenderError { message } => {
                        // eprintln — no logger installed, log:: is invisible.
                        eprintln!("standalone: render thread error: {}", message);
                    }
                    _ => {}
                }
            }
        }

        let size = self.output.size();
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }

        let shot = Shot {
            cut: self.game_world.camera_cut_id(),
            camera: self.place_camera(),
        };

        let is_checked = self.output.checks(self.frame_number);
        // What a flight's frame lacks is looked up in it.
        let is_judged = self.flight_second().is_some() && (self.fly.is_some() || is_checked);
        let tc = self
            .game_world
            .resource::<TransformCache>()
            .expect("TransformCache resource missing");
        let paint = self.world_streamer.frame_paint(&self.materials);
        let prepared = render_loop::prepare_mesh_data(
            self.game_world.hecs(),
            &self.asset_manager,
            tc,
            &mut self.skinning,
            self.frame_number,
            &self.materials,
            &mut self.draw_list,
            is_checked,
            is_judged,
            &Default::default(),
            paint.as_ref(),
        )?;
        let (light_data, sky) = self.outdoor_light.prepare(self.game_world.hecs());

        {
            let tc = self
                .game_world
                .resource::<TransformCache>()
                .expect("TransformCache resource missing");
            let dt = self.game_loop.delta();
            render_loop::prepare_plankton_data(
                self.game_world.hecs(),
                &mut self.plankton_emitter_buffer,
                tc,
                dt,
            );
        }

        let debug_draw_data = rust_engine::engine::debug_draw::DebugDrawData::empty();

        let mut packet = FramePacket::build_standalone(
            prepared.meshes,
            self.materials.table().clone(),
            light_data,
            self.renderer.camera_3d.view(),
            false,
            debug_draw_data,
            [size.width, size.height],
            self.frame_number,
            std::mem::take(&mut self.plankton_emitter_buffer),
        );
        packet.shot = shot;
        packet.sky = sky;
        packet.probes = self.probes.clone();
        packet.palette = Some(prepared.palette);
        packet.cull_check = prepared.cull_check;
        packet.paint = paint;
        packet.props =
            (self.world_streamer).frame_props(self.draw_list.forced_level, &self.materials)?;
        let (lights, warning) = self.local_lights.gather(
            self.game_world.hecs(),
            self.game_world
                .resource::<TransformCache>()
                .expect("TransformCache resource missing"),
            packet.camera.position,
        );
        packet.local_lights = lights;
        packet.every_light = self.every_light;
        if let Some(message) = warning {
            eprintln!("render: {message}");
        }
        packet.post_processing = self.post_processing.clone();
        if let Some(smoke) = &self.smoke {
            packet.post_processing.render_scale_percent = smoke.render_scale_percent();
        }
        packet.shadows = self.shadows.clone();
        packet.debug_view = self.debug_view;
        self.frame_number += 1;

        #[cfg(feature = "hud")]
        {
            let state = self.net.as_mut().map(|n| n.hud_state());
            let out = self.hud.layout(|ui| crate::hud::draw(ui, state.as_ref()));
            packet.crusty_paint = Some(out.paint);
        }

        let camera = packet.camera.position - self.offset.extend(0.0);
        let seen = match self.world_streamer.world() {
            Some(world) if is_judged => Some(crate::headless::Seen {
                camera: camera.into(),
                missing: detail::missing(
                    camera,
                    &prepared.ground,
                    self.collision.store(),
                    &self
                        .world_streamer
                        .without_props(packet.props.as_ref(), &self.materials),
                ),
                uncovered: detail::uncovered(&prepared.ground, &world.manifest.sectors),
                waiting: self.world_streamer.waiting_sectors(),
            }),
            _ => None,
        };
        let frame_number = packet.frame_number;
        if let Some(ref rt) = self.render_thread {
            let sent = rt.send(packet);
            if let Err(e) = &sent {
                log::error!("standalone: failed to send frame packet: {}", e);
            }
            match (&mut self.fly, seen) {
                (Some(fly), Some(seen)) => {
                    sent.map_err(|e| e.to_string())?;
                    fly.end_frame(seen);
                }
                (_, seen) => self.output.record_finished(rt, frame_number, seen)?,
            }
        }

        if let Some(bench) = &mut self.bench {
            bench.end_frame(self.game_loop.delta_ms());
        }

        Ok(())
    }

    /// Headless: write `counters.json` and stop the render thread.
    pub fn finish_headless(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        self.render_thread = None;
        self.output.finish()
    }

    /// True once `--bench-secs` wrote its baseline file — the event loop
    /// exits cleanly (code 0).
    pub fn bench_finished(&self) -> bool {
        self.bench.as_ref().is_some_and(|b| b.finished())
    }

    /// `--fly`: a frame was run, and rendered or failed with `frame`'s error. True when the
    /// event loop should end.
    pub fn fly_step(&mut self, window: &winit::window::Window, frame: Result<(), String>) -> bool {
        let Some(fly) = &mut self.fly else {
            return false;
        };
        // One that is minimised may keep its size.
        let size = match window.is_minimized() {
            Some(true) => Default::default(),
            _ => window.inner_size(),
        };
        let rendered = crate::smoke::Rendered::of(self.render_thread.as_ref());
        fly.step(frame, size, &rendered)
    }

    /// `--fly`: writes its file, once the event loop has ended, or says why it cannot. It
    /// stops the render thread, which still has frames then.
    pub fn fly_finish(&mut self) -> Result<(), String> {
        let Some(fly) = &self.fly else {
            return Ok(());
        };
        if let Some(thread) = &mut self.render_thread {
            thread.shutdown();
        }
        fly.finish(&crate::smoke::Rendered::of(self.render_thread.as_ref()))
    }

    /// `--smoke`: a frame was run, and rendered or failed with `frame`'s
    /// error. True when the run is over and the event loop should end.
    pub fn smoke_step(
        &mut self,
        window: &winit::window::Window,
        frame: Result<(), String>,
    ) -> bool {
        let thread = self.render_thread.as_ref();
        let run = self.smoke.as_mut();
        run.is_some_and(|run| run.step(window, frame, thread))
    }

    /// `--smoke`: how the run went, once the event loop has ended. It
    /// stops the render thread. `None` without `--smoke`.
    pub fn smoke_finish(
        &mut self,
        window: &winit::window::Window,
    ) -> Option<Result<String, String>> {
        let thread = self.render_thread.as_mut();
        let run = self.smoke.as_ref();
        run.map(|run| run.finish(window, thread))
    }
}

impl crate::replay::Host for StandaloneApp {
    fn input(&mut self, input: &HostInput) {
        self.handle_input(input);
    }

    /// Through the game camera, onto the whole frame.
    fn world_point(&self, world: [f32; 3]) -> Result<[f32; 2], String> {
        let size = self.output.size();
        rust_engine::engine::camera::world_to_screen(
            &self.renderer.camera_3d.view(),
            world.into(),
            [0.0, 0.0, size.width as f32, size.height as f32],
        )
        .map_err(|why| why.to_string())
    }

    fn counter(&self, name: &str) -> Option<u64> {
        self.output.counter(name)
    }

    fn gui(&self) -> Option<&crate::replay::Gui> {
        #[cfg(feature = "hud")]
        return Some(&self.hud);
        #[cfg(not(feature = "hud"))]
        None
    }

    fn gui_mut(&mut self) -> Option<&mut crate::replay::Gui> {
        #[cfg(feature = "hud")]
        return Some(&mut self.hud);
        #[cfg(not(feature = "hud"))]
        None
    }
}
