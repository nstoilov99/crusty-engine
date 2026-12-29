//! Standalone game application (no editor UI)
//!
//! Runs the game with direct swapchain rendering, no UI, no editor panels.

use super::{game_setup, render_loop};
use rust_engine::assets::AssetManager;
use rust_engine::engine::animation::AnimationUpdateSystem;
use rust_engine::engine::camera::{CameraView, Shot};
use rust_engine::engine::collision::CollisionWorld;
use rust_engine::engine::ecs::components::{Camera, Sky, Transform};
use rust_engine::engine::ecs::game_world::GameWorld;
use rust_engine::engine::ecs::hierarchy::{Parent, TransformCache, TransformPropagationSystem};
use rust_engine::engine::ecs::resources::{EditorState, PlayMode, Time};
use rust_engine::engine::ecs::schedule::Schedule;
use rust_engine::engine::ecs::sky::{self, SkyClockSystem};
use rust_engine::engine::input::action_state::ActionState;
use rust_engine::engine::input::enhanced_defaults::default_action_set;
use rust_engine::engine::input::enhanced_serialization;
use rust_engine::engine::input::event::InputEvent;
use rust_engine::engine::input::gamepad::GamepadState;
use rust_engine::engine::input::host_input::HostInput;
use rust_engine::engine::input::serialization;
use rust_engine::engine::input::subsystem::{EnhancedInputSystem, InputSubsystem};
use rust_engine::engine::physics::PhysicsWorld;
use rust_engine::engine::rendering::frame_packet::FramePacket;
use rust_engine::engine::rendering::render_thread::{RenderThread, RenderThreadConfig};
use rust_engine::engine::rendering::rendering_3d::DebugView;
use rust_engine::engine::rendering::rendering_3d::{DrawList, MaterialStore, SkinningBackend};
use rust_engine::engine::world::{StreamingCtx, WorldStreamer};
use rust_engine::{GameLoop, InputManager, Renderer};
use std::collections::HashSet;
use std::sync::Arc;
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
    /// `--offset`.
    offset: glam::Vec2,
    pub renderer: Renderer,
    pub asset_manager: Arc<AssetManager>,
    pub game_world: GameWorld,
    pub skinning: SkinningBackend,
    pub game_loop: GameLoop,
    debug_view: DebugView,
    pub _camera_distance: f32,
    pub _mesh_indices: Vec<usize>,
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
    /// What was still missing after the last [`Self::resolve_assets`], so that no
    /// frame tries it again.
    failed_paths: HashSet<String>,
    outdoor_light: render_loop::OutdoorLight,
    local_lights: render_loop::LocalLightGather,
    /// M4 runtime streaming (net play on the greybox world); inert for
    /// manifest-less scenes.
    world_streamer: WorldStreamer,
    /// Streamed collision chunks (visual/debug parity; prediction keeps its
    /// own full `ChunkStore`).
    collision: CollisionWorld,
    /// False while a net session waits for the server-announced scene.
    world_ready: bool,
    plane_mesh_index: usize,
    cube_mesh_index: usize,
    /// Task 41.5 P0: `--stress-anim N` — characters spawned at world load.
    stress_anim: usize,
    /// Task 41.5 P0: `--bench-secs S` — per-frame metric collector.
    bench: Option<crate::bench::BenchRun>,
    /// `--smoke`: the run that is watching this window, if one is.
    smoke: Option<crate::smoke::Smoke>,
    /// Task 41.6 D4: true while Escape has released the cursor.
    cursor_released: bool,
    /// Task 41.6 D10: the offline / fallback scene, `--scene <content-relative
    /// path>` or [`OFFLINE_SCENE`].
    offline_scene: String,
}

/// Default offline / fallback scene.
const OFFLINE_SCENE: &str = "scenes/main.scene";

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
        // Headless: `run_headless` has checked that the scene exists. With a
        // window a missing scene falls back to a test world (`load_world`).
        let offline_scene = match headless {
            Some(options) => options.scene.clone(),
            None => crate::bench::arg_value(&args, "--scene"),
        }
        .unwrap_or_else(|| OFFLINE_SCENE.to_string());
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

        let (mesh_indices, plane_mesh_index, cube_mesh_index) =
            game_setup::load_assets(&asset_manager)?;

        let mut game_world = GameWorld::new();

        // Force PlayMode::Playing so RunIfPlaying always returns true
        if let Some(state) = game_world.resource_mut::<EditorState>() {
            state.play_mode = PlayMode::Playing;
        }

        // M9.6: the server announces the scene it simulates (`Config.world_scene`),
        // so a net session starts sceneless and loads the world once the
        // handshake delivers it (`load_world` below). Offline runs load the
        // demo scene right after construction.
        // A smoke run is as unattended as a headless one: it waits for no
        // server, and it leaves the mouse of whoever is at the desk alone.
        let smoke = crate::smoke::requested(&args);
        let net = if headless.is_some() || smoke {
            None
        } else {
            crate::net::NetSession::from_args_or_config(&args)
        };

        game_world.resources_mut().insert(PhysicsWorld::new());
        game_world.resources_mut().insert(TransformCache::new());
        game_world.resources_mut().insert(InputManager::new());
        // Enhanced input system
        let action_set = enhanced_serialization::load_action_set(
            &enhanced_serialization::default_action_set_path(),
        )
        .or_else(|| {
            serialization::load_action_map(&serialization::default_bindings_path())
                .map(|legacy| enhanced_serialization::migrate_legacy_action_map(&legacy))
        })
        .unwrap_or_else(default_action_set);
        let mut subsystem = InputSubsystem::new(action_set);
        subsystem.add_context("global");
        subsystem.add_context("gameplay");
        game_world.resources_mut().insert(subsystem);
        game_world.resources_mut().insert(ActionState::new());
        game_world
            .resources_mut()
            .insert(rust_engine::engine::ecs::events::Events::<InputEvent>::new());
        // A connected pad would feed a headless run input it did not ask for.
        if headless.is_none() {
            if let Some(gamepad_state) = GamepadState::try_new() {
                game_world.resources_mut().insert(gamepad_state);
            }
        }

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
            EnhancedInputSystem,
            EnhancedInputSystem::stage(),
            EnhancedInputSystem::descriptor(),
        );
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
            use rust_engine::engine::animation::graph::{
                AnimClipCache, AnimGraphPlanCache, AnimGraphSystem, BlendSpaceCache, DiskAnimAssets,
            };
            game_world.resources_mut().insert(AnimGraphPlanCache::new());
            game_world.resources_mut().insert(AnimClipCache::new());
            game_world.resources_mut().insert(BlendSpaceCache::new());
            // Task 41.5 P6: foot placement feeds IK targets from ground
            // raycasts — serial, immediately before the graph system.
            schedule.add_system_described(
                rust_engine::engine::animation::FootPlacementSystem,
                rust_engine::engine::animation::FootPlacementSystem::stage(),
                rust_engine::engine::animation::FootPlacementSystem::descriptor(),
            );
            let system = AnimGraphSystem::new(Box::new(DiskAnimAssets {
                content_root: rust_engine::engine::assets::content_root::content_root(),
            }));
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
        // before their transforms are propagated. Exports resolve plugin
        // activation at build time, so there is no manifest filter here.
        let mut node_registry = rust_engine::engine::node_graph::NodeRegistry::new();
        plugin_set.build_all(
            rust_engine::engine::plugins::PluginTargets {
                schedule: &mut schedule,
                resources: game_world.resources_mut(),
                node_registry: &mut node_registry,
            },
            None,
        );

        // The registry becomes shared *after* the plugins have filled it:
        // building needs `&mut`, and the graph runner needs a read-only view
        // from inside a system. An `Arc` gives both without a second copy that
        // could drift — nothing mutates it afterwards, because plugin
        // activation is restart-only (39.8).
        let node_registry = std::sync::Arc::new(node_registry);
        game_world
            .resources_mut()
            .insert(std::sync::Arc::clone(&node_registry));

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
        let preset = headless.and_then(|options| options.preset.as_ref());
        let (post_processing, shadows) = preset
            .map(|(_, preset)| (preset.post_processing.clone(), preset.shadows.clone()))
            .unwrap_or_default();
        let camera_path = match headless.and_then(|o| Some((o.camera_path.as_ref()?, o.dt))) {
            Some((file, dt)) => Some((crate::camera_path::CameraPath::load(file)?, dt)),
            None => None,
        };

        let mut app = Self {
            output: start.into_output(&renderer),
            post_processing,
            shadows,
            camera_path,
            bench_world: headless.map_or(0, |o| o.bench_world),
            bench_lights: headless.map_or(0, |o| o.bench_lights),
            every_light: headless.is_some_and(|o| o.every_light),
            hour: headless.and_then(|o| o.hour),
            day_minutes: headless.and_then(|o| o.day_minutes),
            offset: headless.map_or(glam::Vec2::ZERO, |o| o.offset),
            renderer,
            asset_manager,
            game_world,
            skinning,
            game_loop: GameLoop::new(),
            debug_view: headless.map_or(DebugView::None, |o| o.debug_view),
            _camera_distance: 5.0,
            _mesh_indices: mesh_indices,
            draw_list: DrawList::default(),
            plankton_emitter_buffer: Vec::with_capacity(32),
            schedule,
            plugin_set,
            node_registry,
            frame_number: 0,
            render_thread: Some(render_thread),
            net,
            #[cfg(feature = "hud")]
            hud,
            #[cfg(not(feature = "hud"))]
            net_title_status: String::new(),
            materials,
            world_streamer,
            collision: CollisionWorld::new(),
            failed_paths: HashSet::new(),
            outdoor_light: Default::default(),
            local_lights: Default::default(),
            world_ready: false,
            plane_mesh_index,
            cube_mesh_index,
            stress_anim: bench_flags.stress_anim,
            smoke: crate::smoke::Smoke::from_args(&args),
            bench: bench_flags
                .bench_secs
                .map(|s| crate::bench::BenchRun::new(s, bench_flags.stress_anim)),
            cursor_released: true,
            offline_scene,
        };
        // D4: mouse look from the first frame; bench runs are unattended.
        if bench_flags.bench_secs.is_none() && !smoke && app.output.window().is_some() {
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
    /// headless that is an error, since a capture of the wrong world would
    /// pass for a good one.
    fn load_world(&mut self, scene_relative: &str) -> Result<(), Box<dyn std::error::Error>> {
        let scene_loaded = match game_setup::load_or_create_scene(
            self.game_world.hecs_mut(),
            self._mesh_indices[0],
            scene_relative,
        ) {
            Ok((name, _roots)) => name.is_some(),
            Err(e) if self.output.is_headless() => {
                return Err(format!("--scene: '{scene_relative}' failed to load: {e}").into());
            }
            Err(e) => {
                println!("standalone: failed to load '{scene_relative}': {e}");
                false
            }
        };

        let report = self.world_streamer.load_for_scene(scene_relative);
        if let Some(reason) = &report.disabled {
            println!("standalone: world streaming inert: {reason}");
        }
        for w in &report.warnings {
            println!("standalone: world manifest warning: {w}");
        }

        if !scene_loaded {
            game_setup::spawn_physics_test_objects(
                self.game_world.hecs_mut(),
                self.plane_mesh_index,
                self.cube_mesh_index,
            );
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
        if self.offset != glam::Vec2::ZERO {
            // Its cells are baked where they stand.
            if report.disabled.is_none() {
                return Err("--offset: cannot move a scene that streams its cells".into());
            }
            move_scene(self.game_world.hecs_mut(), self.offset);
        }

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

        self.resolve_assets();
        self.world_ready = true;
        Ok(())
    }

    fn unresolved_paths(&self, known: &HashSet<String>) -> HashSet<String> {
        let meshes = self.asset_manager.meshes.read();
        crate::asset_resolve::unresolved_paths(
            self.game_world.hecs(),
            &meshes,
            |path| self.materials.is_current(path),
            known,
        )
    }

    /// Load the meshes and materials that entities name and nobody loaded yet.
    fn resolve_assets(&mut self) {
        crate::asset_resolve::resolve_mesh_paths(self.game_world.hecs_mut(), &self.asset_manager);
        let errors = crate::asset_resolve::resolve_materials(
            self.game_world.hecs(),
            &self.asset_manager,
            &mut self.materials,
        );
        for error in errors {
            eprintln!("{error}");
        }
        self.failed_paths = self.unresolved_paths(&HashSet::new());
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
                Some(scene) if rust_engine::assets::asset_source::exists(scene) => {
                    Decision::Load(scene.to_string())
                }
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
                    net.disconnect();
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
        renderer.camera_3d.target = pos + forward;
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
        self.update_world_streaming();
        let delta_time = self.game_loop.tick();

        if let Some(time) = self.game_world.resource_mut::<Time>() {
            time.advance(delta_time);
        }

        // Task 41.5 P4: the previous frame's camera feeds animation
        // significance bucketing (the same camera the
        // mesh path culls with; absent ⇒ machines evaluate at full rate).
        {
            use rust_engine::engine::animation::graph::AnimViewInfo;
            let cam = &self.renderer.camera_3d;
            self.game_world.resources_mut().insert(AnimViewInfo {
                camera_pos: cam.position,
                frustum: cam.frustum(),
            });
        }

        self.game_world.run_schedule(&mut self.schedule);

        // Net players and graph prefabs appear after the scene was loaded. Last, so
        // that what this frame spawned is loaded before it is drawn.
        if self.world_ready && !self.unresolved_paths(&self.failed_paths).is_empty() {
            self.resolve_assets();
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
        let center = center + travel.unwrap_or_default();
        let geometry = self.renderer.gpu.geometry.clone();
        let mut meshes = self.asset_manager.meshes.write();
        let mut ctx = StreamingCtx {
            world: self.game_world.hecs_mut(),
            meshes: &mut meshes,
            geometry: &geometry,
            collision: &mut self.collision,
        };
        let output = self.world_streamer.update_streaming(center, &mut ctx);
        if let Some(smoke) = &mut self.smoke {
            smoke.streamed(self.world_streamer.resident_cells());
            if let Some(why) = self.world_streamer.recent_warnings().next() {
                smoke.fail(format!("streamer: {why}"));
            }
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

        let shot = {
            let tc = self
                .game_world
                .resource::<TransformCache>()
                .expect("TransformCache resource missing");
            let camera = Self::sync_camera_from_ecs(
                &mut self.renderer,
                self.game_world.hecs(),
                tc,
                size.width as f32,
                size.height as f32,
            );
            Shot {
                cut: self.game_world.camera_cut_id(),
                camera,
            }
        };
        if let Some((path, dt)) = &self.camera_path {
            let (from, to) = path.at(self.frame_number as f32 * dt);
            self.renderer.camera_3d.position = from;
            self.renderer.camera_3d.target = to;
        }

        let tc = self
            .game_world
            .resource::<TransformCache>()
            .expect("TransformCache resource missing");
        let prepared = render_loop::prepare_mesh_data(
            self.game_world.hecs(),
            &self.asset_manager,
            tc,
            &mut self.skinning,
            self.frame_number,
            &self.materials,
            &mut self.draw_list,
            self.output.captures(self.frame_number),
            &Default::default(),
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
            CameraView {
                shot,
                ..self.renderer.camera_3d.view()
            },
            false,
            debug_draw_data,
            [size.width, size.height],
            self.frame_number,
            std::mem::take(&mut self.plankton_emitter_buffer),
        );
        packet.sky = sky;
        packet.palette = Some(prepared.palette);
        packet.cull_check = prepared.cull_check;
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
        packet.shadows = self.shadows.clone();
        packet.debug_view = self.debug_view;
        self.frame_number += 1;

        #[cfg(feature = "hud")]
        {
            let state = self.net.as_mut().map(|n| n.hud_state());
            let out = self.hud.layout(|ui| crate::hud::draw(ui, state.as_ref()));
            packet.crusty_paint = Some(out.paint);
        }

        let frame_number = packet.frame_number;
        if let Some(ref rt) = self.render_thread {
            if let Err(e) = rt.send(packet) {
                log::error!("standalone: failed to send frame packet: {}", e);
            }
            self.output.record_finished(rt, frame_number)?;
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
            self.renderer.camera_3d.view_projection_matrix(),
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

/// `--offset`: move everything that stands on its own; what hangs on it
/// follows.
fn move_scene(world: &mut hecs::World, by: glam::Vec2) {
    for (_, transform) in world.query_mut::<&mut Transform>().without::<&Parent>() {
        transform.position += by.extend(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Vec2, Vec3};

    #[test]
    fn an_offset_moves_roots_and_carries_their_children() {
        let mut world = hecs::World::new();
        let root = world.spawn((Transform::new(Vec3::ONE),));
        let child = world.spawn((Transform::new(Vec3::X), Parent(root)));
        move_scene(&mut world, Vec2::new(4000.0, -8.0));
        let at = |e| world.get::<&Transform>(e).expect("a transform").position;
        assert_eq!(at(root), Vec3::new(4001.0, -7.0, 1.0));
        assert_eq!(at(child), Vec3::X);
    }
}
