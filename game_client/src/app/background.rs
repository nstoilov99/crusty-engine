//! Slow work that runs beside the editor, one job at a time: cooking
//! collision and importing models. The status bar shows it.

use super::*;
use rust_engine::engine::assets::asset_source::AssetFiles;
use rust_engine::engine::assets::import::{self, Contents};
use rust_engine::engine::assets::mesh_import::MeshImportSettings;
use rust_engine::engine::collision::output::{cook_is_current, cook_scene_file, CookedFile};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;

pub(super) enum Job {
    /// Cook the collision of a scene from its file.
    Cook { scene: String },
    /// Copy models into the content folder.
    Import(ModelImport),
    /// Import the sources that the cache does not have as they are now.
    Refresh { sources: Vec<String> },
}

pub(super) struct ModelImport {
    files: Vec<PathBuf>,
    settings: MeshImportSettings,
    /// Below the content folder.
    folder: String,
}

/// What a job leaves for the main thread, which has the world and the Console.
enum Outcome {
    Cook(Result<CookedFile, String>),
    Import {
        messages: Vec<LogMessage>,
        imported: usize,
    },
    Refresh {
        found: BTreeMap<String, Contents>,
        errors: Vec<String>,
    },
}

struct Running {
    label: String,
    /// In percent; for a job that can tell.
    progress: Option<Arc<AtomicU32>>,
    /// The scene of a cook.
    scene: Option<String>,
    thread: JoinHandle<Outcome>,
}

#[derive(Default)]
pub(super) struct BackgroundWork {
    running: Option<Running>,
    waiting: VecDeque<Job>,
    /// The revision of the asset list whose sources were last looked at.
    refreshed: Option<u64>,
    /// What was wrong with the sources then.
    import_errors: Vec<String>,
}

impl BackgroundWork {
    fn add(&mut self, job: Job) {
        if let Job::Cook { scene } = &job {
            if self.waits_to_cook(scene) {
                return;
            }
        }
        self.waiting.push_back(job);
    }

    /// Not while a build is `packing` the files that jobs write. A cook also
    /// waits while the game is `playing` on the last one.
    fn start_next(&mut self, packing: bool, playing: bool) {
        if self.running.is_none() && !packing {
            let mut waiting = self.waiting.iter();
            let next = waiting.position(|job| !(playing && matches!(job, Job::Cook { .. })));
            let next = next.and_then(|next| self.waiting.remove(next));
            self.running = next.map(Job::run);
        }
    }

    fn waits_to_cook(&self, scene: &str) -> bool {
        let mut waiting = self.waiting.iter();
        waiting.any(|job| matches!(job, Job::Cook { scene: s } if s == scene))
    }

    fn is_cooking_any(&self) -> bool {
        self.running.as_ref().is_some_and(|run| run.scene.is_some())
            || self.waiting.iter().any(|j| matches!(j, Job::Cook { .. }))
    }

    pub(super) fn is_cooking(&self, scene: &str) -> bool {
        let running = self.running.as_ref().and_then(|run| run.scene.as_deref());
        running == Some(scene) || self.waits_to_cook(scene)
    }

    /// What a build has to wait for.
    pub(super) fn unfinished(&self) -> Option<String> {
        let running = self.running.as_ref().map(|run| run.label.clone());
        let held = || "Cooking collision, after the game stops".to_string();
        running.or_else(|| self.is_cooking_any().then(held))
    }

    /// For the status bar. A headless run shows no progress: how far the
    /// thread came is not the same twice.
    pub(super) fn describe(&self, headless: bool) -> Option<String> {
        let waiting = self.waiting.len();
        let Some(running) = &self.running else {
            return (waiting > 0).then(|| format!("{waiting} waiting"));
        };
        let mut text = running.label.clone();
        if let Some(progress) = &running.progress {
            let percent = match headless {
                true => 0,
                false => progress.load(Ordering::Relaxed),
            };
            text += &format!(" {percent}%");
        }
        if waiting > 0 {
            text += &format!(" (+{waiting} waiting)");
        }
        Some(text)
    }
}

impl Job {
    fn run(self) -> Running {
        let progress = Arc::new(AtomicU32::new(0));
        let report = {
            let progress = progress.clone();
            move |done: f32| progress.store((done * 100.0) as u32, Ordering::Relaxed)
        };
        match self {
            Job::Cook { scene } => Running {
                label: "Cooking collision".to_string(),
                progress: Some(progress),
                scene: Some(scene.clone()),
                thread: std::thread::spawn(move || Outcome::Cook(cook_scene_file(&scene, &report))),
            },
            Job::Import(import) => {
                let one = <&[PathBuf; 1]>::try_from(import.files.as_slice()).ok();
                Running {
                    label: match one {
                        Some([file]) => format!("Importing {}", file_name(file)),
                        None => "Importing models".to_string(),
                    },
                    progress: one.is_none().then_some(progress),
                    scene: None,
                    thread: std::thread::spawn(move || import.run(&report)),
                }
            }
            Job::Refresh { sources } => Running {
                label: "Importing models".to_string(),
                progress: Some(progress),
                scene: None,
                thread: std::thread::spawn(move || refresh(&sources, &report)),
            },
        }
    }
}

impl App {
    /// What runs in the background, for the status bar.
    pub(super) fn running_task(&self) -> Option<String> {
        let job = self
            .editor
            .background
            .describe(self.core.output.is_headless());
        let build = self.editor.play.build_dialog.running();
        let tasks: Vec<String> = job.into_iter().chain(build).collect();
        (!tasks.is_empty()).then(|| tasks.join(" · "))
    }

    /// Start `job`, or let it wait for the one that runs, a build or the game.
    pub(super) fn start_job(&mut self, job: Job) {
        self.editor.background.add(job);
        self.start_next_job();
    }

    fn start_next_job(&mut self) {
        let packing = self.editor.play.build_dialog.is_packing();
        let playing = self.play_mode() != PlayMode::Edit;
        self.editor.background.start_next(packing, playing);
    }

    /// Take over what the running job has made, once a frame. A headless run
    /// waits for it, so that it is the same every time.
    pub(super) fn poll_background(&mut self) {
        self.refresh_imports();
        self.start_next_job();
        let running = &self.editor.background.running;
        let headless = self.core.output.is_headless();
        if running
            .as_ref()
            .is_some_and(|run| headless || run.thread.is_finished())
        {
            self.finish_job();
        }
    }

    /// Import what is new in the content folder before something asks for it, so
    /// that nothing waits for it and what fails is in the Console.
    fn refresh_imports(&mut self) {
        let registry = &self.editor.scene.asset_browser.registry;
        let work = &mut self.editor.background;
        if work.refreshed != Some(registry.revision()) {
            work.refreshed = Some(registry.revision());
            work.waiting
                .retain(|job| !matches!(job, Job::Refresh { .. }));
            let sources = registry.paths(AssetType::Model);
            work.add(Job::Refresh { sources });
        }
    }

    /// Wait for all jobs: the editor exits, which ends a build as well.
    pub(super) fn finish_background(&mut self) {
        loop {
            self.editor.background.start_next(false, false);
            if self.editor.background.running.is_none() {
                return;
            }
            self.finish_job();
        }
    }

    /// Wait for the jobs that cook: the game needs what they make. While a
    /// build copies files none can start, and the game has the last cook.
    pub(super) fn finish_cooks(&mut self) {
        while self.editor.background.is_cooking_any() && self.editor.background.running.is_some() {
            self.finish_job();
        }
    }

    /// Wait for the running job, take over what it made and start the next.
    fn finish_job(&mut self) {
        let work = &mut self.editor.background;
        let Some(running) = work.running.take() else {
            return;
        };
        let outcome = running.thread.join();
        // Its file was saved again meanwhile: the next cook is the one to use.
        let outdated = running
            .scene
            .as_deref()
            .is_some_and(|scene| work.waits_to_cook(scene));
        self.start_next_job();
        match outcome {
            _ if outdated => {}
            // The scene has another file now, whose own cook may be there.
            Ok(Outcome::Cook(Ok(cooked))) if !cooked.is_current() => {
                let scene = running.scene.unwrap_or_default();
                if !cook_is_current(&scene) {
                    self.start_job(Job::Cook { scene });
                }
            }
            Ok(Outcome::Cook(cooked)) => {
                self.use_cooked(&running.scene.unwrap_or_default(), cooked);
            }
            Ok(Outcome::Import { messages, imported }) => {
                self.editor.console.messages.extend(messages);
                if imported > 0 {
                    self.editor.scene.asset_browser.request_rescan();
                }
            }
            Ok(Outcome::Refresh { found, errors }) => {
                let registry = &mut self.editor.scene.asset_browser.registry;
                let as_seen = self.editor.background.refreshed == Some(registry.revision());
                registry.set_imports(found);
                if as_seen {
                    // What was just found is no reason to look again.
                    self.editor.background.refreshed = Some(registry.revision());
                }
                let last = &mut self.editor.background.import_errors;
                report_new(errors, last, &mut self.editor.console);
            }
            Err(_) => self
                .editor
                .console
                .messages
                .push(LogMessage::error(format!("{}: it crashed", running.label))),
        }
    }

    fn use_cooked(&mut self, scene: &str, cooked: Result<CookedFile, String>) {
        let written = cooked.and_then(CookedFile::write);
        self.editor.scene.cooked_collision.invalidate();
        let messages = &mut self.editor.console.messages;
        let (chunks, warnings) = match written {
            Ok(written) => written,
            Err(error) => {
                return messages.push(LogMessage::error(format!("Cook Collision failed: {error}")))
            }
        };
        for warning in warnings {
            messages.push(LogMessage::warning(format!("Cook Collision: {warning}")));
        }
        messages.push(LogMessage::info(format!(
            "Cooked collision: {chunks} chunk(s) for {scene}"
        )));
        let in_front = self.editor.scene.current_scene_relative == scene;
        if in_front && self.core.world_streamer.is_active() {
            // Chunk hashes changed: restart streaming on the new cook.
            self.flush_streaming();
            self.init_streaming_for_scene(scene);
        } else {
            self.reload_collision_world(scene);
        }
    }

    /// Copy the files of the import dialog into its folder, with its settings.
    pub(super) fn execute_model_import(&mut self, dialog: ImportDialogState) {
        self.start_job(Job::Import(ModelImport {
            files: dialog.source_files,
            settings: dialog.settings,
            folder: dialog.target_folder.to_string_lossy().into_owned(),
        }));
    }
}

/// Imports the sources that need it, and looks what is in each.
fn refresh(sources: &[String], progress: &dyn Fn(f32)) -> Outcome {
    let (mut found, mut errors) = (BTreeMap::new(), Vec::new());
    for (done, source) in sources.iter().enumerate() {
        progress(done as f32 / sources.len() as f32);
        let files = AssetFiles::game();
        let recorded = import::record_clips(&files, source);
        match recorded.and_then(|()| import::contents(&files, source)) {
            Ok(contents) => {
                let missing = contents.missing.iter();
                errors.extend(missing.map(|clip| import::missing_clip(source, clip)));
                found.insert(source.clone(), contents);
            }
            Err(error) => errors.push(format!("Cannot import {error}")),
        }
    }
    Outcome::Refresh { found, errors }
}

impl ModelImport {
    fn run(&self, progress: &dyn Fn(f32)) -> Outcome {
        let mut messages = Vec::new();
        let mut imported = 0;
        for (done, source) in self.files.iter().enumerate() {
            progress(done as f32 / self.files.len() as f32);
            match self.import(source) {
                Ok(message) => {
                    messages.push(LogMessage::info(message));
                    imported += 1;
                }
                Err(error) => messages.push(LogMessage::error(format!(
                    "Failed to import '{}': {error}",
                    file_name(source)
                ))),
            }
        }
        Outcome::Import { messages, imported }
    }

    /// Import one file. Returns the line for the Console.
    fn import(&self, source: &Path) -> Result<String, Box<dyn std::error::Error>> {
        let added = import::add(&AssetFiles::game(), source, &self.folder, &self.settings)?;
        let mut text = format!("Imported '{}'", added.source);
        if added.bones > 0 {
            text += &format!(", {} bones", added.bones);
        }
        if added.materials > 0 {
            text += &format!(", {} material(s)", added.materials);
        }
        let clips = added.contents.clips.len();
        if clips > 0 {
            text += &format!(", {clips} animation(s)");
        }
        if !added.contents.has_mesh {
            text += ", without a mesh";
        } else if self.settings.animation_only {
            text += "; it has no animations, so its mesh was imported";
        }
        Ok(text)
    }
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scene that is saved again while it is cooked is cooked once more,
    /// and not once for each save.
    #[test]
    fn a_scene_waits_once_to_be_cooked() {
        let cook = |scene: &str| Job::Cook {
            scene: scene.to_string(),
        };
        let mut work = BackgroundWork::default();
        for scene in ["a.scene", "a.scene", "b.scene", "a.scene", "b.scene"] {
            work.add(cook(scene));
            work.start_next(false, false);
        }
        assert!(work.running.is_some() && work.waiting.len() == 2);
        assert!(work.is_cooking("a.scene") && work.is_cooking("b.scene"));
        assert!(!work.is_cooking("c.scene"));
        let shown = work.describe(true);
        assert_eq!(shown.as_deref(), Some("Cooking collision 0% (+2 waiting)"));
    }

    /// A build must not pack a file that is half written.
    #[test]
    fn a_job_waits_until_a_build_has_copied_the_files() {
        let mut work = BackgroundWork::default();
        let scene = "a.scene".to_string();
        work.add(Job::Cook { scene });
        work.start_next(true, false);
        assert!(work.running.is_none() && work.is_cooking("a.scene"));
        assert_eq!(work.describe(true).as_deref(), Some("1 waiting"));
        work.start_next(false, false);
        assert!(work.running.is_some());
    }

    /// The collision must not change under a running game. An import may go on.
    #[test]
    fn a_cook_waits_until_the_game_stops() {
        let mut work = BackgroundWork::default();
        let scene = "a.scene".to_string();
        work.add(Job::Cook { scene });
        work.start_next(false, true);
        assert!(work.running.is_none() && work.unfinished().is_some());
        work.add(Job::Import(ModelImport {
            files: Vec::new(),
            settings: MeshImportSettings::default(),
            folder: String::new(),
        }));
        work.start_next(false, true);
        assert!(work.running.take().is_some_and(|run| run.scene.is_none()));
        work.start_next(false, false);
        assert!(work.running.is_some_and(|run| run.scene.is_some()));
    }
}
