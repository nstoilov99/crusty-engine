//! Slow work that runs beside the editor, one job at a time: cooking
//! collision and importing models. The status bar shows it.

use super::*;
use cook::collision::Cooked;
use rust_engine::engine::animation::reload::invalidate_models;
use rust_engine::engine::assets::asset_source::AssetFiles;
use rust_engine::engine::assets::import::{self, Contents, ImportFile};
use rust_engine::engine::assets::mesh_import::MeshImportSettings;
use rust_engine::engine::world::streamer::load_world;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long no file may change before the sources are looked at again.
const QUIET: Duration = Duration::from_millis(300);

pub(super) enum Job {
    /// Cook the collision of a scene from its file. One that nobody `asked` for, because
    /// the scene was opened, tells nothing and writes no file of the project.
    Cook { scene: String, asked: bool },
    /// Copy models into the content folder.
    Import(ModelImport),
    /// Import the sources that the cache does not have as they are now, and those
    /// of `forced` in any case. A job that forces one is somebody's wish, so it is not
    /// dropped when the next look is planned.
    Refresh {
        sources: Vec<String>,
        forced: Vec<String>,
    },
}

pub(super) struct ModelImport {
    files: Vec<PathBuf>,
    settings: MeshImportSettings,
    /// Below the content folder.
    folder: String,
    /// What the one file is called there, with its ending. `None`: as its source.
    name: Option<String>,
    replacement: Option<import::Replacement>,
}

/// So often is a scene cooked again because its files changed meanwhile. A program that
/// writes them all the time must not keep the editor from playing and closing.
const COOKS_AGAIN: u32 = 3;

/// What a job leaves for the main thread, which has the world and the Console.
enum Outcome {
    Cook {
        cooked: Result<Box<Cooked>, String>,
        asked: bool,
    },
    Import {
        messages: Vec<LogMessage>,
        imported: usize,
    },
    Refresh {
        found: BTreeMap<String, Contents>,
        errors: Vec<String>,
        forced: Vec<String>,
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

/// The first look at the sources finds what everybody has read anyway.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum FirstLook {
    #[default]
    ToCome,
    /// But for a source that changed since, maybe after the scene read it.
    ToComeAfterChange,
    Done,
}

/// What is not as it was, after a look at the sources.
#[derive(Debug, Default, PartialEq)]
struct Changed {
    sources: Vec<String>,
    /// Those of `sources` that had been imported before.
    reimported: Vec<String>,
    /// The clips of `sources`, also those that are gone.
    clips: Vec<String>,
}

#[derive(Default)]
pub(super) struct BackgroundWork {
    running: Option<Running>,
    waiting: VecDeque<Job>,
    /// How many cooks in a row were out of date when they were done.
    stale_cooks: u32,
    /// The collision that the game reads, of each scene that was opened.
    in_use: HashMap<String, Cooked>,
    /// The revision of the asset list whose sources were last looked at.
    refreshed: Option<u64>,
    /// When to look again, because a file changed. A little later, for the program
    /// that writes it may not be done.
    look_at: Option<Instant>,
    first_look: FirstLook,
    /// What was wrong with the sources at the last look.
    import_errors: Vec<String>,
    /// Sources that could not be imported, or shown after that. Who asked for one may
    /// have got nothing, so once it works it counts as changed.
    not_shown: BTreeSet<String>,
}

impl BackgroundWork {
    fn add(&mut self, job: Job) {
        if let Job::Cook { scene, asked } = &job {
            let same = self.waiting.iter_mut().find_map(|job| match job {
                Job::Cook { scene: s, asked } if s == scene => Some(asked),
                _ => None,
            });
            if let Some(same) = same {
                *same |= asked;
                return;
            }
        }
        self.waiting.push_back(job);
    }

    /// Not while a build is `packing` the files that jobs write, but for a cook: the pak has
    /// its own. That waits while the game is `playing` on the last one.
    fn start_next(&mut self, packing: bool, playing: bool) {
        if self.running.is_none() {
            let mut waiting = self.waiting.iter();
            let next = waiting.position(|job| match job {
                Job::Cook { .. } => !playing,
                _ => !packing,
            });
            let next = next.and_then(|next| self.waiting.remove(next));
            self.running = next.map(Job::run);
        }
    }

    /// Whether to cook once more what is out of date when it is done.
    fn cooks_again(&mut self, is_stale: bool) -> bool {
        let again = is_stale && self.stale_cooks < COOKS_AGAIN;
        self.stale_cooks = if again { self.stale_cooks + 1 } else { 0 };
        again
    }

    fn waits_to_cook(&self, scene: &str) -> bool {
        let mut waiting = self.waiting.iter();
        waiting.any(|job| matches!(job, Job::Cook { scene: s, .. } if s == scene))
    }

    /// Whether another look at the sources is planned or waits.
    fn looks_again(&self) -> bool {
        let mut waiting = self.waiting.iter();
        self.look_at.is_some() || waiting.any(|job| matches!(job, Job::Refresh { .. }))
    }

    /// Whether to look at the sources now: the list of assets has another revision, or
    /// a file changed and none has since.
    fn is_time_to_look(&mut self, revision: u64, now: Instant) -> bool {
        let is_due = self.look_at.is_some_and(|at| at <= now);
        if is_due {
            self.look_at = None;
        }
        let is_time = is_due || self.refreshed != Some(revision);
        self.refreshed = Some(revision);
        is_time
    }

    /// Plans a look at the sources if this file has to do with one. While something is
    /// wrong with a source any file may, such as one that was missing. So may it while
    /// models are imported, for the source may name others by now.
    fn look_after(
        &mut self,
        path: &str,
        imports: &BTreeMap<String, Contents>,
        now: Instant,
    ) -> bool {
        let key = asset_source::content_key(path);
        let mut inputs = imports.values().flat_map(|made| &made.inputs);
        // Not while collision is cooked, which writes many files of its own.
        let is_importing = self.running.as_ref().is_some_and(|run| run.scene.is_none());
        let is_of_import = import::is_source(path)
            || import::is_import_file(path)
            || is_importing
            || !self.import_errors.is_empty()
            || inputs.any(|input| asset_source::content_key(input) == key);
        if is_of_import {
            self.look_at = Some(now + QUIET);
            // Not for an `.import` file: the first look itself writes those.
            if self.first_look == FirstLook::ToCome && import::is_source(path) {
                self.first_look = FirstLook::ToComeAfterChange;
            }
        }
        is_of_import
    }

    /// Ends a look at the `sources`: returns which are not what they were `before`. For
    /// one that could not be imported, what was last seen of it goes into `found`, and
    /// it is noted as not shown.
    fn end_look(
        &mut self,
        before: &BTreeMap<String, Contents>,
        found: &mut BTreeMap<String, Contents>,
        forced: &[String],
        sources: &[String],
    ) -> Changed {
        let is_first = self.first_look == FirstLook::ToCome;
        self.first_look = FirstLook::Done;
        let mut changed = Changed::default();
        for (source, made) in &*found {
            let old = before.get(source);
            let is_other = !is_first && old.is_none_or(|old| old.hash != made.hash);
            if !(is_other || forced.contains(source) || self.not_shown.contains(source)) {
                continue;
            }
            let clips = old.into_iter().chain([made]).flat_map(|made| &made.clips);
            let clips = clips.map(|clip| import::clip_asset(source, clip));
            changed.clips.extend(clips);
            changed.sources.push(source.clone());
            if old.is_some() {
                changed.reimported.push(source.clone());
            }
        }

        self.not_shown.retain(|source| !found.contains_key(source));
        for source in sources {
            if found.contains_key(source) {
                continue;
            }
            if let Some(old) = before.get(source) {
                found.insert(source.clone(), old.clone());
            }
            self.not_shown.insert(source.clone());
        }
        changed
    }

    /// Who asked for the `forced` sources gets them from the next look, also shown and
    /// told what did not change.
    fn leave_to_next_look(&mut self, forced: Vec<String>) {
        if !forced.is_empty() {
            self.import_errors.clear();
            self.not_shown.extend(forced);
        }
    }

    fn is_cooking_any(&self) -> bool {
        self.running.as_ref().is_some_and(|run| run.scene.is_some())
            || self.waiting.iter().any(|j| matches!(j, Job::Cook { .. }))
    }

    pub(super) fn is_cooking(&self, scene: &str) -> bool {
        let running = self.running.as_ref().and_then(|run| run.scene.as_deref());
        running == Some(scene) || self.waits_to_cook(scene)
    }

    /// Whether the game reads the collision that a cook of this scene would give.
    pub(super) fn has_cooked(&self, scene: &str) -> bool {
        let used = self.in_use.get(scene);
        used.is_some_and(|cooked| cooked.is_good(&AssetFiles::game()))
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
            Job::Cook { scene, asked } => Running {
                label: "Cooking collision".to_string(),
                progress: Some(progress),
                scene: Some(scene.clone()),
                thread: std::thread::spawn(move || {
                    let cooked = cook::collision::cook(&AssetFiles::game(), &scene, &report);
                    Outcome::Cook {
                        cooked: cooked.map(Box::new),
                        asked,
                    }
                }),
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
            Job::Refresh { sources, forced } => Running {
                label: "Importing models".to_string(),
                progress: Some(progress),
                scene: None,
                thread: std::thread::spawn(move || refresh(&sources, forced, &report)),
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
        if work.is_time_to_look(registry.revision(), Instant::now()) {
            work.waiting
                .retain(|job| !matches!(job, Job::Refresh { forced, .. } if forced.is_empty()));
            let sources = registry.paths(AssetType::Model);
            let forced = Vec::new();
            work.add(Job::Refresh { sources, forced });
        }
    }

    /// Looks at the sources a little later if this file, which changed, has to do with
    /// one. Returns whether it will.
    pub(super) fn look_at_sources_after(&mut self, path: &str) -> bool {
        let imports = self.editor.scene.asset_browser.registry.imports();
        let work = &mut self.editor.background;
        work.look_after(path, imports, Instant::now())
    }

    /// Imports these sources again, whether they changed or not.
    pub(super) fn reimport(&mut self, sources: &[PathBuf]) {
        if sources.is_empty() {
            return;
        }
        let forced = sources.iter().map(|s| asset_source::with_slashes(s));
        let registry = &self.editor.scene.asset_browser.registry;
        self.start_job(Job::Refresh {
            sources: registry.paths(AssetType::Model),
            forced: forced.collect(),
        });
    }

    /// Shows what an import made now, in place of what it made before: whoever has
    /// something of these sources reads it again. Returns what went wrong.
    fn use_imports(&mut self, changed: &[String], clips: &[String]) -> Vec<String> {
        let mut errors = Vec::new();
        for source in changed {
            let imports = self.editor.scene.asset_browser.registry.imports();
            if imports.get(source).is_some_and(|made| !made.has_mesh) {
                self.core.asset_manager.forget_model(source);
            } else if let Err(error) = self.core.asset_manager.reload_model(source) {
                errors.push(format!("Cannot show '{source}' as it is now: {error}"));
                self.editor.background.not_shown.insert(source.clone());
            }
        }
        self.resolve_mesh_paths();

        let shown = |source: &&String| !self.editor.background.not_shown.contains(*source);
        let shown = changed.iter().filter(shown);
        let shown: BTreeSet<String> = shown.map(|s| asset_source::content_key(s)).collect();
        let models = &self.core.asset_manager.models;
        let bones_of = |model: &str| Some(models.peek_or_read(model).ok()?.bones.clone());
        let parked = self.editor.scene.registry.dormant_worlds();
        for world in parked.chain([&mut self.core.game_world]) {
            invalidate_models(world, bones_of, &shown, clips);
        }

        let scene = &mut self.editor.scene;
        scene.graph_lists.forget_all_bones();
        let files = changed.iter().chain(clips);
        let files: BTreeSet<String> = files.map(|f| asset_source::content_key(f)).collect();
        for preview in scene.anim_previews.values_mut() {
            preview.forget_files(&files);
        }
        for space in scene.blend_space_editors.values_mut() {
            space.forget_files(&files);
        }
        scene.asset_docs.clips_changed(&files);
        for (path, editor) in &mut scene.mesh_editors {
            if files.contains(&asset_source::content_key(path)) {
                editor.preview = None;
            }
        }
        let browser = &mut scene.asset_browser;
        for source in changed {
            if let Some(asset) = browser.registry.get_by_path(Path::new(source)) {
                browser.thumbnails.renew(asset);
            }
        }
        errors
    }

    /// Whoever plays one of these files, which changed, reads it again: a `.anim` file is no
    /// source, so no look at the sources tells of it.
    pub(super) fn use_clips_of(&mut self, files: impl IntoIterator<Item = String>) {
        let clips = files.into_iter().filter(|file| import::is_clip(file));
        let clips: Vec<String> = clips.collect();
        if !clips.is_empty() {
            // Only a source can go wrong here.
            self.use_imports(&[], &clips);
        }
    }

    /// The material slots in open mesh editors, from the `.import` files as they are
    /// now, but where somebody changed them and has not saved.
    fn refresh_material_slots(&mut self) {
        let editors = self.editor.scene.mesh_editors.iter_mut();
        for (path, editor) in editors.filter(|(_, editor)| !editor.dirty) {
            if let Ok(import) = ImportFile::read(&AssetFiles::game(), path) {
                editor.refresh(import);
                editor.preview_dirty = true;
            }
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

    /// Wait for the jobs that cook: the game needs what they make.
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
        match outcome {
            Ok(Outcome::Cook { asked, .. }) if outdated => {
                // The next one is the answer to this wish too.
                let scene = running.scene.unwrap_or_default();
                self.editor.background.add(Job::Cook { scene, asked });
            }
            Ok(Outcome::Cook { cooked, asked }) => {
                let scene = running.scene.unwrap_or_default();
                let is_stale = cooked.as_ref().is_ok_and(|cooked| !cooked.is_current());
                // Nobody saved it here, so no other cook is to come.
                if self.editor.background.cooks_again(is_stale) {
                    self.editor.background.add(Job::Cook { scene, asked });
                } else {
                    let cooked = cooked.map(|cooked| *cooked);
                    let cooked = cooked.and_then(|cooked| match is_stale {
                        true => Err(format!("the files of {scene} keep changing")),
                        false => Ok(cooked),
                    });
                    self.use_cooked(&scene, cooked, asked);
                }
            }
            Ok(Outcome::Import { messages, imported }) => {
                self.editor.console.messages.extend(messages);
                if imported > 0 {
                    self.editor.scene.asset_browser.request_rescan();
                }
            }
            // It is out of date already, and to read what it made could be another whole
            // import, in this thread. The next look compares with what was there before.
            Ok(Outcome::Refresh { forced, .. }) if self.editor.background.looks_again() => {
                self.editor.background.leave_to_next_look(forced);
            }
            Ok(Outcome::Refresh {
                mut found,
                mut errors,
                forced,
            }) => {
                let registry = &mut self.editor.scene.asset_browser.registry;
                let sources = registry.paths(AssetType::Model);
                let changed = self.editor.background.end_look(
                    registry.imports(),
                    &mut found,
                    &forced,
                    &sources,
                );
                let as_seen = self.editor.background.refreshed == Some(registry.revision());
                registry.set_imports(found);
                if as_seen {
                    // What was just found is no reason to look again.
                    self.editor.background.refreshed = Some(registry.revision());
                }
                // Whatever was wrong with them may be repaired.
                self.failed_meshes.1.clear();
                if !changed.sources.is_empty() {
                    errors.extend(self.use_imports(&changed.sources, &changed.clips));
                }
                let last = &mut self.editor.background.import_errors;
                if !forced.is_empty() {
                    // Who asked wants to know, also what was said before.
                    last.clear();
                }
                report_new(errors, last, &mut self.editor.console);
                self.editor.scene.cooked_collision.invalidate();
                self.refresh_material_slots();
                let not_shown = &self.editor.background.not_shown;
                let told = changed
                    .reimported
                    .iter()
                    .filter(|s| !not_shown.contains(*s));
                let told = told.map(|s| format!("Imported '{s}' again"));
                let messages = &mut self.editor.console.messages;
                messages.extend(told.map(LogMessage::info));
            }
            Err(_) => self
                .editor
                .console
                .messages
                .push(LogMessage::error(format!("{}: it crashed", running.label))),
        }
        // Not before: what was just made is read from the cache, where the next job
        // may write.
        self.start_next_job();
    }

    fn use_cooked(&mut self, scene: &str, cooked: Result<Cooked, String>, asked: bool) {
        self.editor.scene.cooked_collision.invalidate();
        let messages = &mut self.editor.console.messages;
        match &cooked {
            Ok(cooked) => {
                cooked.use_it();
                // Also if nobody asked: things fall through there.
                for missing in &cooked.missing {
                    let text = format!("Collision of {scene}: could not read {missing}");
                    messages.push(LogMessage::warning(text));
                }
                if asked {
                    if let Err(e) = cooked.write_to_content(&AssetFiles::game()) {
                        messages.push(LogMessage::error(format!(
                            "content/{} is not that of {scene} now, so do not fill a server with it: {e}",
                            cooked.dir
                        )));
                    }
                    for warning in &cooked.warnings {
                        messages.push(LogMessage::warning(format!("Build Collision: {warning}")));
                    }
                    messages.push(LogMessage::info(format!(
                        "Cooked collision: {} chunk(s) for {scene}",
                        cooked.manifest.chunks.len()
                    )));
                }
            }
            Err(error) => messages.push(LogMessage::error(format!(
                "Build Collision failed: {error}"
            ))),
        }
        if let Ok(cooked) = cooked {
            let in_use = &mut self.editor.background.in_use;
            in_use.insert(scene.to_string(), cooked);
        }
        // Also after a failure: what there was before is better than nothing.
        let in_front = self.editor.scene.current_scene_relative == scene;
        if !in_front {
            return self.reload_collision_world(scene);
        }
        let goes_on = load_world(scene).0.is_some_and(|new| {
            let mut heights = new.ground.heights().clone();
            if let Some(now) = self.core.world_streamer.heights() {
                heights.share(now);
            }
            self.ground_was_read(&heights, &new.manifest.sectors, paint_list_of(&new));
            self.with_streaming_ctx(|streamer, ctx| streamer.replace_chunks(new, ctx))
        });
        if !goes_on {
            self.flush_streaming();
            self.init_streaming_for_scene(scene);
        }
    }

    /// Copy the files of the import dialog into its folder, with its settings.
    pub(super) fn execute_model_import(
        &mut self,
        mut dialog: ImportDialogState,
        name: Option<String>,
    ) {
        // Its button is off while there is none.
        let Some(folder) = dialog.folder() else {
            return;
        };
        self.start_job(Job::Import(ModelImport {
            replacement: dialog.take_replacement(),
            files: dialog.source_files,
            settings: dialog.settings,
            folder,
            name,
        }));
    }
}

/// Imports the sources that need it, and looks what is in each.
fn refresh(sources: &[String], forced: Vec<String>, progress: &dyn Fn(f32)) -> Outcome {
    let (mut found, mut errors) = (BTreeMap::new(), Vec::new());
    for (done, source) in sources.iter().enumerate() {
        progress(done as f32 / sources.len() as f32);
        let files = AssetFiles::game();
        let forgotten = match forced.contains(source) {
            true => import::forget(&files, source),
            false => Ok(()),
        };
        let recorded = forgotten.and_then(|()| import::record_clips(&files, source));
        match recorded.and_then(|()| import::contents(&files, source)) {
            Ok(contents) => {
                errors.extend(contents.errors(source));
                found.insert(source.clone(), contents);
            }
            Err(error) => errors.push(format!("Cannot import {error}")),
        }
    }
    Outcome::Refresh {
        found,
        errors,
        forced,
    }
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
        let files = AssetFiles::game();
        let name = self.name.as_deref();
        let added = match &self.replacement {
            Some(review) => review.model(&files, &self.settings)?,
            None => import::add_as(&files, source, name, &self.folder, &self.settings)?,
        };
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
    /// and not once for each save. If one of them was asked for, it is.
    #[test]
    fn a_scene_waits_once_to_be_cooked() {
        let mut work = BackgroundWork::default();
        for (scene, asked) in [
            ("a.scene", false),
            ("a.scene", false),
            ("b.scene", true),
            ("a.scene", true),
            ("b.scene", false),
        ] {
            let scene = scene.to_string();
            work.add(Job::Cook { scene, asked });
            work.start_next(false, false);
        }
        let mut waiting = work.waiting.iter();
        assert!(waiting.all(|job| matches!(job, Job::Cook { asked: true, .. })));
        assert!(work.running.is_some() && work.waiting.len() == 2);
        assert!(work.is_cooking("a.scene") && work.is_cooking("b.scene"));
        assert!(!work.is_cooking("c.scene"));
        let shown = work.describe(true);
        assert_eq!(shown.as_deref(), Some("Cooking collision 0% (+2 waiting)"));
    }

    /// The editor waits for a cook when the game starts and when it closes.
    #[test]
    fn a_scene_that_changes_all_the_time_is_given_up() {
        let mut work = BackgroundWork::default();
        let mut tries = |stale: &[bool]| {
            let again = stale.iter().map(|stale| work.cooks_again(*stale));
            again.collect::<Vec<_>>()
        };
        assert_eq!(tries(&[true, false]), [true, false]);
        assert_eq!(tries(&[true; 4]), [true, true, true, false]);
        assert_eq!(tries(&[true]), [true]);
    }

    /// A build must not pack a file that is half written. A cook writes none that it
    /// packs, and who plays a scene that was just opened needs it.
    #[test]
    fn a_job_waits_until_a_build_has_copied_the_files() {
        let mut work = BackgroundWork::default();
        work.add(Job::Refresh {
            sources: Vec::new(),
            forced: Vec::new(),
        });
        work.start_next(true, false);
        assert!(work.running.is_none());
        assert_eq!(work.describe(true).as_deref(), Some("1 waiting"));
        let scene = "a.scene".to_string();
        work.add(Job::Cook { scene, asked: true });
        work.start_next(true, false);
        assert!(work.running.take().is_some_and(|run| run.scene.is_some()));
        work.start_next(false, false);
        assert!(work.running.is_some_and(|run| run.scene.is_none()));
    }

    /// The collision must not change under a running game. An import may go on.
    #[test]
    fn a_cook_waits_until_the_game_stops() {
        let mut work = BackgroundWork::default();
        let scene = "a.scene".to_string();
        work.add(Job::Cook { scene, asked: true });
        work.start_next(false, true);
        assert!(work.running.is_none() && work.unfinished().is_some());
        work.add(Job::Import(ModelImport {
            files: Vec::new(),
            settings: MeshImportSettings::default(),
            folder: String::new(),
            name: None,
            replacement: None,
        }));
        work.start_next(false, true);
        assert!(work.running.take().is_some_and(|run| run.scene.is_none()));
        work.start_next(false, false);
        assert!(work.running.is_some_and(|run| run.scene.is_some()));
    }

    fn seen(sources: &[(&str, u64, &str)]) -> BTreeMap<String, Contents> {
        let made = |(source, hash, clip): &(&str, u64, &str)| {
            let contents = Contents {
                has_mesh: true,
                clips: vec![clip.to_string()],
                missing: Vec::new(),
                hash: *hash,
                inputs: Vec::new(),
            };
            (source.to_string(), contents)
        };
        sources.iter().map(made).collect()
    }

    fn strings(of: &[&str]) -> Vec<String> {
        of.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_saved_file_is_looked_at_once_it_is_quiet() {
        let mut imports = seen(&[("a.gltf", 1, "Walk")]);
        imports.get_mut("a.gltf").expect("there").inputs = strings(&["a.gltf", "a.bin"]);
        let mut work = BackgroundWork {
            first_look: FirstLook::Done,
            ..Default::default()
        };
        let start = Instant::now();
        let half = QUIET / 2;
        assert!(work.is_time_to_look(1, start) && !work.is_time_to_look(1, start));

        assert!(!work.look_after("notes.txt", &imports, start));
        assert!(!work.is_time_to_look(1, start + QUIET));
        for file in ["a.gltf", "a.gltf.import", "a.bin"] {
            assert!(work.look_after(file, &imports, start), "{file}");
            // It is still being written.
            assert!(!work.is_time_to_look(1, start + half));
            assert!(work.look_after(file, &imports, start + half));
            assert!(!work.is_time_to_look(1, start + QUIET));
            assert!(work.is_time_to_look(1, start + half + QUIET));
            assert!(!work.is_time_to_look(1, start + 9 * QUIET), "once");
        }

        work.import_errors = strings(&["'a.gltf': 'b.bin' is missing"]);
        assert!(work.look_after("b.bin", &imports, start));
        assert_eq!(work.first_look, FirstLook::Done);

        // Before the first look only a source tells that the scene may be out of date.
        work = BackgroundWork::default();
        let scene = "a.scene".to_string();
        work.add(Job::Cook { scene, asked: true });
        work.start_next(false, false);
        assert!(!work.look_after("collision/a/0.chunk", &imports, start));
        assert!(!work.looks_again() && work.first_look == FirstLook::ToCome);
        assert!(work.look_after("a.gltf.import", &imports, start) && work.looks_again());
        assert_eq!(work.first_look, FirstLook::ToCome);
        assert!(work.look_after("a.gltf", &imports, start));
        assert_eq!(work.first_look, FirstLook::ToComeAfterChange);
    }

    #[test]
    fn the_first_look_finds_what_everybody_has() {
        let sources = strings(&["a.fbx"]);
        let look = |first_look, forced: &[String]| {
            let mut work = BackgroundWork {
                first_look,
                ..Default::default()
            };
            let mut found = seen(&[("a.fbx", 1, "Walk")]);
            work.end_look(&BTreeMap::new(), &mut found, forced, &sources)
        };
        assert_eq!(look(FirstLook::ToCome, &[]), Changed::default());
        for changed in [
            look(FirstLook::ToCome, &sources),
            look(FirstLook::ToComeAfterChange, &[]),
            look(FirstLook::Done, &[]),
        ] {
            assert_eq!(changed.sources, sources);
        }
    }

    #[test]
    fn a_source_that_breaks_is_known_as_it_was_until_it_is_repaired() {
        let sources = strings(&["a.fbx", "b.fbx"]);
        let before = seen(&[("a.fbx", 1, "Walk"), ("b.fbx", 1, "Run")]);
        let mut work = BackgroundWork {
            first_look: FirstLook::Done,
            ..Default::default()
        };
        assert_eq!(
            work.end_look(&before, &mut before.clone(), &[], &sources),
            Changed::default()
        );

        let mut found = seen(&[("b.fbx", 1, "Run")]);
        let changed = work.end_look(&before, &mut found, &strings(&["a.fbx"]), &sources);
        assert_eq!((changed, &found), (Changed::default(), &before));

        // The clip that is gone is let go of too.
        let mut repaired = seen(&[("a.fbx", 2, "Jump"), ("b.fbx", 1, "Run")]);
        let changed = work.end_look(&found, &mut repaired, &[], &sources);
        assert_eq!(changed.reimported, ["a.fbx"]);
        assert_eq!(changed.clips, ["a.fbx#Walk", "a.fbx#Jump"]);
        assert!(work.not_shown.is_empty());
    }

    #[test]
    fn a_source_that_is_repaired_to_what_it_was_is_read_again() {
        let sources = strings(&["a.fbx"]);
        let before = seen(&[("a.fbx", 1, "Walk")]);
        let mut work = BackgroundWork {
            first_look: FirstLook::Done,
            ..Default::default()
        };
        let mut found = BTreeMap::new();
        work.end_look(&before, &mut found, &[], &sources);
        let changed = work.end_look(&found, &mut before.clone(), &[], &sources);
        assert_eq!(changed.sources, sources);
    }

    #[test]
    fn a_wish_whose_outcome_is_out_of_date_is_left_to_the_next_look() {
        let sources = strings(&["a.fbx"]);
        let before = seen(&[("a.fbx", 1, "Walk")]);
        let said = strings(&["'a.fbx': 'b.png' is missing"]);
        let mut work = BackgroundWork {
            first_look: FirstLook::Done,
            import_errors: said.clone(),
            ..Default::default()
        };
        work.leave_to_next_look(Vec::new());
        assert_eq!(work.import_errors, said);

        work.leave_to_next_look(sources.clone());
        assert!(work.import_errors.is_empty(), "so it is said again");
        let changed = work.end_look(&before, &mut before.clone(), &[], &sources);
        assert_eq!(changed.sources, sources);
    }
}
