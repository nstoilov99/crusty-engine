//! Slow work that runs beside the editor, one job at a time: cooking
//! collision and importing models. The status bar shows it.

use super::*;
use rust_engine::engine::assets::mesh_import::{import_model_to_mesh, MeshImportSettings};
use rust_engine::engine::collision::output::{cook_is_current, cook_scene_file, CookedFile};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;

pub(super) enum Job {
    /// Cook the collision of a scene from its file.
    Cook {
        scene: String,
    },
    Import(ModelImport),
}

pub(super) struct ModelImport {
    files: Vec<PathBuf>,
    settings: MeshImportSettings,
    folder: PathBuf,
}

/// What a job leaves for the main thread, which has the world and the Console.
enum Outcome {
    Cook(Result<CookedFile, String>),
    Import {
        messages: Vec<LogMessage>,
        imported: usize,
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

    /// Not while a build is `copying` the files that jobs write. A cook also
    /// waits while the game is `playing` on the last one.
    fn start_next(&mut self, copying: bool, playing: bool) {
        if self.running.is_none() && !copying {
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
        let copying = self.editor.play.build_dialog.is_copying();
        let playing = self.play_mode() != PlayMode::Edit;
        self.editor.background.start_next(copying, playing);
    }

    /// Take over what the running job has made, once a frame. A headless run
    /// waits for it, so that it is the same every time.
    pub(super) fn poll_background(&mut self) {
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

    /// Convert the files of the import dialog to `.mesh` with its settings.
    pub(super) fn execute_model_import(&mut self, dialog: ImportDialogState) {
        let root = self.editor.scene.asset_browser.registry.root_path();
        let folder = root.join(&dialog.target_folder);
        if let Err(error) = std::fs::create_dir_all(&folder) {
            let text = format!("Cannot create target directory: {error}");
            self.editor.console.messages.push(LogMessage::error(text));
            return;
        }
        self.start_job(Job::Import(ModelImport {
            files: dialog.source_files,
            settings: dialog.settings,
            folder,
        }));
    }
}

impl ModelImport {
    fn run(&self, progress: &dyn Fn(f32)) -> Outcome {
        let mut messages = Vec::new();
        let mut imported = 0;
        for (done, source) in self.files.iter().enumerate() {
            progress(done as f32 / self.files.len() as f32);
            match self.import(source, &mut messages) {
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
    fn import(
        &self,
        source: &Path,
        messages: &mut Vec<LogMessage>,
    ) -> Result<String, Box<dyn std::error::Error>> {
        let stem = source.file_stem().and_then(|s| s.to_str());
        let stem = stem.unwrap_or("model");
        let mut settings = self.settings.clone();
        // Copy the source file alongside the .mesh when asked (the sidecar
        // records the original path either way); never for an animation-only
        // import.
        if settings.copy_source && !settings.animation_only {
            let copy = self.folder.join(source.file_name().unwrap_or_default());
            if !copy.exists() {
                if let Err(error) = std::fs::copy(source, &copy) {
                    let text = format!("Could not copy source file: {error}");
                    messages.push(LogMessage::warning(text));
                }
            }
        }

        // "Animation only" was offered for the previewed file; a batch can mix
        // in sources with no clips, and those import as meshes instead of
        // failing.
        let ext = if settings.animation_only {
            "anim"
        } else {
            "mesh"
        };
        let mut path = unique_output_path(&self.folder, stem, ext);
        let mut outcome = import_model_to_mesh(source, &path, &settings);
        let no_clips = outcome
            .as_ref()
            .is_err_and(|error| error.to_string().contains("has no animation clips"));
        if settings.animation_only && no_clips {
            settings.animation_only = false;
            path = unique_output_path(&self.folder, stem, "mesh");
            messages.push(LogMessage::info(format!(
                "'{}' has no animation clips; importing it as a mesh",
                file_name(source)
            )));
            outcome = import_model_to_mesh(source, &path, &settings);
        }
        let result = outcome?;

        let mut text = format!(
            "Imported '{}' -> '{}' ({:.1} KB)",
            file_name(source),
            file_name(&path),
            size_kb(&path)
        );
        if result.bone_count > 0 {
            text += &format!(", {} bones", result.bone_count);
        }
        if result.material_count > 0 {
            text += &format!(", {} material(s)", result.material_count);
        }
        let clips = result.anim_clip_count;
        if !result.mesh_written {
            text += &format!(", {clips} animation(s), animation only");
        } else if result.anim_written {
            let size = size_kb(&path.with_extension("anim"));
            text += &format!(" + {clips} animation(s) ({size:.1} KB)");
        }
        Ok(text)
    }
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn size_kb(path: &Path) -> f64 {
    std::fs::metadata(path).map_or(0.0, |m| m.len() as f64 / 1024.0)
}

/// `<dir>/<stem>.<ext>`, or `<stem> (n).<ext>` when that already exists.
fn unique_output_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut path = dir.join(format!("{stem}.{ext}"));
    let mut counter = 1;
    while path.exists() && counter <= 100 {
        path = dir.join(format!("{stem} ({counter}).{ext}"));
        counter += 1;
    }
    path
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
            folder: PathBuf::new(),
        }));
        work.start_next(false, true);
        assert!(work.running.take().is_some_and(|run| run.scene.is_none()));
        work.start_next(false, false);
        assert!(work.running.is_some_and(|run| run.scene.is_some()));
    }
}
