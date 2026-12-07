//! Game entry point
//!
//! This is a minimal entry point that delegates to the App struct.
//! All game logic is organized in the game modules.

mod anim_bridge;
#[cfg(feature = "editor")]
mod app;
mod asset_resolve;
mod bench;
mod benchmark_runner;
mod game_setup;
mod headless;
#[cfg(all(not(feature = "editor"), feature = "hud"))]
mod hud;
mod input_handler;
mod interp;
#[cfg(feature = "editor")]
mod listen_server;
mod net;
mod plugin;
mod prediction;
mod render_loop;
mod replay;
mod replication;
mod smoke;
mod systems;
mod world_population;

#[cfg(feature = "editor")]
use app::{App, EditorRuntimeFlags};
#[cfg(feature = "editor")]
use rust_engine::engine::input::action::{GamepadAxisType, GamepadButton, InputSource};
#[cfg(feature = "editor")]
use rust_engine::engine::input::GamepadState;
use rust_engine::engine::utils::WindowConfig;
use std::sync::Arc;
use winit::application::ApplicationHandler;
#[cfg(feature = "editor")]
use winit::dpi::LogicalPosition;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowAttributes, WindowId};

// ============================================================================
// Editor build: full editor with GUI, panels, docking, gizmos
// ============================================================================

#[cfg(feature = "editor")]
struct GameApp {
    window: Option<Arc<Window>>,
    app: Option<App>,
    window_config: WindowConfig,
    runtime_flags: EditorRuntimeFlags,
    should_exit: bool,
    is_minimized: bool,
    /// When the last frame was pumped — lets window events re-drive frames
    /// while an OS modal move/resize loop starves `about_to_wait`.
    last_frame: std::time::Instant,
    /// `--smoke`: this run ends itself (`smoke`).
    smoke: bool,
    /// Why the window or the app could not be made: the process's error.
    start_failure: Option<String>,
}

#[cfg(feature = "editor")]
impl GameApp {
    fn new(window_config: WindowConfig, runtime_flags: EditorRuntimeFlags, smoke: bool) -> Self {
        Self {
            window: None,
            app: None,
            window_config,
            runtime_flags,
            should_exit: false,
            is_minimized: false,
            last_frame: std::time::Instant::now(),
            smoke,
            start_failure: None,
        }
    }

    /// How the windowed run went, once the event loop has ended: a start
    /// that failed, or what a `--smoke` run found.
    fn outcome(&self) -> Result<(), Box<dyn std::error::Error>> {
        let run = self.app.as_ref().zip(self.window.as_deref());
        let run = run.and_then(|(app, window)| Some((app.smoke.as_ref()?, window, app.rendered())));
        smoke::outcome(self.start_failure.as_deref(), self.smoke, run)
    }

    /// Pump one frame from a window event if the normal `about_to_wait`
    /// path is starved (OS modal move/resize loop blocks it on Windows —
    /// without this the whole engine freezes while a window is dragged
    /// or resized).
    fn pump_if_starved(&mut self, event_loop: &ActiveEventLoop) {
        if self.last_frame.elapsed() >= std::time::Duration::from_millis(8) {
            self.run_frame(event_loop);
        }
    }
}

#[cfg(feature = "editor")]
impl ApplicationHandler for GameApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let mut window_attrs = WindowAttributes::default()
            .with_title("Rust Game Engine")
            .with_inner_size(LogicalSize::new(
                self.window_config.width,
                self.window_config.height,
            ))
            .with_position(LogicalPosition::new(
                self.window_config.x,
                self.window_config.y,
            ));

        if self.window_config.fullscreen {
            window_attrs =
                window_attrs.with_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
        } else if self.window_config.maximized {
            window_attrs = window_attrs.with_maximized(true);
        }

        let window = match event_loop.create_window(window_attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.start_failure = Some(format!("Failed to create window: {e}"));
                event_loop.exit();
                return;
            }
        };

        match App::new(
            headless::Start::Window(window.clone()),
            self.runtime_flags,
            plugin::client_plugin_set(),
        ) {
            Ok(mut app) => {
                app.print_controls();
                println!("Engine ready!\n");
                app.smoke = self.smoke.then(smoke::Smoke::default);
                self.app = Some(app);
            }
            Err(e) => {
                self.start_failure = Some(format!("Failed to initialize application: {e}"));
                event_loop.exit();
                return;
            }
        }

        self.window = Some(window);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        // Route torn-off crusty float window events
        {
            let consumed = self
                .app
                .as_mut()
                .is_some_and(|app| app.crusty_float_event(window_id, &event));
            if consumed {
                // A float inside an OS move/resize modal loop starves
                // `about_to_wait`; keep the whole engine rendering from here.
                if matches!(event, WindowEvent::Resized(_) | WindowEvent::Moved(_)) {
                    self.pump_if_starved(event_loop);
                }
                return;
            }
        }

        // Main window events. Gate on the id: events still queued for a
        // just-destroyed float window must not reach the main gui.
        let Some(app) = &mut self.app else { return };
        let Some(window) = &self.window else { return };
        if window_id != window.id() {
            return;
        }

        match &event {
            WindowEvent::CloseRequested => {
                app.save_layout_on_exit();
                println!("Closing...");
                self.should_exit = true;
                event_loop.exit();
                return;
            }
            WindowEvent::RedrawRequested => {
                // Render directly from `about_to_wait` instead — see comment there.
                return;
            }
            WindowEvent::Resized(new_size) => {
                self.is_minimized = new_size.width == 0 || new_size.height == 0;
            }
            _ => {}
        }

        app.handle_window_event(&event, event_loop);

        // Keep rendering while the main window's own OS modal move/resize
        // loop blocks `about_to_wait`.
        if matches!(event, WindowEvent::Resized(_) | WindowEvent::Moved(_)) && !self.is_minimized {
            self.pump_if_starved(event_loop);
        }

        if self.should_exit {
            event_loop.exit();
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        let Some(app) = &mut self.app else { return };

        if let Some(input) = rust_engine::engine::input::HostInput::from_device_event(&event) {
            app.handle_input(&input);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.run_frame(event_loop);

        if let (Some(app), Some(window)) = (self.app.as_mut(), self.window.as_ref()) {
            // Only a smoke run reads the render thread's health.
            let rendered = app.smoke.is_some().then(|| app.rendered());
            if let (Some(run), Some(rendered)) = (app.smoke.as_mut(), rendered) {
                if !self.is_minimized && smoke::step(run, window, &rendered) {
                    self.should_exit = true;
                    event_loop.exit();
                }
            }
        }

        // Plugin Manager ▸ Relaunch now (39.8 §5.6). Checked after the frame
        // that drew the button: it saves, spawns the replacement, and then we
        // take the ordinary exit path so `exiting` still runs.
        if self
            .app
            .as_mut()
            .is_some_and(|app| app.take_relaunch_request())
        {
            self.should_exit = true;
            event_loop.exit();
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        println!("Application suspended");
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(app) = &mut self.app {
            app.save_layout_on_exit();
        }
        println!("Application exiting");
    }
}

#[cfg(feature = "editor")]
impl GameApp {
    /// One full engine frame: update + render the main window and crusty
    /// float windows. Normally driven by `about_to_wait`; also pumped from
    /// window events during OS modal loops (see `pump_if_starved`).
    fn run_frame(&mut self, event_loop: &ActiveEventLoop) {
        self.last_frame = std::time::Instant::now();
        if self.is_minimized {
            return;
        }

        let Some(app) = self.app.as_mut() else { return };
        if self.window.is_none() {
            return;
        }

        if let Err(e) = editor_frame(app) {
            eprintln!("Render error: {}", e);
            if let Some(run) = app.smoke.as_mut() {
                run.fail(format!("the frame did not render: {e}"));
            }
        }

        // Torn-off crusty float windows (own swapchains, main thread).
        app.crusty_spawn_floats(event_loop);
        app.crusty_float_frames();

        prune_closed_editors(app);
        feed_gamepad_to_listening_editor(app);
    }
}

/// One editor frame for the main output: update, preview passes, render.
/// Shared by the windowed loop and `--headless`.
#[cfg(feature = "editor")]
fn editor_frame(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    app.begin_frame();
    app.update();

    // Build mesh-preview command buffers before rendering so docked
    // crusty tabs ship theirs with this frame's packet. Each key's CB
    // has exactly one consumer: crusty float window, or the frame packet
    // (docked crusty tab).
    for (key, cb) in app.build_mesh_preview_cbs() {
        if app.crusty_float_hosts_tab(&format!("mesh:{key}")) {
            app.crusty_float_preview_cbs.push((key, cb));
        } else {
            app.crusty_docked_preview_cbs.push((key, cb));
        }
    }
    // Blend space tab previews (ticket 08) and the Anim Preview panel
    // (doc-layouts ticket 03): keyed by the tab id itself.
    for (tab, cb) in app
        .build_blend_space_preview_cbs()
        .into_iter()
        .chain(app.build_anim_preview_cbs())
    {
        if app.crusty_float_hosts_tab(&tab) {
            app.crusty_float_preview_cbs.push((tab, cb));
        } else {
            app.crusty_docked_preview_cbs.push((tab, cb));
        }
    }

    // Render here directly — going via request_redraw → DWM gates to
    // vblank on Windows (cap ≈ refresh-1 with G-Sync). Bypasses that.
    let render_result = app.render();
    app.end_frame();
    render_result
}

/// Clean up closed editor entries so double-click can reopen them.
#[cfg(feature = "editor")]
fn prune_closed_editors(app: &mut App) {
    app.editor.scene.mesh_editors.retain(|_, data| data.open);
    app.editor
        .scene
        .input_action_editor
        .open_actions
        .retain(|_, data| data.open);
    app.editor
        .scene
        .input_context_editor
        .open_contexts
        .retain(|_, data| data.open);
}

/// Feed gamepad input to any mapping context editor in listening mode.
#[cfg(feature = "editor")]
fn feed_gamepad_to_listening_editor(app: &mut App) {
    let gamepad_source: Option<InputSource> = app
        .core
        .game_world
        .resource::<GamepadState>()
        .and_then(|gs| {
            // Check buttons
            const BUTTONS: &[GamepadButton] = &[
                GamepadButton::South,
                GamepadButton::East,
                GamepadButton::West,
                GamepadButton::North,
                GamepadButton::LeftBumper,
                GamepadButton::RightBumper,
                GamepadButton::LeftTrigger,
                GamepadButton::RightTrigger,
                GamepadButton::Select,
                GamepadButton::Start,
                GamepadButton::LeftStick,
                GamepadButton::RightStick,
                GamepadButton::DPadUp,
                GamepadButton::DPadDown,
                GamepadButton::DPadLeft,
                GamepadButton::DPadRight,
            ];
            for &btn in BUTTONS {
                if gs.is_pressed(btn) {
                    return Some(InputSource::GamepadButton(btn));
                }
            }
            // Check axes (threshold > 0.5)
            const AXES: &[GamepadAxisType] = &[
                GamepadAxisType::LeftStickX,
                GamepadAxisType::LeftStickY,
                GamepadAxisType::RightStickX,
                GamepadAxisType::RightStickY,
                GamepadAxisType::LeftTrigger,
                GamepadAxisType::RightTrigger,
            ];
            for &axis in AXES {
                if gs.axis_value(axis).abs() > 0.5 {
                    return Some(InputSource::GamepadAxis(axis));
                }
            }
            None
        });

    if let Some(source) = gamepad_source {
        for data in app
            .editor
            .scene
            .input_context_editor
            .open_contexts
            .values_mut()
        {
            if data.listening_binding.is_some() {
                data.pending_external_input = Some(source);
                break;
            }
        }
    }
}

// ============================================================================
// Standalone build: game-only, no editor UI
// ============================================================================

#[cfg(not(feature = "editor"))]
mod standalone;

#[cfg(not(feature = "editor"))]
struct GameApp {
    window: Option<Arc<Window>>,
    app: Option<standalone::StandaloneApp>,
    should_exit: bool,
    is_minimized: bool,
    /// `--smoke`: this run ends itself (`smoke`).
    smoke: bool,
    /// Why the window or the game could not be made: the process's error.
    start_failure: Option<String>,
}

#[cfg(not(feature = "editor"))]
impl GameApp {
    fn new(smoke: bool) -> Self {
        Self {
            window: None,
            app: None,
            should_exit: false,
            is_minimized: false,
            smoke,
            start_failure: None,
        }
    }

    /// How the windowed run went, once the event loop has ended: a start
    /// that failed, or what a `--smoke` run found.
    fn outcome(&self) -> Result<(), Box<dyn std::error::Error>> {
        let run = self.app.as_ref().zip(self.window.as_deref());
        let run = run.and_then(|(app, window)| Some((app.smoke.as_ref()?, window, app.rendered())));
        smoke::outcome(self.start_failure.as_deref(), self.smoke, run)
    }
}

#[cfg(not(feature = "editor"))]
impl ApplicationHandler for GameApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let window_config = WindowConfig::default();
        let window_attrs = WindowAttributes::default()
            .with_title("Rust Game Engine")
            .with_inner_size(LogicalSize::new(window_config.width, window_config.height));

        let window = match event_loop.create_window(window_attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.start_failure = Some(format!("Failed to create window: {e}"));
                event_loop.exit();
                return;
            }
        };

        match standalone::StandaloneApp::new(
            headless::Start::Window(window.clone()),
            plugin::client_plugin_set(),
        ) {
            Ok(mut app) => {
                println!("Game ready!");
                app.smoke = self.smoke.then(smoke::Smoke::default);
                self.app = Some(app);
            }
            Err(e) => {
                self.start_failure = Some(format!("Failed to initialize game: {e}"));
                event_loop.exit();
                return;
            }
        }

        self.window = Some(window);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(app) = &mut self.app else { return };
        let Some(_window) = &self.window else { return };

        match &event {
            WindowEvent::CloseRequested => {
                println!("Closing...");
                self.should_exit = true;
                event_loop.exit();
                return;
            }
            WindowEvent::RedrawRequested => {
                // Render directly from `about_to_wait` instead — see comment there.
                return;
            }
            WindowEvent::Resized(new_size) => {
                self.is_minimized = new_size.width == 0 || new_size.height == 0;
            }
            _ => {}
        }

        app.handle_window_event(&event);

        if self.should_exit {
            event_loop.exit();
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        let Some(app) = &mut self.app else { return };
        if let Some(input) = rust_engine::engine::input::HostInput::from_device_event(&event) {
            app.handle_input(&input);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.is_minimized {
            return;
        }

        let Some(app) = &mut self.app else { return };
        if self.window.is_none() {
            return;
        }

        if let Err(e) = standalone_frame(app) {
            eprintln!("Render error: {}", e);
            if let Some(run) = app.smoke.as_mut() {
                run.fail(format!("the frame did not render: {e}"));
            }
        }
        // Only a smoke run reads the render thread's health.
        let rendered = app.smoke.is_some().then(|| app.rendered());
        if let (Some(run), Some(rendered), Some(window)) =
            (app.smoke.as_mut(), rendered, self.window.as_ref())
        {
            if smoke::step(run, window, &rendered) {
                event_loop.exit();
            }
        }

        // Task 41.5 P0: --bench-secs wrote its baseline; exit cleanly.
        if app.bench_finished() {
            event_loop.exit();
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        println!("Application suspended");
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        println!("Application exiting");
    }
}

fn main() -> std::process::ExitCode {
    let result = run().and_then(|()| {
        // Everything that owned a Vulkan object is gone by now, so the
        // errors `--validate` counts include the ones from tearing the
        // device down.
        match rust_engine::engine::core::validation_error_count() {
            0 => Ok(()),
            n => Err(format!("{n} Vulkan validation error(s)").into()),
        }
    });
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            // As text: a replay's message quotes widget paths, and `verify`
            // shows this line to whoever has to fix the step.
            eprintln!("Error: {error}");
            match error.downcast_ref::<replay::ScriptFailed>() {
                Some(_) => replay::ScriptFailed::EXIT_CODE.into(),
                None => std::process::ExitCode::FAILURE,
            }
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    puffin::set_scopes_on(true);

    #[cfg(feature = "tracy")]
    let _tracy_client = tracy_client::Client::start();

    // Initialize the asset source before anything else.
    init_asset_source();

    let args: Vec<String> = std::env::args().collect();

    // A relaunched editor (39.8 §5.6) waits on the *process handle* of the
    // instance that spawned it before touching any config. Must happen before
    // `WindowConfig::load_or_default()` below — the parent is still writing.
    #[cfg(feature = "editor")]
    if let Some(parent) = rust_engine::engine::editor::relaunch::parse_wait_parent(&args) {
        println!("relaunch: waiting for parent {parent} to exit");
        rust_engine::engine::editor::relaunch::wait_for_parent(parent);
    }

    // Task 41.6 D6: animation-only import from the command line, no window.
    if let Some(at) = args.iter().position(|a| a == "--import-anim") {
        return import_anim_cli(&args, at);
    }

    // No window and no event loop: this must work with no display server.
    let smoke = smoke::requested(&args);
    if let Some(options) = headless::HeadlessOptions::from_args(&args)? {
        if smoke {
            return Err("--smoke runs in a window: leave --headless out".into());
        }
        return run_headless(options, &args);
    }
    if smoke {
        smoke::check_args(&args)?;
        // No saved window, layout or preferences: the run starts the same
        // way on every machine and leaves the checkout as it found it.
        rust_engine::engine::utils::user_files::ignore();
    }

    let event_loop = EventLoop::new()?;
    // Poll keeps the event loop spinning continuously instead of sleeping between
    // events. On Windows the DWM delivers RedrawRequested at vblank, so Wait caps
    // the app to display refresh even when the swapchain itself isn't VSync-bound.
    event_loop.set_control_flow(winit::event_loop::ControlFlow::Poll);

    if let Some(config) = benchmark_runner::parse_benchmark_config(&args) {
        let mut benchmark_app = benchmark_runner::BenchmarkApp::new(config);
        event_loop.run_app(&mut benchmark_app)?;
        return Ok(());
    }

    #[cfg(feature = "editor")]
    let mut game_app = {
        let window_config = WindowConfig::load_or_default();
        let runtime_flags = EditorRuntimeFlags::from_args(&args);
        GameApp::new(window_config, runtime_flags, smoke)
    };

    #[cfg(not(feature = "editor"))]
    let mut game_app = GameApp::new(smoke);

    event_loop.run_app(&mut game_app)?;

    game_app.outcome()
}

/// Run `options.frames` frames with no window, then return. A failed frame
/// or a missing capture is an error. `args` carries the editor's flags.
#[cfg_attr(not(feature = "editor"), allow(unused_variables))]
fn run_headless(
    mut options: headless::HeadlessOptions,
    args: &[String],
) -> Result<(), Box<dyn std::error::Error>> {
    use replay::Host;
    // Before anything is built: the replay adds frames to capture.
    let mut replay = options.load_replay()?;
    // A capture of the wrong scene is worse than no capture, so neither
    // build gets to fall back. Checked here, once for both.
    if let Some(scene) = &options.scene {
        if !rust_engine::assets::asset_source::exists(scene) {
            return Err(format!("--scene: '{scene}' is not in the content directory").into());
        }
    }
    rust_engine::engine::utils::run_seed::set(options.seed);
    rust_engine::engine::utils::clock::use_frame_time();
    rust_engine::engine::utils::user_files::ignore();
    let start = headless::Start::Headless(&options);
    #[cfg(feature = "editor")]
    let mut app = App::new(
        start,
        EditorRuntimeFlags::from_args(args),
        plugin::client_plugin_set(),
    )?;
    #[cfg(not(feature = "editor"))]
    let mut app = standalone::StandaloneApp::new(start, plugin::client_plugin_set())?;
    let scripted = replay.is_some() || options.dump_ui.is_some();
    if scripted {
        app.record_ui();
    }
    for frame in 0..options.frames {
        rust_engine::engine::utils::clock::advance(options.dt);
        let outcome = match scripted {
            true => scripted_frame(&mut app, &mut replay, frame)?,
            false => headless_frame(&mut app).map(Ok)?,
        };
        if let Err(why) = outcome {
            // The last finished frame's tree: for an input step, the one
            // it was looked up in.
            if let (Some(path), Some(json)) = (options.failure_dump(), app.ui_json()) {
                headless::write_ui_dump(&path, &json)?;
            }
            return Err(replay::ScriptFailed(why).into());
        }
    }
    if let Some(path) = &options.dump_ui {
        let json = app.ui_json().ok_or("--dump-ui: this build has no UI")?;
        headless::write_ui_dump(path, &json)?;
    }
    app.finish_headless()
}

/// The app a headless run drives: the editor, or the standalone client.
#[cfg(feature = "editor")]
type HeadlessApp = App;
#[cfg(not(feature = "editor"))]
type HeadlessApp = standalone::StandaloneApp;

/// One frame of a headless run, in either build.
fn headless_frame(app: &mut HeadlessApp) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "editor")]
    {
        editor_frame(app)?;
        prune_closed_editors(app);
        Ok(())
    }
    #[cfg(not(feature = "editor"))]
    standalone_frame(app)
}

/// One frame under a script: the replay's input (it arrives between
/// frames, as a window's does), the frame, the replay's asserts, then the
/// names of the UI. `Ok(Err(why))` is the script stopping the run.
fn scripted_frame(
    app: &mut HeadlessApp,
    replay: &mut Option<replay::Replay>,
    frame: u64,
) -> Result<Result<(), String>, Box<dyn std::error::Error>> {
    use replay::Host;
    let stopped = |why: String| Ok(Err(format!("replay: {why}")));
    if let Some(replay) = replay {
        if let Err(why) = replay.before_frame(frame, app) {
            return stopped(why);
        }
    }
    headless_frame(app)?;
    if let Some(why) = app.take_script_error() {
        return stopped(format!("frame {frame}: {why}"));
    }
    if let Some(replay) = replay {
        if let Err(why) = replay.after_frame(frame, app) {
            return stopped(why);
        }
    }
    // A name that went to no widget would name the wrong one.
    Ok(match app.ui_problems().first() {
        Some(problem) => Err(format!("ui names: frame {frame}: {problem}")),
        None => Ok(()),
    })
}

/// One standalone frame: update, then render. Shared by the windowed loop
/// and `--headless`, so a capture shows the frame a player gets.
#[cfg(not(feature = "editor"))]
fn standalone_frame(app: &mut standalone::StandaloneApp) -> Result<(), Box<dyn std::error::Error>> {
    app.begin_frame();
    app.update();
    // Render here directly — going via request_redraw → DWM gates to
    // vblank on Windows (cap ≈ refresh-1 with G-Sync). Bypasses that.
    let render_result = app.render();
    app.end_frame();
    render_result
}

/// `--import-anim <source model> <out .anim> [--import-scale S]`: write only
/// the source's clips (Task 41.6 D6). `<out>` is content-relative unless
/// absolute. The scale must match the target mesh's import scale
/// (`Defeated.mesh.ron`: 0.01) or the position keys will not fit the rig.
fn import_anim_cli(args: &[String], at: usize) -> Result<(), Box<dyn std::error::Error>> {
    use rust_engine::engine::assets::mesh_import::{import_model_to_mesh, MeshImportSettings};
    let (Some(source), Some(out)) = (args.get(at + 1), args.get(at + 2)) else {
        return Err("usage: --import-anim <source.fbx> <out.anim> [--import-scale S]".into());
    };
    let scale = args
        .iter()
        .position(|a| a == "--import-scale")
        .and_then(|i| args.get(i + 1))
        .map(|v| v.parse::<f32>())
        .transpose()?
        .unwrap_or(1.0);
    let out = std::path::PathBuf::from(out);
    let out = if out.is_absolute() {
        out
    } else {
        rust_engine::engine::assets::content_root::content_root().join(out)
    };
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let settings = MeshImportSettings {
        scale,
        animation_only: true,
        ..Default::default()
    };
    let result = import_model_to_mesh(std::path::Path::new(source), &out, &settings)?;
    println!(
        "import-anim: wrote {} ({} clip(s), {} bones, scale {scale})",
        out.with_extension("anim").display(),
        result.anim_clip_count,
        result.bone_count
    );
    Ok(())
}

fn init_asset_source() {
    use rust_engine::engine::assets::{asset_source, content_root};

    // In standalone builds, prefer game.pak next to the executable.
    #[cfg(not(feature = "editor"))]
    {
        let pak_candidates = [
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("game.pak"))),
            Some(std::path::PathBuf::from("game.pak")),
        ];

        for candidate in pak_candidates.iter().flatten() {
            if candidate.is_file() {
                println!("Using pak: {}", candidate.display());
                asset_source::init_pak(candidate);
                return;
            }
        }
    }

    // Fallback (and editor): use loose filesystem content directory.
    let root = content_root::content_root();
    println!("Using content dir: {}", root.display());
    asset_source::init_filesystem(root);
}
