//! Copies of unsaved work every few minutes, and the offer of those that an editor left which
//! did not get to close itself. Nothing here writes over a file of the project.

use super::*;
use rust_engine::engine::editor::anim_events_dialog::AnimEventsDialog;
use rust_engine::engine::editor::autosave::{self, Autosave, CopyOf, Left, LeftCopy};
use rust_engine::engine::editor::blend_space_editor::BlendSpaceEditorState;
use rust_engine::engine::editor::curve_editor::CurveEditorState;
use rust_engine::engine::editor::document::Roots;
use rust_engine::engine::editor::graph_editor::GraphEditorState;
use rust_engine::engine::editor::ground_edits::CopiedGround;
use rust_engine::engine::editor::paint_edits::CopiedPaint;
use rust_engine::engine::editor::start_screen_crusty::ago;
use rust_engine::engine::editor::table_samples;
use rust_engine::engine::scene::load_scene_from_string;
use rust_engine::engine::scene::prefab::edited_prefab;
use rust_engine::engine::scene::scene_text;
use rust_engine::engine::utils::{clock, user_files};
use std::cmp::Reverse;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub(super) struct AutosaveState {
    copies: Autosave,
    /// `--autosave`, in seconds. Otherwise the preference counts.
    every: Option<f32>,
    /// When the copies were last written, or when there was something to copy first.
    since: Option<Instant>,
    /// The user was told that they cannot be written.
    has_failed: bool,
    /// What the user is asked about.
    left: Vec<Left>,
}

impl AutosaveState {
    /// None in a run that leaves the project as it found it. One without a window can ask for
    /// it with the seconds between two copies, but not with `--offset`: its scenes are not what
    /// their files are to have.
    pub fn new(is_headless: bool, every: Option<f32>) -> Option<Self> {
        if every.is_none() && (is_headless || user_files::ignored()) {
            return None;
        }
        Some(Self {
            copies: Autosave::new(autosave::FOLDER.into()),
            every,
            since: None,
            has_failed: false,
            left: autosave::left(autosave::FOLDER.as_ref()),
        })
    }

    /// Those that this start asks about: of two copies of one file only the newer one. The
    /// next start asks about the other.
    fn newest(&self) -> Vec<&LeftCopy> {
        let mut all: Vec<&LeftCopy> = self.left.iter().flat_map(|left| &left.copies).collect();
        all.sort_by_key(|copy| Reverse(copy.written));
        let mut newest: Vec<&LeftCopy> = Vec::new();
        for copy in all {
            // The number of a tab says nothing about that of another editor.
            let has_file = !matches!(copy.of, CopyOf::NewScene(_));
            if !has_file || newest.iter().all(|it| it.of != copy.of) {
                newest.push(copy);
            }
        }
        newest
    }
}

fn question(copies: &[&LeftCopy]) -> String {
    let named: Vec<String> = copies.iter().map(|copy| named(copy)).collect();
    let mut lines = vec![
        "The editor did not close properly last time. It kept copies of these unsaved changes:"
            .to_string(),
        String::new(),
    ];
    lines.extend(unsaved::listed(&named));
    lines.extend([
        String::new(),
        "Restore opens them as unsaved changes; your files stay as they are until you save. \
         Later asks again at the next start."
            .to_string(),
    ]);
    lines.join("\n")
}

fn named(copy: &LeftCopy) -> String {
    let age = copy.written.elapsed().map_or(0, |age| age.as_secs());
    let age = ago(age).to_lowercase();
    let older = match copy.is_older {
        true => ", file changed since",
        false => "",
    };
    format!("{} ({age}{older})", copy.of)
}

impl App {
    /// Asks what to do with what an editor left, if there is any.
    pub(super) fn offer_left_work(&mut self) -> bool {
        let copies = self.autosave.as_ref().map(AutosaveState::newest);
        let Some(copies) = copies.filter(|copies| !copies.is_empty()) else {
            return false;
        };
        self.editor.services.dialogs.confirm(
            "left_work",
            "Unsaved Work Found",
            question(&copies),
            DialogButtons::RestoreDeleteLater,
            DialogActions {
                primary: Some(EditorAction::RestoreLeftWork),
                secondary: Some(EditorAction::DeleteLeftWork),
                cancel: Some(EditorAction::KeepLeftWork),
            },
        );
        true
    }

    /// The next start asks again.
    pub(super) fn keep_left_work(&mut self) {
        self.take_left_work();
    }

    pub(super) fn delete_left_work(&mut self) {
        let newest = self.autosave.as_ref().map(AutosaveState::newest);
        let asked = newest.into_iter().flatten().map(|copy| copy.file.clone());
        let asked: Vec<PathBuf> = asked.collect();
        for left in self.take_left_work() {
            left.remove(|copy| asked.contains(&copy.file));
        }
    }

    fn take_left_work(&mut self) -> Vec<Left> {
        let state = self.autosave.as_mut();
        state.map_or(Vec::new(), |state| std::mem::take(&mut state.left))
    }

    /// Opens the copies as unsaved work. One goes only when this editor has a copy of its own.
    pub(super) fn restore_left_work(&mut self) {
        let Some(state) = &self.autosave else {
            return;
        };
        let copies = state.newest().into_iter();
        let mut copies: Vec<_> = copies.map(|it| (it.of.clone(), it.file.clone())).collect();
        // A scene opens in front of what is open, so the newest one is the last to open.
        copies.reverse();
        let (mut restored, mut failed) = (Vec::new(), Vec::new());
        for (of, file) in copies {
            match self.restore(&of, &file) {
                Ok(()) => {
                    let text = format!("Restored, not saved yet: {of}");
                    self.editor.console.messages.push(LogMessage::info(text));
                    restored.push(file);
                }
                Err(error) => failed.push(format!("{of}: {error}")),
            }
        }
        let is_kept = self.write_copies();
        for left in self.take_left_work() {
            left.remove(|copy| is_kept && restored.contains(&copy.file));
        }
        if failed.is_empty() {
            return;
        }
        let messages = failed.iter().map(|it| LogMessage::error(it.clone()));
        self.editor.console.messages.extend(messages);
        let mut lines: Vec<String> = unsaved::listed(&failed).collect();
        lines.push(String::new());
        let folder = autosave::FOLDER;
        lines.push(format!("Their copies stay in the folder {folder}."));
        let dialogs = &mut self.editor.services.dialogs;
        dialogs.info("Could Not Restore", lines.join("\n"));
    }

    fn restore(&mut self, of: &CopyOf, file: &Path) -> Result<(), String> {
        use SecondaryWindowKind as Kind;
        let text = || std::fs::read_to_string(file).map_err(|e| e.to_string());
        match of {
            CopyOf::Scene(path) if is_prefab(path) => self.restore_prefab(path, text()?),
            CopyOf::Scene(path) => self.restore_scene(path, &text()?),
            CopyOf::NewScene(_) => self.restore_scene("", &text()?),
            CopyOf::ProjectSettings => self.editor.ui.settings.restore_project(&text()?),
            CopyOf::Input => self.editor.ui.settings.restore_input(&text()?),
            CopyOf::AnimEvents(_) if self.editor.scene.anim_events_dialog.is_some() => {
                Err("one dialog of markers is open already. The next start offers this one".into())
            }
            CopyOf::AnimEvents(path) => {
                let mut dialog = AnimEventsDialog::load(AssetFiles::game(), path.clone())?;
                dialog.restore(&text()?)?;
                self.editor.scene.anim_events_dialog = Some(dialog);
                Ok(())
            }
            CopyOf::Document(kind, path) => {
                let key = path.clone();
                let scene = &mut self.editor.scene;
                match kind {
                    Kind::Mesh => {
                        let text = text()?;
                        self.open_mesh_document(path)?;
                        let mesh = self.editor.scene.mesh_editors.get_mut(path);
                        let restored = mesh.map_or(Ok(()), |mesh| mesh.restore(&text));
                        // Also when the copy cannot be read: it is open, so it needs its tab.
                        self.open_mesh_as_tab(key);
                        restored?;
                    }
                    Kind::Graph => {
                        let registry = scene.graph_registry(path);
                        let mut graph = GraphEditorState::open(file, path, registry)?;
                        graph.mark_unsaved();
                        restore_graph_ui_state(&mut graph, path);
                        self.editor.scene.graph_editors.insert(key.clone(), graph);
                        self.open_graph_document(key);
                    }
                    Kind::Curve => {
                        let mut curve = CurveEditorState::open(file, path)?;
                        curve.mark_unsaved();
                        scene.curve_editors.insert(key.clone(), curve);
                        self.open_curve_document(key);
                    }
                    Kind::BlendSpace => {
                        let mut space = BlendSpaceEditorState::open(file, path)?;
                        space.mark_unsaved();
                        scene.blend_space_editors.insert(key.clone(), space);
                        self.open_blend_space_document(key);
                    }
                    Kind::Table => {
                        let mut table =
                            TableEditorState::open(file, path, &table_samples::types())?;
                        table.mark_unsaved(&asset_source::resolve(path));
                        scene.table_editors.insert(key.clone(), table);
                        self.open_table_document(key);
                    }
                    Kind::Plugin => return Err("no copy is made of it".into()),
                }
                Ok(())
            }
        }
    }

    /// In a tab of its own, in place of the one that has the scene as its file is.
    fn restore_scene(&mut self, path: &str, text: &str) -> Result<(), String> {
        // Before a tab opens: it would have no ground, and get a newer copy without that.
        let (ground, paint) = (CopiedGround::read(text)?, CopiedPaint::read(text)?);
        let sectors = match ground.is_empty() && paint.is_empty() {
            true => Vec::new(),
            false => read_manifest(path)?.sectors,
        };
        ground.check(&sectors)?;
        paint.check(&sectors)?;
        let old = self.open_scene_on_file(path);
        // Those of the file may be newer than those of the copy.
        let saved = match Roots::are_objects_saved(text).then(|| asset_source::read_bytes(path)) {
            Some(Ok(bytes)) => Some(String::from_utf8(bytes).map_err(|e| format!("{path}: {e}"))?),
            Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => {
                return Err(format!("{path}: {error}"));
            }
            _ => None,
        };
        let are_saved = saved.is_some();
        self.open_in_new_tab(path, |registry, world| {
            load_scene_from_string(registry, world, saved.as_deref().unwrap_or(text), path)
        })?;
        if !are_saved {
            self.editor.scene.command_history.mark_unsaved();
        }
        self.editor.scene.active_dirty = true;
        match self.editor.scene.roots.paint_mut().restore(paint) {
            Ok(told) => self.tell_of_ground(told),
            Err(why) => {
                // A tab without it would get a newer copy that lacks it, too.
                self.close_scene(self.editor.scene.registry.active_id);
                return Err(format!("its paint: {why}"));
            }
        }
        let edits = self.editor.scene.roots.ground_mut();
        let told = edits.restore(ground);
        self.tell_of_ground(told);
        if let Some(old) = old {
            self.close_scene(old);
        }
        Ok(())
    }

    fn restore_prefab(&mut self, path: &str, text: String) -> Result<(), String> {
        let old = self.open_scene_on_file(path);
        let files = self.editor.scene.files.clone();
        let id = self.open_prefab_from(path, |registry, world| {
            load_prefab_from(registry, world, &files, path, text.into_bytes())
        })?;
        let mut dormant = self.editor.scene.registry.dormant.iter_mut();
        if let Some(prefab) = dormant.find(|it| it.id == id) {
            prefab.command_history.mark_unsaved();
            prefab.dirty = true;
        }
        if let Some(old) = old {
            self.close_scene(old);
        }
        Ok(())
    }

    /// Writes the copies when it is time to, and removes those of what is saved now. Also while
    /// the window is minimized.
    pub fn keep_copies(&mut self) {
        if self.autosave.is_none() {
            return;
        }
        let unsaved = self.to_copy();
        let minutes = self.editor.ui.settings.prefs.autosave_minutes;
        let Some(state) = &mut self.autosave else {
            return;
        };
        let every = state.every.unwrap_or(60.0 * minutes as f32);
        // Restored work has a copy, whether there are to be new ones or not.
        state.copies.keep_only(&unsaved);
        let is_off = state.every.is_none() && minutes == 0;
        if unsaved.is_empty() || is_off {
            state.since = None;
            return;
        }
        let since = *state.since.get_or_insert_with(clock::now);
        if clock::elapsed(since).as_secs_f32() >= every {
            self.write_copies();
        }
    }

    /// The editor closes itself, so nothing is left to restore.
    pub(super) fn drop_copies(&mut self) {
        if let Some(state) = &mut self.autosave {
            state.copies.keep_only(&[]);
        }
    }

    /// Whether all of the unsaved work has a copy now.
    fn write_copies(&mut self) -> bool {
        rust_engine::profile_function!();
        let mut copies = Vec::new();
        let mut result = Ok(());
        for of in self.to_copy() {
            match self.text_to_copy(&of) {
                Ok(text) => copies.push((of, text)),
                Err(error) => result = Err(format!("{of}: {error}")),
            }
        }
        let Some(state) = &mut self.autosave else {
            return false;
        };
        state.since = Some(clock::now());
        let result = result.and(state.copies.write(&copies));
        // Once, and not every few minutes.
        let was_failing = std::mem::replace(&mut state.has_failed, result.is_err());
        if let Err(error) = result.as_ref() {
            if !was_failing {
                let text = format!("Unsaved work could not be copied: {error}");
                let messages = &mut self.editor.console.messages;
                messages.push(LogMessage::warning(text));
            }
        }
        result.is_ok()
    }

    /// Everything that a crash would lose now.
    fn to_copy(&self) -> Vec<CopyOf> {
        let scenes = self.dirty_scenes().into_iter();
        let scenes = scenes.map(|scene| match scene.path.is_empty() {
            true => CopyOf::NewScene(scene.id.0),
            false => CopyOf::Scene(scene.path),
        });
        let mut all: Vec<CopyOf> = scenes.collect();
        let documents = self.documents_to_save(true).into_iter();
        all.extend(documents.map(|(kind, key)| CopyOf::Document(kind, key)));
        let dialog = self.editor.scene.anim_events_dialog.as_ref();
        if let Some(dialog) = dialog.filter(|dialog| dialog.is_dirty()) {
            all.push(CopyOf::AnimEvents(dialog.relative.clone()));
        }
        let settings = &self.editor.ui.settings;
        let project = settings.is_project_file_dirty();
        all.extend(project.then_some(CopyOf::ProjectSettings));
        all.extend(settings.is_input_file_dirty().then_some(CopyOf::Input));
        all
    }

    fn text_to_copy(&self, of: &CopyOf) -> Result<String, String> {
        let scene = &self.editor.scene;
        let gone = || "it is not open any more".to_string();
        match of {
            CopyOf::NewScene(id) => self.scene_to_copy(SceneId(*id)),
            CopyOf::Scene(path) => {
                let id = self.open_scene_on_file(path).ok_or_else(gone)?;
                self.scene_to_copy(id)
            }
            CopyOf::Document(kind, key) => match kind {
                SecondaryWindowKind::Mesh => scene.mesh_editors.get(key).ok_or_else(gone)?.text(),
                SecondaryWindowKind::Graph => scene.graph_editors.get(key).ok_or_else(gone)?.text(),
                SecondaryWindowKind::Curve => scene.curve_editors.get(key).ok_or_else(gone)?.text(),
                SecondaryWindowKind::BlendSpace => {
                    scene.blend_space_editors.get(key).ok_or_else(gone)?.text()
                }
                SecondaryWindowKind::Table => {
                    let table = scene.table_editors.get(key).ok_or_else(gone)?;
                    Ok(table.text())
                }
                SecondaryWindowKind::Plugin => Err(gone()),
            },
            CopyOf::AnimEvents(_) => {
                let dialog = scene.anim_events_dialog.as_ref();
                dialog.ok_or_else(gone)?.text()
            }
            CopyOf::ProjectSettings => {
                let text = self.editor.ui.settings.project_text();
                text.map_err(|e| e.to_string())
            }
            CopyOf::Input => {
                let text = self.editor.ui.settings.input_text();
                text.map_err(|e| e.to_string())
            }
        }
    }

    /// While the game runs, the scene is the one from before Play.
    fn scene_to_copy(&self, id: SceneId) -> Result<String, String> {
        let scene = &self.editor.scene;
        let (path, name, world, roots, history) = if id == scene.registry.active_id {
            let history = &scene.command_history;
            if let Some(snapshot) = &self.editor.play.snapshot {
                let ground = scene.roots.ground_text(history);
                return Ok(snapshot.scene_data.clone() + &ground);
            }
            let (path, name) = (&scene.current_scene_relative, &scene.current_scene_name);
            let world = self.core.game_world.hecs();
            (path, name, world, &scene.roots, history)
        } else {
            let mut dormant = scene.registry.dormant.iter();
            let it = dormant.find(|it| it.id == id).ok_or("it is closed")?;
            (
                &it.relative_path,
                &it.display_name,
                it.world.hecs(),
                &it.roots,
                &it.command_history,
            )
        };
        let (registry, files) = (&scene.components, &scene.files);
        let (order, editor) = (roots.order(), roots.editor());
        if is_prefab(path) {
            let prefab = edited_prefab(registry, world, files, path, order, editor)?;
            return Ok(prefab.to_text(registry));
        }
        let text = scene_text(registry, world, name, order, editor);
        Ok(text + &roots.ground_text(history))
    }
}
