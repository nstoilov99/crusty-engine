//! Build Game support for the editor
//!
//! Runs the [`Packager`] on a thread. `build_window_crusty` shows it. How a game is packaged is
//! not in here: it is in `crates/cook`, which uses the engine, so `game_client` hands it over.

use super::console::LogMessage;
use super::local_server::publish_command;
use game_shared::net::protocol::ModuleAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Gets each line of what is going on.
pub type Log<'a> = &'a (dyn Fn(String) + Sync);

/// The two steps of packaging the game. Between them the editor finishes writing
/// the files that the second one reads.
#[derive(Clone, Copy)]
pub struct Packager {
    /// Compiles the game and returns the program.
    pub build: fn(&BuildSettings, Log) -> Result<PathBuf, String>,
    /// Packs the files with it and returns its size.
    pub pack: fn(&BuildSettings, &Path, Log) -> Result<u64, String>,
}

/// UE-style build target (M9 D6). Same binary either way for client
/// targets — the target is configuration; MP Server is a module publish.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum BuildTarget {
    /// Exe + pak, no net config (deletes a stale one).
    Standalone,
    /// Exe + pak + `net_config.ron` (auto_connect) next to the exe.
    MpClient,
    /// No exe at all: publishes the server module, see [`run_publish`].
    MpServer,
}

impl BuildTarget {
    pub const ALL: [Self; 3] = [Self::Standalone, Self::MpClient, Self::MpServer];

    /// What the user reads for it, everywhere.
    pub fn label(self) -> &'static str {
        match self {
            BuildTarget::Standalone => "Single-player game",
            BuildTarget::MpClient => "Online game",
            BuildTarget::MpServer => "Server",
        }
    }

    /// What one gets, in a sentence.
    pub fn about(self) -> &'static str {
        match self {
            BuildTarget::Standalone => "A program for one player, without a server.",
            BuildTarget::MpClient => "A program that joins the server below when it starts.",
            BuildTarget::MpServer => {
                "Publishes the server that online games join. It makes no program."
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildProfile {
    Release,
    Shipping,
}

impl BuildProfile {
    pub fn label(&self) -> &'static str {
        match self {
            BuildProfile::Release => "Release",
            BuildProfile::Shipping => "Shipping",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            BuildProfile::Release => "As fast as for players, and quicker to build. For trying it.",
            BuildProfile::Shipping => "The smallest program, for players. Takes longer to build.",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildState {
    Idle,
    Building,
    Packing,
    Success { binary_size: u64 },
    Failed { error: String },
}

#[derive(Clone)]
pub struct BuildSettings {
    pub profile: BuildProfile,
    pub output_dir: String,
    /// The scene the game starts with, below the content folder.
    pub scene: String,
    pub target: BuildTarget,
    /// MP client bundle destination / MP server publish destination.
    /// Defaults must match `game_client/src/net.rs`.
    pub server_uri: String,
    pub module: String,
    /// Exact `--features` list for this export (39.8 D9), refreshed from the
    /// plugin set + `project.ron` before a build starts.
    pub features: Vec<String>,
    /// Runtime plugins going into this export, for the dialog's "what am I
    /// shipping" list. `None` feature = compiled in unconditionally.
    pub exported_plugins: Vec<crate::engine::plugins::ExportedPlugin>,
    /// Whether `project.ron` has unsaved edits. `features` above is recomputed
    /// every frame from the *in-memory* project config, so a pending plugin
    /// toggle would otherwise be baked into an export the user never saved.
    /// Refreshed alongside `features` by the editor.
    pub project_dirty: bool,
}

impl BuildSettings {
    /// The server that the client joins, or that the module is published to.
    pub fn server(&self) -> ModuleAddr {
        ModuleAddr {
            host: self.server_uri.clone(),
            module: self.module.clone(),
        }
    }
}

impl Default for BuildSettings {
    fn default() -> Self {
        Self {
            profile: BuildProfile::Release,
            output_dir: "build/export".to_string(),
            scene: "scenes/main.scene".to_string(),
            target: BuildTarget::Standalone,
            server_uri: game_shared::net::local::LOCAL_HOST.to_string(),
            module: game_shared::net::local::LOCAL_MODULE.to_string(),
            features: crate::engine::plugins::EXPORT_BASE_FEATURES
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            exported_plugins: Vec::new(),
            project_dirty: false,
        }
    }
}

/// Does an unsaved `project.ron` block this target (39.8 D9 review finding)?
///
/// The export's feature set is derived from the project's plugin manifest, and
/// `BuildSettings::features` is refreshed from the *edited* config — so an exe
/// export would otherwise consume a toggle the user never committed. A module
/// publish reads no features and is left alone.
pub fn export_blocked_by_dirty_project(target: BuildTarget, project_dirty: bool) -> bool {
    target != BuildTarget::MpServer && project_dirty
}

/// The lines an exe export writes to the build log before cargo starts:
/// what is being built, where its feature set came from, and which runtime
/// plugins it therefore ships (D9 visibility).
fn export_preamble(settings: &BuildSettings) -> Vec<String> {
    let mut lines = vec![
        format!(
            "Starting {} build for {} ({})...",
            settings.profile.label(),
            std::env::consts::OS,
            settings.target.label()
        ),
        format!(
            "Features (from the saved project.ron): {}",
            settings.features.join(", ")
        ),
    ];
    // "Why is my game 40 MB" gets a one-glance answer, and the fix is a
    // documented toggle away.
    if settings.exported_plugins.is_empty() {
        lines.push("Runtime plugins: none".to_string());
    } else {
        lines.push("Runtime plugins in this export:".to_string());
        for p in &settings.exported_plugins {
            lines.push(match &p.cargo_feature {
                Some(f) => format!("  - {} ({f})", p.name),
                None => format!("  - {} (always compiled in)", p.name),
            });
        }
    }
    lines
}

pub struct BuildDialog {
    /// Whether its window is there. A build goes on without it.
    pub open: bool,
    /// The last lines of the log, for the window.
    recent: Vec<String>,
    pub settings: BuildSettings,
    pub state: BuildState,
    pub build_log: Arc<Mutex<Vec<String>>>,
    pub start_time: Option<Instant>,
    packager: Packager,
    build_thread: Option<std::thread::JoinHandle<Result<Built, String>>>,
    pack_thread: Option<std::thread::JoinHandle<Result<u64, String>>>,
    /// Why this run may not build, when it may not.
    forbidden: Option<&'static str>,
    /// The work that has to finish before a build can start, or go on to pack
    /// the files. Set every frame by the editor.
    pub wait_for: Option<String>,
}

/// So many lines of the log are in the window. The console has all of them.
const RECENT_LINES: usize = 200;

/// The plugins that go into a game are those of the saved file.
const UNSAVED: &str = "Save Project Settings first: the build reads the saved file.";

/// The state of a build that a script can show in a run that builds nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub enum BuildSample {
    Running,
    Ready,
    Failed,
}

/// What the first step of a build made.
enum Built {
    /// Its program, and what it was built with: the dialog's settings go on changing.
    Game(PathBuf, Box<BuildSettings>),
    /// The server module, published, with its size.
    Module(u64),
}

impl BuildDialog {
    pub fn new(packager: Packager) -> Self {
        Self {
            open: false,
            recent: Vec::new(),
            packager,
            settings: BuildSettings::default(),
            state: BuildState::Idle,
            build_log: Arc::new(Mutex::new(Vec::new())),
            start_time: None,
            build_thread: None,
            pack_thread: None,
            forbidden: None,
            wait_for: None,
        }
    }

    /// Refuse every build from now on, with `reason` as the error shown.
    /// A headless run sets it: a script that clicks Build must not start
    /// cargo under the run it is in.
    pub fn forbid(&mut self, reason: &'static str) {
        self.forbidden = Some(reason);
    }

    /// Drain new log lines from background threads into `LogMessage`s and
    /// check if a background build/copy has completed.
    pub fn poll(&mut self) -> Vec<LogMessage> {
        let mut messages = Vec::new();

        if let Ok(mut log) = self.build_log.lock() {
            for line in log.drain(..) {
                self.recent.push(line.clone());
                messages.push(LogMessage::info(format!("[build] {}", line)));
            }
        }

        let old = self.recent.len().saturating_sub(RECENT_LINES);
        self.recent.drain(..old);

        // Check build thread. What it goes on with packs the project's files.
        if let Some(handle) = &self.build_thread {
            if handle.is_finished() && self.wait_for.is_none() {
                let handle = self.build_thread.take().expect("checked is_finished");
                match handle.join() {
                    Ok(Ok(Built::Module(binary_size))) => {
                        messages.push(LogMessage::info("[build] Module publish complete."));
                        self.state = BuildState::Success { binary_size };
                    }
                    Ok(Ok(Built::Game(game, settings))) => {
                        messages.push(LogMessage::info(
                            "[build] Build succeeded. Packing the game...",
                        ));
                        self.state = BuildState::Packing;
                        self.start_pack_thread(game, *settings);
                    }
                    Ok(Err(e)) => {
                        messages.push(LogMessage::error(format!("[build] BUILD FAILED: {}", e)));
                        self.state = BuildState::Failed { error: e };
                    }
                    Err(_) => {
                        messages.push(LogMessage::error("[build] Build thread panicked"));
                        self.state = BuildState::Failed {
                            error: "Build thread panicked".to_string(),
                        };
                    }
                }
            }
        }

        // Check pack thread
        if let Some(handle) = &self.pack_thread {
            if handle.is_finished() {
                let handle = self.pack_thread.take().expect("checked is_finished");
                match handle.join() {
                    Ok(Ok(binary_size)) => {
                        messages.push(LogMessage::info(format!(
                            "[build] Export complete! Binary size: {:.1} MB",
                            binary_size as f64 / (1024.0 * 1024.0)
                        )));
                        self.state = BuildState::Success { binary_size };
                    }
                    Ok(Err(e)) => {
                        messages.push(LogMessage::error(format!("[build] Packing failed: {}", e)));
                        self.state = BuildState::Failed { error: e };
                    }
                    Err(_) => {
                        messages.push(LogMessage::error("[build] Pack thread panicked"));
                        self.state = BuildState::Failed {
                            error: "Pack thread panicked".to_string(),
                        };
                    }
                }
            }
        }

        messages
    }

    pub fn recent_lines(&self) -> &[String] {
        &self.recent
    }

    /// Why a build cannot start now.
    pub fn blocked(&self) -> Option<String> {
        // What came of a build stays to be read.
        let forbidden = self.forbidden.filter(|_| self.state == BuildState::Idle);
        if let Some(why) = forbidden {
            return Some(why.to_string());
        }
        if self.waits_for_save() {
            return Some(UNSAVED.to_string());
        }
        if self.settings.target != BuildTarget::Standalone {
            if let Err(why) = self.settings.server().check() {
                return Some(why);
            }
        }
        let work = self.wait_for.as_ref()?;
        Some(format!("Wait until this is done: {work}"))
    }

    /// Whether the project's settings have to be saved before.
    pub fn waits_for_save(&self) -> bool {
        export_blocked_by_dirty_project(self.settings.target, self.settings.project_dirty)
    }

    /// What came of the last build says nothing about one with other settings.
    pub fn forget_result(&mut self) {
        if self.running().is_none() {
            self.state = BuildState::Idle;
            self.recent.clear();
        }
    }

    /// Shows a state without a build. Only for a run that may not build.
    pub fn show_sample(&mut self, sample: BuildSample) -> Result<(), String> {
        if self.forbidden.is_none() {
            return Err("this run can build a game".to_string());
        }
        self.open = true;
        self.recent = [
            "Starting Release build for linux (Single-player game)...",
            "Runtime plugins in this export:",
            "  - Rapier Physics (physics_rapier)",
            "   Compiling game_shared v0.1.0",
            "   Compiling rust_engine v0.1.0",
        ]
        .map(String::from)
        .to_vec();
        self.state = match sample {
            BuildSample::Running => BuildState::Building,
            BuildSample::Ready => BuildState::Success {
                binary_size: 48 * 1024 * 1024,
            },
            BuildSample::Failed => {
                let line = "error: linking with `cc` failed: No space left on device";
                self.recent.push(line.to_string());
                BuildState::Failed {
                    error: "The game could not be compiled.".to_string(),
                }
            }
        };
        Ok(())
    }

    /// Whether it reads the project's files right now.
    pub fn is_packing(&self) -> bool {
        self.state == BuildState::Packing
    }

    /// What the running build does and for how long.
    pub fn running(&self) -> Option<String> {
        let what = match self.state {
            BuildState::Building if self.settings.target == BuildTarget::MpServer => {
                "Publishing the server module"
            }
            BuildState::Building => "Building the game",
            BuildState::Packing => "Packing the game",
            _ => return None,
        };
        let since = self.start_time.map(crate::engine::utils::clock::elapsed);
        let seconds = since.unwrap_or_default().as_secs();
        Some(format!("{what} {}:{:02}", seconds / 60, seconds % 60))
    }

    pub fn start_build(&mut self) {
        if self.state == BuildState::Building || self.state == BuildState::Packing {
            return;
        }
        self.recent.clear();

        let forbidden = self.forbidden.map(str::to_string);
        if let Some(error) = forbidden.or_else(|| self.blocked()) {
            if let Ok(mut log) = self.build_log.lock() {
                log.push(format!("ERROR: {error}"));
            }
            self.state = BuildState::Failed { error };
            return;
        }
        let target = self.settings.target;

        self.state = BuildState::Building;
        self.start_time = Some(Instant::now());
        let build_log = self.build_log.clone();

        if target == BuildTarget::MpServer {
            if let Ok(mut log) = self.build_log.lock() {
                log.push(format!(
                    "Publishing module '{}' to {}...",
                    self.settings.module, self.settings.server_uri
                ));
            }
            let server_uri = self.settings.server_uri.clone();
            let module = self.settings.module.clone();
            self.build_thread = Some(std::thread::spawn(move || {
                run_publish(server_uri, module, build_log).map(Built::Module)
            }));
            return;
        }

        if let Ok(mut log) = self.build_log.lock() {
            for line in export_preamble(&self.settings) {
                log.push(line);
            }
        }

        let (settings, build) = (self.settings.clone(), self.packager.build);
        self.build_thread = Some(std::thread::spawn(move || {
            let game = build(&settings, &|line| push(&build_log, line))?;
            Ok(Built::Game(game, Box::new(settings)))
        }));
    }

    fn start_pack_thread(&mut self, game: PathBuf, settings: BuildSettings) {
        let pack = self.packager.pack;
        let build_log = self.build_log.clone();
        self.pack_thread = Some(std::thread::spawn(move || {
            pack(&settings, &game, &|line| push(&build_log, line))
        }));
    }
}

fn push(build_log: &Mutex<Vec<String>>, line: String) {
    if let Ok(mut log) = build_log.lock() {
        log.push(line);
    }
}

/// Stream a child's stdout/stderr into the build log and wait for exit.
fn stream_child(
    mut child: std::process::Child,
    build_log: &Arc<Mutex<Vec<String>>>,
    what: &str,
) -> Result<std::process::ExitStatus, String> {
    let stdout = child.stdout.take();
    let log_stdout = build_log.clone();
    let stdout_thread = std::thread::spawn(move || {
        if let Some(stdout) = stdout {
            use std::io::BufRead;
            let reader = std::io::BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                if let Ok(mut log) = log_stdout.lock() {
                    log.push(line);
                }
            }
        }
    });

    let stderr = child.stderr.take();
    let log_stderr = build_log.clone();
    let stderr_thread = std::thread::spawn(move || {
        if let Some(stderr) = stderr {
            use std::io::BufRead;
            let reader = std::io::BufReader::new(stderr);
            for line in reader.lines().map_while(Result::ok) {
                if let Ok(mut log) = log_stderr.lock() {
                    log.push(line);
                }
            }
        }
    });

    let status = child
        .wait()
        .map_err(|e| format!("Failed to wait for {what}: {e}"))?;
    let _ = stdout_thread.join();
    let _ = stderr_thread.join();
    Ok(status)
}

/// MP Server target (M9 D6): no exe build — publish the WASM module. Both
/// commands also stamp the build id (D4). They stay the authority; this just
/// streams them into the dialog. A missing `spacetime` CLI surfaces as a
/// normal build-log error.
fn run_publish(
    server_uri: String,
    module: String,
    build_log: Arc<Mutex<Vec<String>>>,
) -> Result<u64, String> {
    let child = publish_command(&server_uri, &module)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to start the publish: {e}"))?;

    let status = stream_child(child, &build_log, "the publish")?;
    if !status.success() {
        return Err(format!(
            "publish failed (exit {:?}) — is the spacetime CLI on PATH and the server reachable?",
            status.code()
        ));
    }

    // Report the module size as the "binary" (newest wasm artifact).
    let wasm_dir = PathBuf::from("server/game_module/target/wasm32-unknown-unknown/release");
    let wasm_size = std::fs::read_dir(&wasm_dir)
        .ok()
        .and_then(|entries| {
            entries
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "wasm"))
                .filter_map(|e| e.metadata().ok())
                .filter_map(|m| m.modified().ok().map(|t| (t, m.len())))
                .max_by_key(|(t, _)| *t)
        })
        .map(|(_, len)| len)
        .unwrap_or(0);
    Ok(wasm_size)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEVER: Packager = Packager {
        build: |_, _| panic!("must not build"),
        pack: |_, _, _| panic!("must not pack"),
    };

    /// 39.8 D9 review finding: `settings.features` is recomputed every frame
    /// from the *in-memory* project config, so an unsaved plugin toggle would
    /// otherwise be baked into an export the user never saved.
    ///
    /// Only the refusal path is driven through `start_build` — the accepting
    /// path spawns a real cargo/publish process, so the policy itself is
    /// asserted through [`export_blocked_by_dirty_project`].
    #[test]
    fn dirty_project_settings_refuse_an_exe_export() {
        let mut dialog = BuildDialog::new(NEVER);
        dialog.settings.project_dirty = true;
        dialog.start_build();

        match &dialog.state {
            BuildState::Failed { error } => {
                assert!(error.contains("Save Project Settings"), "{error}")
            }
            other => panic!("expected Failed, got {other:?}"),
        }
        let log = dialog.build_log.lock().expect("lock");
        assert!(
            log.iter().any(|l| l.contains("Save Project Settings")),
            "the reason has to reach the build log: {log:?}"
        );
    }

    /// It would pack a file that is still being written.
    #[test]
    fn a_build_waits_for_background_work() {
        let mut dialog = BuildDialog::new(NEVER);
        dialog.wait_for = Some("Importing tree.fbx".to_string());
        dialog.start_build();
        let error = "Wait until this is done: Importing tree.fbx".to_string();
        assert_eq!(dialog.state, BuildState::Failed { error });
    }

    #[test]
    fn a_server_without_an_address_is_said_before_the_build() {
        let mut dialog = BuildDialog::new(NEVER);
        dialog.settings.server_uri = "nowhere".to_string();
        assert_eq!(dialog.blocked(), None, "nobody joins one");
        dialog.settings.target = BuildTarget::MpClient;
        assert!(dialog.blocked().is_some());
    }

    #[test]
    fn a_sample_is_only_for_a_run_that_cannot_build() {
        let mut dialog = BuildDialog::new(NEVER);
        assert!(dialog.show_sample(BuildSample::Ready).is_err());
        dialog.forbid("No window.");
        assert_eq!(dialog.blocked().as_deref(), Some("No window."));
        assert!(dialog.show_sample(BuildSample::Running).is_ok());
        dialog.forget_result();
        assert!(dialog.running().is_some(), "a build goes on");
        assert!(dialog.show_sample(BuildSample::Failed).is_ok());
        dialog.start_build();
        let error = "No window.".to_string();
        assert_eq!(dialog.state, BuildState::Failed { error });
        dialog.forget_result();
        assert_eq!(dialog.state, BuildState::Idle);
    }

    #[test]
    fn the_dirty_guard_covers_exe_targets_only() {
        for target in [BuildTarget::Standalone, BuildTarget::MpClient] {
            assert!(export_blocked_by_dirty_project(target, true), "{target:?}");
            assert!(
                !export_blocked_by_dirty_project(target, false),
                "{target:?}"
            );
        }
        // A module publish reads no Cargo features, so `project.ron` cannot
        // leak into it — blocking it would be a spurious refusal.
        assert!(!export_blocked_by_dirty_project(
            BuildTarget::MpServer,
            true
        ));
    }

    /// The export's provenance is stated in the log the user is already
    /// reading, next to the plugin list.
    #[test]
    fn feature_provenance_is_stated_in_the_build_log() {
        let mut settings = BuildSettings::default();
        settings.features = vec!["hud".to_string(), "physics_rapier".to_string()];

        let lines = export_preamble(&settings);
        let line = lines
            .iter()
            .find(|l| l.starts_with("Features ("))
            .unwrap_or_else(|| panic!("no provenance line in {lines:?}"));
        assert!(line.contains("saved project.ron"), "{line}");
        assert!(line.contains("physics_rapier"), "{line}");
    }
}
